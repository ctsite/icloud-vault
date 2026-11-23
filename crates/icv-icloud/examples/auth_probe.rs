//! Walks through Apple ID sign-in against a real account and prints what
//! Apple answers at each step, with credentials and personal data masked.
//!
//! ```text
//! auth_probe --state-dir DIR --apple-id-file FILE --password-file FILE sign-in
//! auth_probe --state-dir DIR --apple-id-file FILE --password-file FILE verify 123456
//! auth_probe --state-dir DIR request-code
//! auth_probe --state-dir DIR status
//! ```
//!
//! `sign-in` runs SRP. If Apple wants a second factor it asks the trusted
//! devices for a code and stops; `verify` continues with that code, and
//! `request-code` asks for a new one without signing in again. The session is
//! kept in `DIR/session.json` (mode 0600) and the masked exchanges are
//! appended to `DIR/probe.log`.
//!
//! Apple limits how many sign-ins an account may attempt in a while, and too
//! many failures lock the account: run `sign-in` sparingly and prefer
//! `status`, which only reuses the saved session.

use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use icv_icloud::auth::{Exchange, Observer};
use icv_icloud::{AccountLogin, AuthClient, CodeOutcome, Realm, SessionState, SignInOutcome};
use serde_json::Value;

#[derive(Parser)]
struct Args {
    /// Where the session and the log are kept.
    #[arg(long)]
    state_dir: PathBuf,
    /// File holding the Apple ID.
    #[arg(long)]
    apple_id_file: Option<PathBuf>,
    /// File holding the Apple ID password.
    #[arg(long)]
    password_file: Option<PathBuf>,
    /// The account is in mainland China.
    #[arg(long)]
    china: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Sign in with SRP; request a device code if a second factor is needed.
    SignIn,
    /// Submit the code shown on a trusted device.
    Verify {
        code: String,
        /// Do not run the escrow step even if Apple asks for it.
        #[arg(long)]
        skip_escrow: bool,
    },
    /// Ask the trusted devices for a new code, on the saved session.
    RequestCode,
    /// Check the saved session without signing in.
    Status,
    /// Drop the saved session but keep the trust token.
    ForgetSession,
    /// Show what is saved (masked).
    Show,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    create_private_dir(&args.state_dir)?;
    let log = Log::open(&args.state_dir.join("probe.log"))?;
    let session_path = args.state_dir.join("session.json");
    let mut state = load_state(&session_path)?;
    let realm = if args.china {
        Realm::china()
    } else {
        Realm::global()
    };

    log.line(&format!(
        "=== {} {}",
        unix_now(),
        match &args.command {
            Command::SignIn => "sign-in",
            Command::Verify { .. } => "verify",
            Command::RequestCode => "request-code",
            Command::Status => "status",
            Command::ForgetSession => "forget-session",
            Command::Show => "show",
        }
    ));

    match &args.command {
        Command::Show => {
            println!("{state:#?}");
            return Ok(());
        }
        Command::ForgetSession => {
            state.reset_keeping_trust();
            save_state(&session_path, &state)?;
            println!(
                "session dropped; trust token kept: {}",
                state.trust_token.is_some()
            );
            return Ok(());
        }
        _ => {}
    }

    let mut client = AuthClient::new(realm, state)?.with_observer(log.observer());
    let result = run(&args, &mut client, &log).await;
    save_state(&session_path, &client.state())?;
    if let Err(e) = &result {
        log.line(&format!("error: {e:#}"));
    }
    result
}

