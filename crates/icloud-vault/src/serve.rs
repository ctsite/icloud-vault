//! `serve`, and the rescue commands that work beside a running server:
//! `setup-code`, `user`, `super-admin`, `network`.
//!
//! The rescue commands change the catalog directly (as the system, which
//! the audit log records) and do not take the data folder's lock: they are
//! meant for `docker exec` while the service runs.

use std::io::{BufRead, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use clap::Subcommand;
use icv_catalog::{Actor, Catalog, UserId};
use icv_engine::Engine;
use icv_server::{NetworkOverrides, NetworkSettings, PasswordParams, ServerOptions, SyncParts};

use crate::settings::Settings;

#[derive(Subcommand)]
pub enum UserCommand {
    /// The users.
    List,
    /// Set a user's password (a new one is made and printed unless
    /// `--password-stdin`); signs the user out everywhere.
    ResetPassword {
        username: String,
        /// Read the new password from standard input.
        #[arg(long)]
        password_stdin: bool,
        /// Do not ask for a new password at the next sign-in.
        #[arg(long)]
        keep: bool,
    },
    /// Remove a user's second factor (when the phone and the recovery codes
    /// are lost).
    RemoveTotp { username: String },
    /// Remove every passkey of a user (the super administrator's too).
    RemovePasskeys { username: String },
}

#[derive(Subcommand)]
pub enum SuperAdminCommand {
    /// Who it is.
    Show,
    /// Hand the role to another user (when its holder is gone).
    Transfer { username: String },
}

#[derive(Subcommand)]
pub enum NetworkCommand {
    /// The saved settings, the environment's overrides, and what runs.
    Show,
    /// Back to the defaults: plain HTTP on the default port, no HTTPS.
    Reset,
    /// Change some settings.
    Set {
        #[arg(long)]
        http_port: Option<u16>,
        /// `on` or `off`.
        #[arg(long)]
        https: Option<String>,
        #[arg(long)]
        https_port: Option<u16>,
        #[arg(long)]
        certificate: Option<String>,
        #[arg(long)]
        private_key: Option<String>,
        /// `on` or `off`.
        #[arg(long)]
        redirect: Option<String>,
    },
}

fn open_catalog(settings: &Settings) -> Result<Catalog> {
    std::fs::create_dir_all(&settings.data_dir)
        .with_context(|| format!("cannot create {}", settings.data_dir.display()))?;
    let catalog = Catalog::open(settings.catalog_path())
        .with_context(|| format!("cannot open {}", settings.catalog_path().display()))?;
    crate::note_migration(&catalog);
    Ok(catalog)
}

/// Runs the server, the engine and the scheduler until SIGTERM or Ctrl-C.
pub async fn serve(settings: Settings) -> Result<u8> {
    tracing::info!(
        version = crate::VERSION,
        commit = crate::COMMIT,
        "Vault for iCloud is starting"
    );
    let _lock = crate::lock(&settings)?;
    let catalog = open_catalog(&settings)?;
    crate::note_program(&catalog);
    #[cfg(debug_assertions)]
    if std::env::var_os("ICV_TEST_BREAK_AFTER_MIGRATION").is_some() {
        return broken_after_migration(&settings).await;
    }
    let store = crate::session_store(&settings, &catalog)?;
    let moved = store.migrate_files()?;
    if !moved.is_empty() {
        tracing::info!(
            accounts = moved.len(),
            "moved iCloud sessions into the catalog"
        );
    }
    let keys = crate::master_key(&settings, &catalog)?;
    let media = settings.media.then(crate::media_processor);
    let config = crate::engine_config(&settings, false);
    let realm = config.realm_override.clone();
    let engine = Engine::new(catalog.clone(), config, store.clone(), media);

    let mut options = ServerOptions::new(&settings.data_dir);
    options.version = crate::VERSION.to_owned();
    options.commit = crate::COMMIT.to_owned();
    // Without a build date (a development build), the program file's time.
    options.built_at = crate::BUILT_AT.map(str::to_owned).or_else(|| {
        let modified = std::env::current_exe()
            .ok()?
            .metadata()
            .ok()?
            .modified()
            .ok()?;
        let ms = modified
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_millis();
        Some(icv_server::util::rfc3339(i64::try_from(ms).ok()?))
    });
    options.overrides = NetworkOverrides::from_env().map_err(|e| anyhow!(e))?;
    options.public_ports = icv_server::net::PublicPorts::from_env().map_err(|e| anyhow!(e))?;
    if let Ok(b) = std::env::var("ICV_BIND")
        && !b.trim().is_empty()
    {
        options.bind = b
            .trim()
            .parse::<IpAddr>()
            .map_err(|_| anyhow!("ICV_BIND={b:?} is not an address"))?;
    }
    options.backup_roots = settings.backup_roots.clone();
    // Certificate folders mounted into the container, for the website's
    // file chooser (`:`-separated, absolute).
    if let Ok(v) = std::env::var("ICV_CERT_DIRS") {
        for d in v.split(':').map(str::trim).filter(|d| !d.is_empty()) {
            let p = std::path::PathBuf::from(d);
            if p.is_absolute() {
                options.certificate_dirs.push(p);
            } else {
                tracing::warn!(
                    folder = d,
                    "ICV_CERT_DIRS takes absolute paths; this one is ignored"
                );
            }
        }
    }
    if let Ok(v) = std::env::var("ICV_UPGRADE_HEALTH_TIMEOUT")
        && !v.trim().is_empty()
    {
        let secs: u64 = v
            .trim()
            .parse()
            .map_err(|_| anyhow!("ICV_UPGRADE_HEALTH_TIMEOUT={v:?} is not a number of seconds"))?;
        options.updates.health_timeout = Duration::from_secs(secs.clamp(10, 3600));
    }
    // The stand-in for Apple of the program's own tests (debug builds).
    options.apple_realm = realm;
    options.sync = Some(SyncParts {
        engine,
        sessions: store,
    });
    // The server recovers what an earlier stop left and runs the
    // scheduler.
    let server = icv_server::start(catalog, keys, options).await?;
    let public = server.state().network().snapshot();
    if let Some(a) = server.http_addr() {
        match public.public.http.filter(|p| *p != a.port()) {
            Some(p) => {
                tracing::info!(address = %a, public_port = p, "the website is served over HTTP")
            }
            None => tracing::info!(address = %a, "the website is served over HTTP"),
        }
    }
    if let Some(a) = server.https_addr() {
        match public.public.https.filter(|p| *p != a.port()) {
            Some(p) => {
                tracing::info!(address = %a, public_port = p, "the website is served over HTTPS")
            }
            None => tracing::info!(address = %a, "the website is served over HTTPS"),
        }
    }
    crate::wait_for_signal().await;
    tracing::info!("stopping");
    server.shutdown().await;
    Ok(0)
}

/// Tests of upgrades (debug builds only): behaves like a new version that
/// changed the database's structure and then never answers, so that the
/// upgrade is rolled back and the database copy put back.
#[cfg(debug_assertions)]
async fn broken_after_migration(settings: &Settings) -> Result<u8> {
    let conn = rusqlite::Connection::open(settings.catalog_path())?;
    let v: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    conn.pragma_update(None, "user_version", v + 1)?;
    drop(conn);
    tracing::warn!(
        from = v,
        to = v + 1,
        "ICV_TEST_BREAK_AFTER_MIGRATION: changed the database's structure; not serving"
    );
    crate::wait_for_signal().await;
    Ok(1)
}

/// Prints the setup code while setup is due (making it if no server ran
/// yet). Exits 1 once setup is done.
pub fn setup_code(settings: &Settings, json: bool) -> Result<u8> {
    let catalog = open_catalog(settings)?;
    if catalog.reader()?.super_admin()?.is_some() {
        if json {
            println!("{}", serde_json::json!({ "setup_required": false }));
        } else {
            eprintln!("first-run setup is already done");
        }
        return Ok(1);
    }
    let code = icv_server::setup::ensure_file(&settings.data_dir)?;
    if json {
        println!(
            "{}",
            serde_json::json!({ "setup_required": true, "code": code })
        );
    } else {
        println!("{code}");
    }
    Ok(0)
}

fn find_user(catalog: &Catalog, name: &str) -> Result<icv_catalog::User> {
    let r = catalog.reader()?;
    if let Some(c) = r.user_credentials(name)?
        && let Some(u) = r.user(c.id)?
    {
        return Ok(u);
    }
    bail!("no user {name:?}")
}

pub fn user(settings: &Settings, c: UserCommand) -> Result<u8> {
    let catalog = open_catalog(settings)?;
    let now = icv_catalog::time::now_ms();
    match c {
        UserCommand::List => {
            for u in catalog.reader()?.users()? {
                println!(
                    "{:>4}  {:<24} {:<12} {}{}",
                    u.id,
                    u.username,
                    u.role.as_str(),
                    if u.disabled { "disabled " } else { "" },
                    if u.totp_enabled { "2fa" } else { "" }
                );
            }
        }
        UserCommand::ResetPassword {
            username,
            password_stdin,
            keep,
        } => {
            let u = find_user(&catalog, &username)?;
            let (password, shown) = if password_stdin {
                let mut line = String::new();
                std::io::stdin().lock().read_line(&mut line)?;
                let p = line.trim_end_matches(['\r', '\n']).to_owned();
                icv_server::password::check_new("password", &p).map_err(|e| {
                    anyhow!(
                        "{}",
                        e.fields
                            .values()
                            .map(|f| icv_server::messages::Message {
                                message: f.message.clone(),
                                args: f.args.clone(),
                            }
                            .english())
                            .collect::<Vec<_>>()
                            .join(" ")
                    )
                })?;
                (zeroize::Zeroizing::new(p), false)
            } else {
                (
                    zeroize::Zeroizing::new(icv_server::password::generate()),
                    true,
                )
            };
            let hash = icv_server::password::hash_now(PasswordParams::default(), &password)
                .map_err(|e| anyhow!(e))?;
            let n = {
                let mut w = catalog.writer()?;
                w.set_password_hash(&Actor::system(), u.id, &hash, !keep, now)?;
                w.delete_user_sessions(u.id, None)?
            };
            // Passkeys are not removed with the password: say so, here and
            // to the user.
            let passkeys = icv_server::notify::after_password_change(&catalog, &u, true, now)?;
            if shown {
                println!("{}", password.as_str());
            }
            eprintln!(
                "the password of {} was set{}; {n} session(s) signed out",
                u.username,
                if keep {
                    ""
                } else {
                    " (a new one is asked for at the next sign-in)"
                }
            );
            if passkeys > 0 {
                eprintln!(
                    "{} still has {passkeys} passkey(s), which sign in without the password; \
                     remove them with `icloud-vault user remove-passkeys {}`, or the user \
                     removes them in Me > Sign-in and security (they were notified)",
                    u.username, u.username
                );
            }
        }
        UserCommand::RemoveTotp { username } => {
            let u = find_user(&catalog, &username)?;
            catalog.writer()?.remove_totp(&Actor::system(), u.id, now)?;
            eprintln!("the second factor of {} was removed", u.username);
        }
        UserCommand::RemovePasskeys { username } => {
            let u = find_user(&catalog, &username)?;
            let n = catalog
                .writer()?
                .remove_user_passkeys(&Actor::system(), u.id, now)?;
            eprintln!("removed {n} passkey(s) of {}", u.username);
        }
    }
    Ok(0)
}

pub fn super_admin(settings: &Settings, c: SuperAdminCommand) -> Result<u8> {
    let catalog = open_catalog(settings)?;
    match c {
        SuperAdminCommand::Show => match catalog.reader()?.super_admin()? {
            Some(s) => println!("{} ({})", s.username, s.display_name),
            None => {
                eprintln!("no super administrator yet (first-run setup is due)");
                return Ok(1);
            }
        },
        SuperAdminCommand::Transfer { username } => {
            let u = find_user(&catalog, &username)?;
            let to: UserId = u.id;
            catalog.writer()?.transfer_super_admin(
                &Actor::system(),
                to,
                icv_catalog::time::now_ms(),
            )?;
            eprintln!("{} is now the super administrator", u.username);
        }
    }
    Ok(0)
}

fn on_off(name: &str, v: &str) -> Result<bool> {
    match v.to_ascii_lowercase().as_str() {
        "on" | "true" | "yes" | "1" => Ok(true),
        "off" | "false" | "no" | "0" => Ok(false),
        _ => bail!("--{name} is on or off"),
    }
}

pub fn network(settings: &Settings, c: NetworkCommand, json: bool) -> Result<u8> {
    let catalog = open_catalog(settings)?;
    let stored: Option<NetworkSettings> = catalog.reader()?.setting(icv_server::net::SETTING)?;
    let now = icv_catalog::time::now_ms();
    let save = |s: &NetworkSettings| -> Result<()> {
        catalog
            .writer()?
            .set_setting(&Actor::system(), icv_server::net::SETTING, s, now)?;
        Ok(())
    };
    match c {
        NetworkCommand::Show => {
            let overrides = NetworkOverrides::from_env().map_err(|e| anyhow!(e))?;
            let runtime = std::fs::read_to_string(settings.data_dir.join("server.json"))
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
            let out = serde_json::json!({
                "saved": stored.clone().unwrap_or_default(),
                "overridden_by_environment": overrides.fields(),
                "effective": overrides.apply(&stored.unwrap_or_default()),
                "running": runtime,
            });
            if json {
                println!("{out}");
            } else {
                println!("{}", serde_json::to_string_pretty(&out)?);
            }
        }
        NetworkCommand::Reset => {
            save(&NetworkSettings::default())?;
            eprintln!(
                "the network settings are back to the defaults (HTTP on port {}); a running server applies them within seconds",
                icv_server::net::DEFAULT_HTTP_PORT
            );
        }
        NetworkCommand::Set {
            http_port,
            https,
            https_port,
            certificate,
            private_key,
            redirect,
        } => {
            let mut s = stored.unwrap_or_default();
            if let Some(p) = http_port {
                s.http_port = p;
            }
            if let Some(v) = https {
                s.https_enabled = on_off("https", &v)?;
            }
            if let Some(p) = https_port {
                s.https_port = p;
            }
            if let Some(c) = certificate {
                s.certificate_path = Some(c);
            }
            if let Some(k) = private_key {
                s.private_key_path = Some(k);
            }
            if let Some(v) = redirect {
                s.redirect_http_to_https = on_off("redirect", &v)?;
            }
            if !s.https_enabled {
                s.redirect_http_to_https = false;
            }
            save(&s)?;
            eprintln!(
                "saved; a running server applies them within seconds (or keeps the old ones and says why on the settings page)"
            );
        }
    }
    Ok(0)
}

/// Asks the running server for its health, when one runs (it writes
/// `server.json` in the data folder). `None` when no server runs here.
pub fn server_health(settings: &Settings) -> Option<Result<()>> {
    let text = std::fs::read_to_string(settings.data_dir.join("server.json")).ok()?;
    let info: serde_json::Value = serde_json::from_str(&text).ok()?;
    let port = info["http_port"]
        .as_u64()
        .and_then(|p| u16::try_from(p).ok())?;
    // The address the server listens on; loopback when it listens on all.
    let ip = info["http_address"]
        .as_str()
        .and_then(|a| a.parse::<IpAddr>().ok())
        .filter(|ip| !ip.is_unspecified())
        .unwrap_or(IpAddr::from([127, 0, 0, 1]));
    Some(get_health(ip, port))
}

fn get_health(ip: IpAddr, port: u16) -> Result<()> {
    let addr = SocketAddr::new(ip, port);
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(5))
        .with_context(|| format!("nothing answers on port {port}"))?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    s.set_write_timeout(Some(Duration::from_secs(5)))?;
    s.write_all(
        b"GET /api/v1/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nAccept: application/json\r\n\r\n",
    )?;
    let mut buf = Vec::new();
    s.take(64 * 1024).read_to_end(&mut buf)?;
    let text = String::from_utf8_lossy(&buf);
    let status = text.split_whitespace().nth(1).unwrap_or("");
    if status == "200" {
        Ok(())
    } else {
        bail!("the server answered {status:?}")
    }
}