async fn run(args: &Args, client: &mut AuthClient, log: &Log) -> Result<()> {
    match &args.command {
        Command::SignIn => {
            let apple_id = read_secret(args.apple_id_file.as_deref(), "--apple-id-file")?;
            let password = read_secret(args.password_file.as_deref(), "--password-file")?;
            log.line(&format!(
                "trust token offered: {}",
                client.has_trust_token()
            ));
            let outcome = client.sign_in(&apple_id, &password).await?;
            log.line(&format!("sign-in outcome: {outcome:?}"));
            match outcome {
                SignInOutcome::Authenticated | SignInOutcome::EscrowRequired => {
                    if outcome == SignInOutcome::EscrowRequired {
                        client.complete_escrow(&password).await?;
                        log.line("escrow completed");
                    }
                    if finish(client, log).await?.is_trusted() {
                        Ok(())
                    } else {
                        log.line("the session is not trusted yet; asking for a second factor");
                        request_code(client, log).await
                    }
                }
                SignInOutcome::SecondFactorRequired {
                    security_keys: true,
                } => {
                    bail!("the account uses security keys, which are not supported")
                }
                SignInOutcome::SecondFactorRequired { .. } => request_code(client, log).await,
            }
        }
        Command::RequestCode => request_code(client, log).await,
        Command::Verify { code, skip_escrow } => {
            match client.submit_device_code(code.trim()).await? {
                CodeOutcome::Rejected => bail!("Apple rejected the code"),
                CodeOutcome::Accepted { escrow_required } => {
                    log.line(&format!(
                        "code accepted; escrow requested: {escrow_required}"
                    ));
                    if escrow_required && !skip_escrow {
                        let password =
                            read_secret(args.password_file.as_deref(), "--password-file")?;
                        client.complete_escrow(&password).await?;
                        log.line("escrow completed");
                    }
                    let trusted = client.trust().await?;
                    log.line(&format!("trust token received: {trusted}"));
                    finish(client, log).await.map(|_| ())
                }
            }
        }
        Command::Status => {
            match client.validate().await? {
                Some(login) => {
                    log.line("validate: session valid");
                    report(&login, log);
                    return Ok(());
                }
                None => log.line("validate: session not valid"),
            }
            match client.account_login().await {
                Ok(login) => {
                    log.line("accountLogin with the saved token: accepted");
                    report(&login, log);
                    Ok(())
                }
                Err(e) => bail!("accountLogin with the saved token failed: {e}"),
            }
        }
        Command::ForgetSession | Command::Show => unreachable!(),
    }
}

/// Reads the second-factor options (logged masked) and asks the trusted
/// devices for a code.
async fn request_code(client: &mut AuthClient, log: &Log) -> Result<()> {
    for html in [true, false] {
        let kind = if html { "html" } else { "json" };
        match client.two_factor_options(html).await {
            Ok(o) => {
                log.line(&format!(
                    "2FA options ({kind}): route {:?}, trusted devices {:?}, code length {:?}, \
                     phone numbers {}, security keys {}",
                    o.initial_route,
                    o.has_trusted_devices,
                    o.code_length,
                    o.phone_numbers.len(),
                    o.security_keys
                ));
                log.line(&format!(
                    "2FA options ({kind}) body: {}",
                    mask(&o.raw, None)
                ));
            }
            Err(e) => log.line(&format!("2FA options ({kind}) failed: {e}")),
        }
    }
    client.request_device_code().await?;
    log.line("device code requested; run `verify <code>` with the code shown on the device");
    Ok(())
}

async fn finish(client: &mut AuthClient, log: &Log) -> Result<AccountLogin> {
    let login = client.account_login().await?;
    report(&login, log);
    Ok(login)
}

fn report(login: &AccountLogin, log: &Log) {
    let ck = login.ckdatabasews.as_ref();
    log.line(&format!(
        "account: dsid present {}, hsaVersion {:?}, challenge required {}, trusted browser {}, \
         web access {:?}, ADP {}, repair needed {}, domainToUse {:?}, WEBAUTH-TOKEN cookie {}",
        login.dsid.is_some(),
        login.hsa_version,
        login.hsa_challenge_required,
        login.hsa_trusted_browser,
        login.web_access_allowed,
        login.adp_enabled,
        login.repair_needed,
        login.domain_to_use,
        login.webauth_token,
    ));
    log.line(&format!(
        "ckdatabasews: host {:?}, status {:?}, pcsRequired {:?}",
        ck.and_then(|c| url::Url::parse(&c.url).ok())
            .and_then(|u| u.host_str().map(mask_partition)),
        ck.and_then(|c| c.status.clone()),
        ck.and_then(|c| c.pcs_required),
    ));
    log.line(&format!("fully signed in: {}", login.is_trusted()));
}

// ---------------------------------------------------------------- logging

#[derive(Clone)]
struct Log {
    file: Arc<Mutex<fs::File>>,
}

impl Log {
    fn open(path: &Path) -> Result<Self> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)
            .with_context(|| format!("opening {}", path.display()))?;
        Ok(Self {
            file: Arc::new(Mutex::new(file)),
        })
    }

    fn line(&self, text: &str) {
        println!("{text}");
        if let Ok(mut f) = self.file.lock() {
            let _ = writeln!(f, "{text}");
        }
    }

    fn observer(&self) -> Observer {
        let log = self.clone();
        Arc::new(move |x: &Exchange<'_>| log.line(&describe(x)))
    }
}

/// Header values that are safe to show; everything else is reduced to its
/// length.
const SHOWN_HEADERS: &[&str] = &[
    "content-type",
    "retry-after",
    "x-apple-twosv-trust-eligible",
    "x-apple-edp",
    "x-apple-pdp",
    "x-apple-i-rscd",
    "x-apple-i-ercd",
    "x-apple-id-account-country",
];

/// JSON keys whose string values are safe to show.
const SHOWN_KEYS: &[&str] = &[
    "authType",
    "authenticationType",
    "protocol",
    "authInitialRoute",
    "pushMode",
    "mode",
    "status",
    "apnsTopic",
    "apnsEnvironment",
    "webSocketUrl",
    "domainToUse",
    "message",
    "ruiURLKey",
    "accountCountryCode",
    "countryCode",
    "locale",
];

fn describe(x: &Exchange<'_>) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "--> [{}] {} {}{} => {}",
        x.step,
        x.method,
        x.url.host_str().unwrap_or(""),
        x.url.path(),
        x.status.as_u16()
    );
    let mut names: Vec<&str> = x.headers.keys().map(|k| k.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    for name in names {
        for value in x.headers.get_all(name) {
            let value = value.to_str().unwrap_or("<binary>");
            let shown = if name == "set-cookie" {
                describe_cookie(value)
            } else if SHOWN_HEADERS.contains(&name) {
                value.to_owned()
            } else {
                format!("<{} bytes>", value.len())
            };
            let _ = writeln!(out, "    {name}: {shown}");
        }
    }
    let body = x.body.trim();
    if body.is_empty() {
        out.push_str("    body: <empty>");
    } else if let Ok(json) = serde_json::from_str::<Value>(body) {
        let _ = write!(out, "    body: {}", mask(&json, None));
    } else if body.starts_with('<') {
        let _ = write!(out, "    body: <html, {} bytes>", body.len());
    } else {
        let _ = write!(out, "    body: <text, {} bytes>", body.len());
    }
    out
}

/// Replaces the partition number at the start of a CloudKit host name
/// with `<NN>`: it identifies where the account lives.
fn mask_partition(host: &str) -> String {
    match host.split_once('-') {
        Some((p, rest))
            if p.len() > 1 && p.starts_with('p') && p[1..].bytes().all(|b| b.is_ascii_digit()) =>
        {
            format!("p<NN>-{rest}")
        }
        _ => host.to_owned(),
    }
}

fn describe_cookie(set_cookie: &str) -> String {
    match cookie::Cookie::parse(set_cookie) {
        Ok(c) => format!(
            "{}=<{} bytes> domain={:?} path={:?} expires={:?} max-age={:?}",
            c.name(),
            c.value().len(),
            c.domain(),
            c.path(),
            c.expires_datetime().map(|t| t.unix_timestamp()),
            c.max_age().map(|d| d.whole_seconds()),
        ),
        Err(_) => format!("<unparsed, {} bytes>", set_cookie.len()),
    }
}

/// Masks a JSON value: keys, booleans and numbers stay; strings are shown
/// only under [`SHOWN_KEYS`] or when they look like a service error code.
fn mask(value: &Value, key: Option<&str>) -> Value {
    match value {
        Value::String(s) => {
            let error_code = key == Some("code") && s.starts_with('-');
            if key.is_some_and(|k| SHOWN_KEYS.contains(&k)) || error_code {
                Value::String(s.clone())
            } else {
                Value::String(format!("<str {}>", s.len()))
            }
        }
        Value::Number(_) if matches!(key, Some("dsid" | "ckPartition" | "userPartition")) => {
            Value::String("<number>".into())
        }
        Value::Array(items) => {
            let mut shown: Vec<Value> = items.iter().take(3).map(|v| mask(v, key)).collect();
            if items.len() > 3 {
                shown.push(Value::String(format!("<{} more>", items.len() - 3)));
            }
            Value::Array(shown)
        }
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), mask(v, Some(k))))
                .collect(),
        ),
        other => other.clone(),
    }
}

// ---------------------------------------------------------------- files

fn create_private_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

fn read_secret(path: Option<&Path>, flag: &str) -> Result<String> {
    let path = path.with_context(|| format!("{flag} is required for this command"))?;
    let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let text = text.trim_end_matches(['\r', '\n']).to_owned();
    if text.is_empty() {
        bail!("{} is empty", path.display());
    }
    Ok(text)
}

fn load_state(path: &Path) -> Result<SessionState> {
    match fs::read_to_string(path) {
        Ok(text) => {
            serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(SessionState::new()),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

fn save_state(path: &Path, state: &SessionState) -> Result<()> {
    let tmp = path.with_extension("json.tmp");
    {
        let mut f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(serde_json::to_string_pretty(state)?.as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
