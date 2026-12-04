//! Update checks and upgrades from the website.
//!
//! * Checking: the server (never the browser) asks GitHub for the releases
//!   of the project's repository ([`github`], [`release`]), when an
//!   administrator opens the website and the last check is old, on a slow
//!   timer, or when asked. What it learns is kept in `<data>/updates.json`
//!   ([`store`]), with the administrators' "skip this version" and "remind
//!   me later". A failed check is quiet.
//! * How the instance was installed decides who can upgrade it
//!   ([`install`]): the QNAP package's manager ([`qpkg`]), a helper container
//!   through the Docker socket ([`helper`], [`docker`]), or nobody (the
//!   website shows the commands).
//! * Upgrading: the service fetches the new image (by digest, only from the
//!   project's repositories), backs up the database, pauses syncs and hands
//!   over to the runner, which replaces the container and puts the old one
//!   back when the new one does not pass its health check. The journal
//!   ([`record`]) survives the restart; whichever version runs afterwards
//!   finishes it: audit entry, notification, syncs resumed.

pub mod docker;
pub mod github;
pub mod helper;
pub mod install;
pub mod qpkg;
pub mod record;
pub mod release;
pub mod store;

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use http::StatusCode;
use icv_catalog::{Actor, AuditEntry, RunCause};
use serde::Serialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::auth::SessionAuth;
use crate::error::{ApiError, ApiResult};
use crate::messages::{self as m, Notice};
use crate::routes::settings::UpdateCheckSettings;
use crate::state::{AppState, Audience, ServerEvent};
use crate::util::{now_ms, parse_rfc3339, rfc3339, rfc3339_opt};

use self::docker::Docker;
use self::install::{Install, InstallMode, InstallOptions};
use self::qpkg::{ManagerClient, UpgradeOrder};
use self::record::{
    Backup, CodedMessage, Download, Failure, Journal, Outcome, PausedAccount, Request, Runner,
    RunnerState, Settled, StartedBy, Step, Target, UpgradeView, push_log,
};
use self::release::{KnownRelease, Release, SOURCE_URL, compare};
use self::store::{Store, Stored};

/// How updates are checked and upgrades run.
#[derive(Debug, Clone)]
pub struct UpdateOptions {
    github_api: String,
    /// Check when the last check is older (administrators opening the site).
    pub check_every: Duration,
    /// After a failed check, wait this long before trying again.
    pub retry_failed_after: Duration,
    /// The background timer.
    pub background_every: Duration,
    /// Where the Docker socket is mounted.
    pub docker_socket: PathBuf,
    /// This container's id, when known (tests); otherwise found.
    pub container_id: Option<String>,
    /// The QNAP package's manager, when known (tests); otherwise from
    /// `ICV_QPKG_MANAGER_URL` and `ICV_QPKG_TOKEN`.
    pub manager: Option<install::Manager>,
    /// How long the new version may take to pass its health check.
    pub health_timeout: Duration,
    /// How long the old version gets to stop.
    pub stop_timeout: Duration,
    pub pull_timeout: Duration,
    /// How often an unfinished upgrade is looked at.
    pub watch_every: Duration,
    /// A runner that is gone this long after taking over is given up on.
    pub runner_gone_after: Duration,
}

impl Default for UpdateOptions {
    fn default() -> Self {
        let (docker_socket, container_id) = docker_from_env();
        Self {
            github_api: github::api_base_from_env(),
            check_every: Duration::from_secs(6 * 3600),
            retry_failed_after: Duration::from_secs(3600),
            background_every: Duration::from_secs(12 * 3600),
            docker_socket: docker_socket.unwrap_or_else(|| PathBuf::from(docker::DEFAULT_SOCKET)),
            container_id,
            manager: None,
            health_timeout: Duration::from_secs(120),
            stop_timeout: Duration::from_secs(90),
            pull_timeout: Duration::from_secs(1800),
            watch_every: Duration::from_secs(2),
            runner_gone_after: Duration::from_secs(60),
        }
    }
}

/// The Docker socket and this container's id from the environment: in
/// debug builds `ICV_TEST_DOCKER_SOCKET` (an absolute path: a Unix socket,
/// such as a stand-in's) and `ICV_TEST_CONTAINER_ID`, so the upgrade
/// through the Docker socket can be tested from outside the program.
/// Release builds ignore both: a real installation only ever talks to the
/// Docker socket at its usual place and finds itself there.
fn docker_from_env() -> (Option<PathBuf>, Option<String>) {
    #[cfg(debug_assertions)]
    {
        docker_overrides(|k| std::env::var(k).ok())
    }
    #[cfg(not(debug_assertions))]
    {
        for k in ["ICV_TEST_DOCKER_SOCKET", "ICV_TEST_CONTAINER_ID"] {
            if std::env::var_os(k).is_some() {
                tracing::warn!("{k} is only for debug builds; it is ignored");
            }
        }
        (None, None)
    }
}

/// See [`docker_from_env`]; values that do not fit are refused (logged).
pub fn docker_overrides(get: impl Fn(&str) -> Option<String>) -> (Option<PathBuf>, Option<String>) {
    let socket = get("ICV_TEST_DOCKER_SOCKET")
        .filter(|v| !v.trim().is_empty())
        .and_then(|v| {
            let p = PathBuf::from(v.trim());
            if p.is_absolute() {
                Some(p)
            } else {
                tracing::error!("ICV_TEST_DOCKER_SOCKET must be an absolute path to a Unix socket; it is ignored");
                None
            }
        });
    let id = get("ICV_TEST_CONTAINER_ID")
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .and_then(|v| {
            let ok = v.len() <= 128
                && v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'));
            if ok {
                Some(v)
            } else {
                tracing::error!(
                    "ICV_TEST_CONTAINER_ID is not a container id or name; it is ignored"
                );
                None
            }
        });
    (socket, id)
}

impl UpdateOptions {
    pub fn github_api(&self) -> &str {
        &self.github_api
    }

    /// Asks a stand-in for GitHub at `base` instead (debug builds only, and
    /// only on a loopback address).
    pub fn use_github_stand_in(&mut self, base: &str) -> Result<(), String> {
        if !cfg!(debug_assertions) {
            return Err("only debug builds accept a stand-in for GitHub".into());
        }
        self.github_api = github::loopback_base(base)
            .ok_or_else(|| format!("{base} is not plain HTTP to a loopback address"))?;
        Ok(())
    }
}

/// What the server keeps about updates while it runs.
pub(crate) struct Updates {
    store: Store,
    journal: Journal,
    /// Guards read-modify-write of the store.
    lock: Mutex<()>,
    /// One check at a time.
    checking: tokio::sync::Mutex<()>,
    install: tokio::sync::Mutex<Option<(Instant, Install)>>,
    /// One upgrade start at a time.
    starting: tokio::sync::Mutex<()>,
    /// The upgrade this process is preparing (before handing over).
    preparing: Mutex<Option<String>>,
    /// Wakes the watcher.
    wake: tokio::sync::Notify,
}

impl Updates {
    pub(crate) fn new(data_dir: &std::path::Path) -> Self {
        Self {
            store: Store::new(data_dir),
            journal: Journal::new(data_dir),
            lock: Mutex::new(()),
            checking: tokio::sync::Mutex::new(()),
            install: tokio::sync::Mutex::new(None),
            starting: tokio::sync::Mutex::new(()),
            preparing: Mutex::new(None),
            wake: tokio::sync::Notify::new(),
        }
    }

    fn update_store(&self, f: impl FnOnce(&mut Stored)) -> Stored {
        let _g = self
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut s = self.store.load();
        f(&mut s);
        if let Err(e) = self.store.save(&s) {
            tracing::warn!(error = %e, "cannot save what the update check knows");
        }
        s
    }

    fn preparing(&self) -> Option<String> {
        self.preparing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn set_preparing(&self, id: Option<String>) {
        *self
            .preparing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = id;
    }

    /// Clears the upgrade being prepared, if it is still `id`.
    fn done_preparing(&self, id: &str) {
        let mut p = self
            .preparing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if p.as_deref() == Some(id) {
            *p = None;
        }
    }

    /// Whether an upgrade is being prepared that has not failed. A failed
    /// one shows as rolled back as soon as its failure is written, while
    /// the task that prepared it may still be finishing; a new upgrade may
    /// start from then on.
    fn preparing_unfailed(&self) -> bool {
        self.preparing().is_some_and(|id| {
            self.journal
                .request(&id)
                .is_none_or(|r| r.failure.is_none())
        })
    }
}

fn updates(state: &AppState) -> &Updates {
    &state.inner.updates
}

fn opts(state: &AppState) -> &UpdateOptions {
    &state.options().updates
}

// ---------------------------------------------------------------- status

/// The version that runs.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CurrentVersion {
    pub version: String,
    /// When it was built; null when unknown (a development build).
    pub built_at: Option<String>,
    /// The commit (short hash), or `unknown`.
    pub commit: String,
    /// This version's release, when the last check found it.
    pub release: Option<Release>,
}

/// How the instance was installed.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstallView {
    pub mode: InstallMode,
    /// `mode` is not `manual`.
    pub can_upgrade: bool,
    /// Why the website cannot upgrade although it looked possible (the
    /// Docker socket is there but cannot be used, ...).
    pub problem: Option<CodedMessage>,
    /// `manual`: the commands that upgrade a `docker compose` setup.
    pub commands: Vec<String>,
}

/// `GET /updates`.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub current: CurrentVersion,
    pub install: InstallView,
    pub source_url: String,
    /// The last check that reached GitHub.
    pub last_checked_at: Option<String>,
    /// The last check failed: `update.check_failed`.
    pub check_error: Option<CodedMessage>,
    /// The newest release newer than this one, in the chosen channels.
    pub available: Option<Release>,
    /// The oldest QNAP package that can run `available` (when it says).
    pub available_requires_package: Option<String>,
    pub skipped_version: Option<String>,
    /// "Remind me later": no reminders until then.
    pub remind_after: Option<String>,
    /// Remind now: available, not skipped, not postponed, no upgrade running.
    pub remind: bool,
    /// The latest upgrade, running or finished.
    pub upgrade: Option<UpgradeView>,
}

/// The upgrade commands of a `docker compose` setup.
pub const MANUAL_COMMANDS: &[&str] = &["docker compose pull", "docker compose up -d"];

async fn check_settings(state: &AppState) -> UpdateCheckSettings {
    state
        .db(|c| {
            Ok(c.reader()?
                .setting::<UpdateCheckSettings>(crate::routes::settings::KEY_UPDATES)?
                .unwrap_or_default())
        })
        .await
        .unwrap_or_default()
}

/// The newest release newer than `current` in the chosen channels.
fn available<'a>(s: &'a Stored, current: &str, previews: bool) -> Option<&'a KnownRelease> {
    s.service
        .releases
        .iter()
        .filter(|r| previews || !r.release.prerelease)
        .filter(|r| compare(&r.release.version, current) == std::cmp::Ordering::Greater)
        .max_by(|a, b| compare(&a.release.version, &b.release.version))
}

/// The version to remind about now, if any.
fn remind_version(
    s: &Stored,
    current: &str,
    previews: bool,
    upgrading: bool,
    now: i64,
) -> Option<String> {
    let offer = available(s, current, previews)?;
    if Some(&offer.release.version) == s.skipped_version.as_ref()
        || s.remind_after.is_some_and(|t| t > now)
        || upgrading
    {
        return None;
    }
    Some(offer.release.version.clone())
}

/// How the instance was installed (looked at again after a minute).
pub(crate) async fn install(state: &AppState, fresh: bool) -> Install {
    let mut cached = updates(state).install.lock().await;
    if !fresh
        && let Some((at, i)) = cached.as_ref()
        && at.elapsed() < install::CACHE_FOR
    {
        return i.clone();
    }
    let o = InstallOptions {
        data_dir: state.options().data_dir.clone(),
        socket: opts(state).docker_socket.clone(),
        container_id: opts(state).container_id.clone(),
        manager: opts(state).manager.clone(),
    };
    let found = install::detect(&o).await;
    *cached = Some((Instant::now(), found.clone()));
    found
}

/// The latest upgrade, as the website shows it.
pub(crate) fn latest_upgrade(state: &AppState) -> Option<UpgradeView> {
    let j = &updates(state).journal;
    let id = j.latest()?;
    let req = j.request(&id)?;
    Some(UpgradeView::of(&req, j.runner(&id).as_ref()))
}

fn upgrade_running(state: &AppState) -> bool {
    latest_upgrade(state).is_some_and(|u| u.state == Outcome::Running)
}

/// Whether an upgrade is being prepared or runs (a port change waits).
pub(crate) fn upgrade_busy(state: &AppState) -> bool {
    upgrade_running(state)
        || updates(state).preparing_unfailed()
        || updates(state).starting.try_lock().is_err()
}

/// The newest release of the QNAP package the update check knows.
pub(crate) fn newest_package_release(state: &AppState) -> Option<String> {
    updates(state)
        .store
        .load()
        .package
        .releases
        .iter()
        .filter(|r| !r.release.prerelease)
        .max_by(|a, b| compare(&a.release.version, &b.release.version))
        .map(|r| r.release.version.clone())
}

/// Everything About and updates shows.
pub(crate) async fn status(state: &AppState) -> UpdateStatus {
    let settings = check_settings(state).await;
    let s = updates(state).store.load();
    let o = state.options();
    let now = now_ms();
    let inst = install(state, false).await;
    let upgrade = latest_upgrade(state);
    let upgrading = upgrade
        .as_ref()
        .is_some_and(|u| u.state == Outcome::Running);
    let offer = available(&s, &o.version, settings.include_prereleases);
    UpdateStatus {
        current: CurrentVersion {
            version: o.version.clone(),
            built_at: o.built_at.clone(),
            commit: o.commit.clone(),
            release: s
                .service
                .releases
                .iter()
                .find(|r| compare(&r.release.version, &o.version) == std::cmp::Ordering::Equal)
                .map(|r| r.release.clone()),
        },
        install: InstallView {
            mode: inst.mode,
            can_upgrade: inst.mode != InstallMode::Manual,
            problem: inst.problem.clone(),
            commands: if inst.mode == InstallMode::Manual {
                MANUAL_COMMANDS.iter().map(|c| (*c).to_owned()).collect()
            } else {
                Vec::new()
            },
        },
        source_url: SOURCE_URL.to_owned(),
        last_checked_at: rfc3339_opt(s.last_checked_at),
        check_error: s
            .check_failed
            .then(|| CodedMessage::new("update.check_failed", m::UPDATE_CHECK_FAILED)),
        available: offer.map(|r| r.release.clone()),
        available_requires_package: offer.and_then(|r| r.requires_package.clone()),
        skipped_version: s.skipped_version.clone(),
        remind_after: s.remind_after.filter(|t| *t > now).map(rfc3339),
        remind: remind_version(&s, &o.version, settings.include_prereleases, upgrading, now)
            .is_some(),
        upgrade,
    }
}

/// The version to remind administrators about (the navigation's dot).
pub(crate) async fn reminder(state: &AppState) -> Option<String> {
    let settings = check_settings(state).await;
    let s = updates(state).store.load();
    remind_version(
        &s,
        &state.options().version,
        settings.include_prereleases,
        upgrade_running(state),
        now_ms(),
    )
}

fn changed(state: &AppState) {
    state.publish(ServerEvent {
        audience: Audience::Administrators,
        event: "updates.changed".into(),
        data: json!({}),
    });
}

// ---------------------------------------------------------------- checks

/// Starts a check in the background when automatic checks are on and the
/// last one is old enough.
pub(crate) async fn check_if_due(state: &AppState) {
    if !check_settings(state).await.automatic {
        return;
    }
    let s = updates(state).store.load();
    let now = now_ms();
    if s.rate_limited_until.is_some_and(|t| t > now) {
        return;
    }
    let wait = if s.check_failed {
        opts(state).retry_failed_after
    } else {
        opts(state).check_every
    };
    let due = s
        .last_attempt_at
        .is_none_or(|t| now - t >= i64::try_from(wait.as_millis()).unwrap_or(i64::MAX));
    if due {
        let st = state.clone();
        tokio::spawn(async move { check_now(&st).await });
    }
}

/// Asks GitHub now (one check at a time; a second caller waits for the
/// first and does not ask again).
pub(crate) async fn check_now(state: &AppState) {
    let started = now_ms();
    let _g = updates(state).checking.lock().await;
    if updates(state)
        .store
        .load()
        .last_attempt_at
        .is_some_and(|t| t >= started)
    {
        return;
    }
    let s = updates(state).store.load();
    let now = now_ms();
    if s.rate_limited_until.is_some_and(|t| t > now) {
        updates(state).update_store(|s| {
            s.last_attempt_at = Some(now);
            s.check_failed = true;
        });
        changed(state);
        return;
    }
    let gh = github::Github::new(opts(state).github_api());
    let service = gh
        .releases(release::REPOSITORY, s.service.etag.as_deref(), now)
        .await;
    let want_package = install(state, false).await.mode == InstallMode::Qpkg;
    let package = if want_package && service.is_ok() {
        Some(
            gh.releases(release::PACKAGE_REPOSITORY, s.package.etag.as_deref(), now)
                .await,
        )
    } else {
        None
    };
    let stored = updates(state).update_store(|s| {
        s.last_attempt_at = Some(now);
        match &service {
            Ok(fetched) => {
                s.check_failed = false;
                s.last_checked_at = Some(now);
                s.rate_limited_until = None;
                if let github::Fetched::Releases(list, etag) = fetched {
                    s.service.releases = list.clone();
                    s.service.etag = etag.clone();
                }
            }
            Err(e) => {
                tracing::info!(error = %e, "the update check did not reach GitHub");
                s.check_failed = true;
                if let github::FetchError::RateLimited { until_ms } = e {
                    s.rate_limited_until = Some(*until_ms);
                }
            }
        }
        if let Some(Ok(github::Fetched::Releases(list, etag))) = &package {
            s.package.releases = list.clone();
            s.package.etag = etag.clone();
        }
    });
    notify_new_version(state, &stored).await;
    changed(state);
}

/// Tells the administrators about a new version, once per version.
async fn notify_new_version(state: &AppState, s: &Stored) {
    let settings = check_settings(state).await;
    let Some(v) = remind_version(
        s,
        &state.options().version,
        settings.include_prereleases,
        upgrade_running(state),
        now_ms(),
    ) else {
        return;
    };
    if s.notified.contains(&v) {
        return;
    }
    updates(state).update_store(|s| {
        if !s.notified.contains(&v) {
            s.notified.push(v.clone());
        }
    });
    let notice =
        Notice::new(m::NOTE_UPDATE_TITLE, Some(m::NOTE_UPDATE_BODY)).arg("version", v.as_str());
    crate::notify_admins(state, "update.available", "info", notice, None).await;
}

// ------------------------------------------------- skip and remind later

pub(crate) async fn skip(state: &AppState, who: &SessionAuth, version: &str) -> ApiResult<()> {
    let settings = check_settings(state).await;
    let s = updates(state).store.load();
    let offer = available(&s, &state.options().version, settings.include_prereleases);
    if offer.map(|r| r.release.version.as_str()) != Some(version) {
        return Err(
            ApiError::new(StatusCode::CONFLICT, "update.version_unavailable")
                .arg("version", version),
        );
    }
    let v = version.to_owned();
    updates(state).update_store(|s| s.skipped_version = Some(v.clone()));
    audit(
        state,
        who.actor(),
        "updates.skip",
        json!({ "version": version }),
    )
    .await;
    changed(state);
    Ok(())
}

pub(crate) async fn unskip(state: &AppState, who: &SessionAuth) {
    let mut was = None;
    updates(state).update_store(|s| was = s.skipped_version.take());
    if let Some(v) = was {
        audit(
            state,
            who.actor(),
            "updates.unskip",
            json!({ "version": v }),
        )
        .await;
    }
    changed(state);
}

/// No reminders for this long ("remind me later").
pub const REMIND_LATER: Duration = Duration::from_secs(7 * 24 * 3600);

pub(crate) fn remind_later(state: &AppState) {
    let until = now_ms() + i64::try_from(REMIND_LATER.as_millis()).unwrap_or(0);
    updates(state).update_store(|s| s.remind_after = Some(until));
    changed(state);
}

async fn audit(state: &AppState, actor: Actor, action: &'static str, detail: Value) {
    let now = now_ms();
    let r = state
        .db(move |c| {
            c.writer()?
                .record_audit(&actor, &AuditEntry::new(action).detail(detail), now)
        })
        .await;
    if let Err(e) = r {
        tracing::warn!(error = %e.code, action, "cannot write the audit entry");
    }
}

// --------------------------------------------------------------- upgrade

/// Starts an upgrade to `version` (administrators). Answers at once; the
/// work goes on in the background.
pub(crate) async fn start_upgrade(
    state: &AppState,
    who: &SessionAuth,
    version: &str,
) -> ApiResult<UpgradeView> {
    let Ok(_one) = updates(state).starting.try_lock() else {
        return Err(ApiError::new(StatusCode::CONFLICT, "upgrade.in_progress"));
    };
    if upgrade_running(state) || updates(state).preparing_unfailed() || crate::ports::busy(state) {
        return Err(ApiError::new(StatusCode::CONFLICT, "upgrade.in_progress"));
    }
    // A move of accounts' folders finishes first (it takes seconds).
    if crate::folders::moving(state).await {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "upgrade.folders_moving",
        ));
    }
    let inst = install(state, true).await;
    if inst.mode == InstallMode::Manual {
        return Err(ApiError::new(StatusCode::CONFLICT, "upgrade.manual_only"));
    }
    let settings = check_settings(state).await;
    let s = updates(state).store.load();
    let o = state.options();
    let offer = available(&s, &o.version, settings.include_prereleases)
        .filter(|r| r.release.version == version)
        .cloned()
        .ok_or_else(|| {
            ApiError::new(StatusCode::CONFLICT, "update.version_unavailable")
                .arg("version", version)
        })?;
    let Some(image) = offer.image.clone() else {
        return Err(ApiError::new(StatusCode::CONFLICT, "upgrade.no_image").arg("version", version));
    };
    let now = now_ms();
    let id = Journal::new_id(now);
    let (runner, target) = match inst.mode {
        InstallMode::Qpkg => {
            let Some(manager) = inst.manager.as_ref() else {
                return Err(ApiError::new(StatusCode::CONFLICT, "upgrade.manual_only"));
            };
            let info = ManagerClient::new(manager).info().await.map_err(|e| {
                tracing::warn!(error = %e, "the package's manager did not answer");
                ApiError::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "upgrade.runner_unreachable",
                )
            })?;
            let too_old = offer
                .requires_package
                .as_deref()
                .is_some_and(|need| compare(&info.manager, need) == std::cmp::Ordering::Less);
            if too_old || info.protocol != qpkg::PROTOCOL || !qpkg::supports(&info, version) {
                let required = offer.requires_package.clone().unwrap_or_else(|| "?".into());
                return Err(
                    ApiError::new(StatusCode::CONFLICT, "upgrade.package_too_old")
                        .arg("version", version)
                        .arg("required", required),
                );
            }
            (Runner::Qpkg, None)
        }
        InstallMode::DockerSocket => {
            let Some(c) = inst.container.as_ref() else {
                return Err(ApiError::new(StatusCode::CONFLICT, "upgrade.manual_only"));
            };
            (
                Runner::DockerSocket,
                Some(Target {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    helper: format!("{}-upgrade", c.name),
                }),
            )
        }
        InstallMode::Manual => unreachable!(),
    };
    let mut req = Request {
        format: 1,
        id: id.clone(),
        from: o.version.clone(),
        to: offer.release.version.clone(),
        runner,
        image: image.reference(),
        started_at: now,
        started_by: Some(StartedBy {
            id: who.user.id.to_string(),
            username: who.user.username.clone(),
            display_name: who.user.display_name.clone(),
            avatar_color: crate::routes::views::UserSummary::from(&who.user).avatar_color,
        }),
        target,
        health_timeout_secs: opts(state).health_timeout.as_secs(),
        stop_timeout_secs: opts(state).stop_timeout.as_secs(),
        step: Step::Download,
        step_started_at: now,
        download: Download::default(),
        backup: None,
        paused_accounts: Vec::new(),
        new_features: offer.release.notes.added.clone(),
        handed_over_at: None,
        failure: None,
        finished_at: None,
        log: Vec::new(),
    };
    push_log(
        &mut req.log,
        now,
        &format!("Upgrade from {} to {} started", req.from, req.to),
    );
    updates(state)
        .journal
        .save_request(&req)
        .map_err(ApiError::internal)?;
    updates(state).set_preparing(Some(id.clone()));
    audit(
        state,
        who.actor(),
        "upgrade.start",
        json!({ "version": req.to, "from": req.from }),
    )
    .await;
    let view = UpgradeView::of(&req, None);
    changed(state);
    let st = state.clone();
    tokio::spawn(async move {
        prepare(&st, inst, req).await;
        updates(&st).done_preparing(&id);
        updates(&st).wake.notify_one();
    });
    Ok(view)
}

/// The service's part: fetch, back up, pause, hand over.
async fn prepare(state: &AppState, inst: Install, mut req: Request) {
    let j = updates(state).journal.clone();
    let save = |req: &Request| save_request(&j, req);
    let fail = |req: &mut Request, summary: CodedMessage, reason: CodedMessage| {
        let now = now_ms();
        push_log(
            &mut req.log,
            now,
            &format!("The upgrade stopped: {}", reason.english()),
        );
        req.failure = Some(Failure { summary, reason });
        req.finished_at = Some(now);
    };
    let not_started = || CodedMessage::new("upgrade.not_started", m::UPGRADE_NOT_STARTED);

    // 1. The new image.
    let fetched = match req.runner {
        Runner::DockerSocket => fetch_with_docker(state, &inst, &mut req, &j).await,
        Runner::Qpkg => fetch_with_manager(state, &inst, &mut req, &j).await,
    };
    if let Err(reason) = fetched {
        fail(&mut req, not_started(), reason);
        save(&req);
        settle(state, &req, Outcome::RolledBack).await;
        return;
    }

    // 2. Syncs pause at a safe point; the database is copied.
    req.step = Step::Backup;
    req.step_started_at = now_ms();
    req.paused_accounts = pause_syncs(state).await;
    if !req.paused_accounts.is_empty() {
        push_log(
            &mut req.log,
            now_ms(),
            &format!(
                "Paused {} running syncs at a safe point",
                req.paused_accounts.len()
            ),
        );
    }
    save(&req);
    match backup(state, &req.from).await {
        Ok(b) => {
            push_log(
                &mut req.log,
                now_ms(),
                &format!(
                    "Backed up the database to {} ({} bytes)",
                    b.file_name, b.size_bytes
                ),
            );
            req.backup = Some(b);
        }
        Err(reason) => {
            resume_paused(state, &req, true).await;
            fail(&mut req, not_started(), reason);
            cancel_with_manager(&inst, &req).await;
            save(&req);
            settle(state, &req, Outcome::RolledBack).await;
            return;
        }
    }

    // 3. Hand over.
    req.step = Step::Stop;
    req.step_started_at = now_ms();
    push_log(
        &mut req.log,
        now_ms(),
        &format!("Stopping icloud-vault {}", req.from),
    );
    save(&req);
    let handed = match req.runner {
        Runner::DockerSocket => start_helper(state, &inst, &req).await,
        Runner::Qpkg => proceed_with_manager(&inst, &req).await,
    };
    match handed {
        Ok(()) => {
            req.handed_over_at = Some(now_ms());
            save(&req);
        }
        Err(reason) => {
            resume_paused(state, &req, true).await;
            fail(&mut req, not_started(), reason);
            cancel_with_manager(&inst, &req).await;
            save(&req);
            settle(state, &req, Outcome::RolledBack).await;
        }
    }
}

fn save_request(j: &Journal, req: &Request) {
    if let Err(e) = j.save_request(req) {
        tracing::warn!(error = %e, "cannot write the upgrade journal");
    }
}

fn download_failed() -> CodedMessage {
    CodedMessage::new("upgrade.download_failed", m::UPGRADE_DOWNLOAD_FAILED)
}

async fn fetch_with_docker(
    state: &AppState,
    inst: &Install,
    req: &mut Request,
    j: &Journal,
) -> Result<(), CodedMessage> {
    let save = |r: &Request| save_request(j, r);
    let Some(docker) = inst.docker.as_ref() else {
        return Err(download_failed());
    };
    let started = Instant::now();
    let have = docker.inspect_image(&req.image).await.ok().flatten();
    if have.is_none() {
        push_log(
            &mut req.log,
            now_ms(),
            &format!("Downloading {}", req.image),
        );
        save(req);
        let progress = Mutex::new((Instant::now(), req.clone()));
        let result = docker
            .pull(
                &req.image,
                |done, total| {
                    let mut p = progress
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    p.1.download.done_bytes = done;
                    p.1.download.total_bytes = total;
                    if p.0.elapsed() >= Duration::from_secs(1) {
                        p.0 = Instant::now();
                        save(&p.1);
                    }
                },
                opts(state).pull_timeout,
            )
            .await;
        let p = progress
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        req.download = p.1.download;
        if let Err(e) = result {
            push_log(&mut req.log, now_ms(), &format!("The download failed: {e}"));
            return Err(download_failed());
        }
    }
    // The daemon checks the content against the digest; make sure the
    // image is there under it.
    match docker.inspect_image(&req.image).await {
        Ok(Some(img)) => {
            let size = img.get("Size").and_then(Value::as_u64).unwrap_or(0);
            if req.download.total_bytes == 0 {
                req.download.total_bytes = size;
            }
            req.download.done_bytes = req.download.total_bytes;
        }
        _ => {
            push_log(
                &mut req.log,
                now_ms(),
                "The image is not there after the download",
            );
            return Err(download_failed());
        }
    }
    req.download.seconds = Some((started.elapsed().as_secs_f64() * 10.0).round() / 10.0);
    push_log(
        &mut req.log,
        now_ms(),
        "Download complete; the image matches the release's digest",
    );
    save(req);
    Ok(())
}

async fn fetch_with_manager(
    state: &AppState,
    inst: &Install,
    req: &mut Request,
    j: &Journal,
) -> Result<(), CodedMessage> {
    let save = |r: &Request| save_request(j, r);
    let Some(m) = inst.manager.as_ref() else {
        return Err(download_failed());
    };
    let client = ManagerClient::new(m);
    let started = Instant::now();
    let order = UpgradeOrder {
        id: req.id.clone(),
        from: req.from.clone(),
        to: req.to.clone(),
        image: req.image.clone(),
        health_timeout_seconds: req.health_timeout_secs,
        stop_timeout_seconds: req.stop_timeout_secs,
    };
    if let Err(e) = client.order(&order).await {
        push_log(
            &mut req.log,
            now_ms(),
            &format!("The package's manager refused: {e}"),
        );
        return Err(CodedMessage::new(
            "upgrade.runner_unreachable",
            m::UPGRADE_RUNNER_UNREACHABLE,
        ));
    }
    push_log(
        &mut req.log,
        now_ms(),
        "The QNAP package is downloading the new version",
    );
    save(req);
    let deadline = Instant::now() + opts(state).pull_timeout;
    let mut failures = 0;
    loop {
        tokio::time::sleep(opts(state).watch_every).await;
        match client.job(&req.id).await {
            Ok(job) => {
                failures = 0;
                if let Some(d) = &job.download {
                    req.download.done_bytes = d.done_bytes;
                    req.download.total_bytes = d.total_bytes;
                }
                match job.state.as_str() {
                    "ready" => break,
                    "preparing" => save(req),
                    other => {
                        push_log(
                            &mut req.log,
                            now_ms(),
                            &format!("The package's manager says {other}"),
                        );
                        return Err(download_failed());
                    }
                }
            }
            Err(e) => {
                failures += 1;
                if failures > 10 {
                    push_log(
                        &mut req.log,
                        now_ms(),
                        &format!("The package's manager stopped answering: {e}"),
                    );
                    return Err(CodedMessage::new(
                        "upgrade.runner_unreachable",
                        m::UPGRADE_RUNNER_UNREACHABLE,
                    ));
                }
            }
        }
        if Instant::now() > deadline {
            return Err(download_failed());
        }
    }
    req.download.seconds = Some((started.elapsed().as_secs_f64() * 10.0).round() / 10.0);
    req.download.done_bytes = req.download.total_bytes;
    push_log(&mut req.log, now_ms(), "Download complete");
    save(req);
    Ok(())
}

async fn proceed_with_manager(inst: &Install, req: &Request) -> Result<(), CodedMessage> {
    let Some(m) = inst.manager.as_ref() else {
        return Err(CodedMessage::new(
            "upgrade.runner_unreachable",
            m::UPGRADE_RUNNER_UNREACHABLE,
        ));
    };
    ManagerClient::new(m)
        .proceed(&req.id)
        .await
        .map(|_| ())
        .map_err(|e| {
            tracing::warn!(error = %e, "the package's manager did not take over");
            CodedMessage::new("upgrade.runner_unreachable", m::UPGRADE_RUNNER_UNREACHABLE)
        })
}

async fn cancel_with_manager(inst: &Install, req: &Request) {
    if let (Runner::Qpkg, Some(m)) = (req.runner, inst.manager.as_ref()) {
        let _ = ManagerClient::new(m).cancel(&req.id).await;
    }
}

/// Pauses the running syncs; returns their accounts.
pub(crate) async fn pause_syncs(state: &AppState) -> Vec<PausedAccount> {
    let accounts = state
        .db(|c| c.reader()?.accounts())
        .await
        .unwrap_or_default();
    let mut out = Vec::new();
    for a in accounts {
        if state.engine().is_running(a.id) && state.engine().set_paused(a.id, true) {
            out.push(PausedAccount {
                id: a.id.to_string(),
                name: a.display_name,
            });
        }
    }
    out
}

/// Continues the syncs an upgrade paused: in this process (the upgrade
/// stopped before handing over) or, after a restart, as new runs.
async fn resume_paused(state: &AppState, req: &Request, same_process: bool) {
    resume_accounts(state, &req.paused_accounts, same_process).await;
}

/// How long a paused sync waits for the account to be free (the engine
/// empties the trash of every account when it starts) before it gives up.
const RESUME_PATIENCE: Duration = Duration::from_secs(600);

/// Continues the syncs of `accounts`: a run this process paused goes on
/// where it stopped (`same_process`); otherwise a new run starts, once
/// the engine's own work on the account (emptying the trash as it starts)
/// leaves it free. A sync that already runs (the scheduler continues
/// one the restart interrupted) is the continuation.
pub(crate) async fn resume_accounts(
    state: &AppState,
    accounts: &[PausedAccount],
    same_process: bool,
) {
    for a in accounts {
        let Ok(id) = a.id.parse::<i64>() else {
            continue;
        };
        let id = icv_catalog::AccountId::new(id);
        // Only a sync that is paused here: the account may be held by the
        // engine's other work, which has nothing to go on with.
        if same_process && state.engine().is_paused(id) && state.engine().set_paused(id, false) {
            continue;
        }
        let st = state.clone();
        tokio::spawn(async move { continue_sync(&st, id).await });
    }
}

/// Starts a run for a sync that was paused, waiting while the account is
/// held by other work.
async fn continue_sync(state: &AppState, id: icv_catalog::AccountId) {
    let deadline = Instant::now() + RESUME_PATIENCE;
    let every = opts(state).watch_every.max(Duration::from_millis(50));
    loop {
        match state
            .start_sync(id, icv_engine::SyncMode::Auto, RunCause::Manual, None)
            .await
        {
            Ok(_) => return,
            Err(crate::sync::StartRefused::AlreadyRunning) => {
                if sync_runs(state, id).await {
                    return;
                }
            }
            Err(e) => {
                tracing::info!(account = id.get(), error = ?e, "could not continue a paused sync");
                return;
            }
        }
        if Instant::now() > deadline {
            tracing::warn!(
                account = id.get(),
                "could not continue a paused sync: the account stayed busy"
            );
            return;
        }
        tokio::select! {
            () = tokio::time::sleep(every) => {}
            () = state.inner.stop.cancelled() => return,
        }
    }
}

/// Whether a sync of the account is under way (its run is recorded).
async fn sync_runs(state: &AppState, id: icv_catalog::AccountId) -> bool {
    state
        .db(move |c| c.reader()?.sync_runs(id, None, 1))
        .await
        .ok()
        .and_then(|runs| {
            runs.first()
                .map(|r| r.status == icv_catalog::RunStatus::Running)
        })
        .unwrap_or(false)
}

/// Copies the database to `icloud-vault-<from>.db` next to it.
async fn backup(state: &AppState, from: &str) -> Result<Backup, CodedMessage> {
    let dir = state.options().data_dir.clone();
    let name = format!("icloud-vault-{}.db", sanitize(from));
    let path = dir.join(&name);
    let db_size = std::fs::metadata(dir.join(helper::CATALOG_FILE))
        .map(|m| m.len())
        .unwrap_or(0);
    let free = free_bytes(&dir);
    let short = |free: u64| {
        CodedMessage::new("upgrade.backup_failed", m::UPGRADE_BACKUP_FAILED).arg("freeBytes", free)
    };
    if let Some(f) = free
        && f < db_size.saturating_mul(11) / 10 + (64 << 20)
    {
        return Err(short(f));
    }
    let p = path.clone();
    let made = state
        .db(move |c| {
            c.backup_to(&p)?;
            c.schema_version()
        })
        .await;
    match made {
        Ok(schema_version) => Ok(Backup {
            file_name: name,
            size_bytes: std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0),
            schema_version,
        }),
        Err(e) => {
            tracing::warn!(error = %e.code, "the database backup failed");
            let _ = std::fs::remove_file(&path);
            Err(short(free_bytes(&dir).unwrap_or(0)))
        }
    }
}

fn sanitize(version: &str) -> String {
    version
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(unix)]
fn free_bytes(dir: &std::path::Path) -> Option<u64> {
    let s = rustix::fs::statvfs(dir).ok()?;
    Some(s.f_bavail.saturating_mul(s.f_frsize))
}

#[cfg(not(unix))]
fn free_bytes(_dir: &std::path::Path) -> Option<u64> {
    None
}

/// Creates and starts the helper container (the new image, running
/// `upgrade-helper`), with the Docker socket and the data folder.
async fn start_helper(state: &AppState, inst: &Install, req: &Request) -> Result<(), CodedMessage> {
    let unknown = || CodedMessage::new("upgrade.runner_failed", m::UPGRADE_RUNNER_FAILED);
    let (Some(docker), Some(me), Some(target)) = (
        inst.docker.as_ref(),
        inst.container.as_ref(),
        req.target.as_ref(),
    ) else {
        return Err(unknown());
    };
    let new_image = docker.inspect_image(&req.image).await.ok().flatten();
    let body = helper_body(state, &me.inspect, new_image.as_ref(), req);
    // A helper left by an earlier upgrade goes first.
    if let Ok(Some(old)) = docker.inspect_container(&target.helper).await {
        let running = old.pointer("/State/Running").and_then(Value::as_bool) == Some(true);
        if running {
            return Err(unknown());
        }
        let _ = docker.remove(&target.helper).await;
    }
    let id = docker
        .create_container(&target.helper, &body)
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, "cannot create the upgrade helper");
            unknown()
        })?;
    docker.start(&id).await.map_err(|e| {
        tracing::warn!(error = %e, "cannot start the upgrade helper");
        unknown()
    })?;
    Ok(())
}

/// The helper container's configuration: the new image, the socket and
/// the data folder at the same places, this container's user, groups and
/// resource limits, no network, restarted when it fails.
pub fn helper_body(state: &AppState, me: &Value, image: Option<&Value>, req: &Request) -> Value {
    let o = state.options();
    let socket = &opts(state).docker_socket;
    let socket_source = install::mount_source(me, socket)
        .map(|m| m.source)
        .unwrap_or_else(|| docker::DEFAULT_SOCKET.to_owned());
    let mut binds = vec![Value::from(format!("{socket_source}:{}", socket.display()))];
    if let Some(d) = install::mount_source(me, &o.data_dir) {
        binds.push(d.bind().into());
    }
    let mut env: Vec<Value> = vec![format!("ICV_DATA_DIR={}", o.data_dir.display()).into()];
    if let Some(list) = me.pointer("/Config/Env").and_then(Value::as_array) {
        for e in list.iter().filter_map(Value::as_str) {
            if e.starts_with("PUID=") || e.starts_with("PGID=") || e.starts_with("TZ=") {
                env.push(e.into());
            }
        }
    }
    let mut host = serde_json::Map::new();
    host.insert("Binds".into(), binds.into());
    host.insert(
        "RestartPolicy".into(),
        json!({ "Name": "on-failure", "MaximumRetryCount": 3 }),
    );
    host.insert("NetworkMode".into(), "none".into());
    // The image's other volumes (the cache) as small in-memory folders:
    // otherwise Docker makes anonymous volumes that outlive the helper.
    let data = o.data_dir.display().to_string();
    let tmpfs: serde_json::Map<String, Value> = image
        .and_then(|i| i.pointer("/Config/Volumes"))
        .and_then(Value::as_object)
        .map(|v| {
            v.keys()
                .filter(|k| **k != data)
                .map(|k| (k.clone(), Value::from("size=1m")))
                .collect()
        })
        .unwrap_or_default();
    if !tmpfs.is_empty() {
        host.insert("Tmpfs".into(), tmpfs.into());
    }
    for key in [
        "GroupAdd",
        "NanoCpus",
        "CpuQuota",
        "CpuPeriod",
        "CpuShares",
        "Memory",
        "MemorySwap",
        "SecurityOpt",
    ] {
        if let Some(v) = me
            .pointer(&format!("/HostConfig/{key}"))
            .filter(|v| !v.is_null())
        {
            host.insert(key.into(), v.clone());
        }
    }
    json!({
        "Image": req.image,
        "Cmd": ["upgrade-helper", "--upgrade", req.id],
        "Env": env,
        "User": me.pointer("/Config/User").cloned().unwrap_or(Value::from("")),
        "Labels": {
            helper::LABEL_UPGRADE: req.id,
            helper::LABEL_ROLE: helper::ROLE_HELPER,
        },
        "Healthcheck": { "Test": ["NONE"] },
        "HostConfig": host,
    })
}

// --------------------------------------------------- finishing the record

/// Finishes an upgrade's record once: the audit entry, the notification,
/// the syncs it paused, the helper container.
async fn settle(state: &AppState, req: &Request, outcome: Outcome) {
    let j = &updates(state).journal;
    if j.settled(&req.id).is_some() {
        return;
    }
    let settled = Settled {
        at: now_ms(),
        by: state.options().version.clone(),
    };
    if let Err(e) = j.save_settled(&req.id, &settled) {
        tracing::warn!(error = %e, "cannot write the upgrade journal");
        return;
    }
    let detail = json!({ "version": req.to, "from": req.from, "upgrade": req.id });
    match outcome {
        Outcome::Succeeded => {
            tracing::info!(from = %req.from, to = %req.to, "the upgrade finished");
            audit(state, Actor::system(), "upgrade.done", detail).await;
            let n = Notice::new(m::NOTE_UPGRADED_TITLE, Some(m::NOTE_UPGRADED_BODY))
                .arg("version", req.to.as_str());
            crate::notify_admins(state, "upgrade.succeeded", "success", n, None).await;
        }
        _ => {
            tracing::warn!(from = %req.from, to = %req.to, "the upgrade did not finish");
            audit(state, Actor::system(), "upgrade.rolled_back", detail).await;
            let n = Notice::new(
                m::NOTE_UPGRADE_FAILED_TITLE,
                Some(m::NOTE_UPGRADE_FAILED_BODY),
            )
            .arg("version", req.to.as_str())
            .arg("from", req.from.as_str());
            crate::notify_admins(state, "upgrade.rolled_back", "error", n, None).await;
        }
    }
    if req.handed_over_at.is_some() {
        resume_paused(state, req, false).await;
        if let (Runner::DockerSocket, Some(t)) = (req.runner, req.target.as_ref()) {
            // The helper may still be exiting: wait for it, a little.
            let d = Docker::new(&opts(state).docker_socket);
            let helper = t.helper.clone();
            let upgrade = req.id.clone();
            tokio::spawn(async move {
                for _ in 0..120 {
                    match d.inspect_container(&helper).await {
                        Ok(Some(h)) => {
                            let mine = h
                                .pointer("/Config/Labels/icloud-vault.upgrade")
                                .and_then(Value::as_str)
                                == Some(upgrade.as_str());
                            if !mine {
                                return;
                            }
                            if h.pointer("/State/Running").and_then(Value::as_bool) != Some(true) {
                                let _ = d.remove(&helper).await;
                                return;
                            }
                        }
                        Ok(None) => return,
                        Err(_) => {}
                    }
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                tracing::warn!(container = %helper, "the upgrade helper did not end; remove it by hand");
            });
        }
    }
    // A finished upgrade may change what to remind about.
    let s = updates(state).store.load();
    notify_new_version(state, &s).await;
    changed(state);
}

/// Looks at the latest upgrade once. Returns whether it still runs.
pub(crate) async fn watch_once(state: &AppState) -> bool {
    let j = updates(state).journal.clone();
    let Some(id) = j.latest() else { return false };
    if j.settled(&id).is_some() {
        return false;
    }
    let Some(req) = j.request(&id) else {
        return false;
    };
    if req.failure.is_some() {
        settle(state, &req, Outcome::RolledBack).await;
        return false;
    }
    if req.handed_over_at.is_none() {
        if updates(state).preparing().as_deref() == Some(id.as_str()) {
            return true;
        }
        // The service that started it stopped before handing over.
        let mut req = req;
        let now = now_ms();
        push_log(
            &mut req.log,
            now,
            "The service stopped before the upgrade could go on",
        );
        req.failure = Some(Failure {
            summary: CodedMessage::new("upgrade.not_started", m::UPGRADE_NOT_STARTED),
            reason: CodedMessage::new("upgrade.unknown", m::UPGRADE_UNKNOWN),
        });
        req.finished_at = Some(now);
        let _ = j.save_request(&req);
        settle(state, &req, Outcome::RolledBack).await;
        return false;
    }
    let runner = j.runner(&id);
    if let Some(r) = runner.as_ref().filter(|r| r.finished()) {
        settle(state, &req, r.outcome).await;
        return false;
    }
    match req.runner {
        Runner::DockerSocket => watch_helper(state, &req, runner).await,
        Runner::Qpkg => watch_manager(state, &req, runner).await,
    }
}

/// Whether the helper still works on it; if it is gone, finishes the
/// record from what is known.
async fn watch_helper(state: &AppState, req: &Request, runner: Option<RunnerState>) -> bool {
    let Some(t) = req.target.as_ref() else {
        return false;
    };
    let docker = Docker::new(&opts(state).docker_socket);
    let alive = match docker.inspect_container(&t.helper).await {
        Ok(Some(h)) => {
            let status = h
                .pointer("/State/Status")
                .and_then(Value::as_str)
                .unwrap_or("");
            let code = h
                .pointer("/State/ExitCode")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let restarts = h.get("RestartCount").and_then(Value::as_u64).unwrap_or(0);
            match status {
                "running" | "restarting" | "created" => true,
                // Docker starts a helper that failed again, a few times.
                "exited" => code != 0 && restarts < 3,
                _ => false,
            }
        }
        Ok(None) => false,
        // No socket here: the helper cannot be seen, wait for the journal.
        Err(_) => true,
    };
    let since = req.handed_over_at.unwrap_or(req.started_at);
    let grace = i64::try_from(opts(state).runner_gone_after.as_millis()).unwrap_or(60_000);
    let gone_long = now_ms() - since > grace;
    if alive || !gone_long {
        // A long silence of a helper that cannot be seen ends too.
        let silent = now_ms() - since > grace.saturating_mul(30);
        if !silent {
            return true;
        }
    }
    give_up(state, req, runner).await;
    false
}

/// The runner is gone without finishing: the version that runs now
/// decides how it ended.
async fn give_up(state: &AppState, req: &Request, runner: Option<RunnerState>) {
    let j = &updates(state).journal;
    let now = now_ms();
    let mut r = runner.unwrap_or_else(|| RunnerState::new(&req.id, now));
    let mine = &state.options().version;
    if compare(mine, &req.to) == std::cmp::Ordering::Equal {
        push_log(
            &mut r.log,
            now,
            &format!(
                "The helper ended before it finished; icloud-vault {} runs, so the upgrade counts as done",
                req.to
            ),
        );
        if let Some(aside) = &r.old_renamed_to {
            push_log(
                &mut r.log,
                now,
                &format!(
                    "The old container is kept as {aside}; remove it once you no longer need it"
                ),
            );
        }
        r.outcome = Outcome::Succeeded;
        r.restarted_at = r.restarted_at.or(Some(now));
    } else {
        push_log(
            &mut r.log,
            now,
            &format!(
                "The helper ended before it finished; icloud-vault {} runs again",
                req.from
            ),
        );
        if let Some(t) = req.target.as_ref() {
            let d = Docker::new(&opts(state).docker_socket);
            if let Ok(list) = d
                .containers_with_label(&format!("{}={}", helper::LABEL_UPGRADE, req.id))
                .await
            {
                for c in list {
                    let id = c.get("Id").and_then(Value::as_str).unwrap_or("");
                    let role = c
                        .pointer("/Labels/icloud-vault.role")
                        .and_then(Value::as_str);
                    let running = c.get("State").and_then(Value::as_str) == Some("running");
                    if role == Some(helper::ROLE_SERVICE) && id != t.id && !running {
                        let _ = d.remove(id).await;
                    }
                }
            }
            // This is the old container, started again by hand: its name
            // and restart policy as they were.
            if let (Some(name), Ok(Some(me))) =
                (r.old_name.clone(), d.inspect_container(&t.id).await)
            {
                let now_name = me
                    .get("Name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim_start_matches('/');
                if now_name != name && d.rename(&t.id, &name).await.is_ok() {
                    push_log(
                        &mut r.log,
                        now,
                        &format!("Gave the container its name {name} back"),
                    );
                    r.old_renamed_to = None;
                }
                if let Some(policy) = r.old_restart_policy.clone() {
                    let _ = d.set_restart_policy(&t.id, &policy).await;
                }
            }
        }
        r.outcome = Outcome::RolledBack;
        r.failure = Some(Failure {
            summary: CodedMessage::new("upgrade.interrupted", m::UPGRADE_INTERRUPTED),
            reason: CodedMessage::new("upgrade.runner_failed", m::UPGRADE_RUNNER_FAILED),
        });
        r.restarted_at = r.restarted_at.or(Some(now));
    }
    r.finished_at = Some(now);
    if let Err(e) = j.save_runner(&r) {
        tracing::warn!(error = %e, "cannot write the upgrade journal");
    }
    settle(state, req, r.outcome).await;
}

/// Relays the package manager's progress into the journal.
async fn watch_manager(state: &AppState, req: &Request, runner: Option<RunnerState>) -> bool {
    let inst = install(state, false).await;
    let Some(m) = inst.manager.as_ref() else {
        give_up(state, req, runner).await;
        return false;
    };
    let now = now_ms();
    let mut r = runner.unwrap_or_else(|| RunnerState::new(&req.id, now));
    match ManagerClient::new(m).job(&req.id).await {
        Ok(job) => {
            r.log = job.log.iter().take(400).cloned().collect();
            if let Some(step) = job.step.as_deref() {
                r.step = match step {
                    "download" | "stop" => Step::Stop,
                    "start" => Step::Start,
                    _ => Step::Verify,
                };
            }
            r.restarted_at = job
                .restarted_at
                .as_deref()
                .and_then(parse_rfc3339)
                .or(r.restarted_at);
            match job.state.as_str() {
                "succeeded" => {
                    r.outcome = Outcome::Succeeded;
                    r.finished_at = Some(now);
                }
                "rolled_back" | "failed" | "cancelled" => {
                    r.outcome = Outcome::RolledBack;
                    r.finished_at = Some(now);
                    r.failure = Some(manager_failure(job.failure.as_ref()));
                }
                _ => {}
            }
            let _ = updates(state).journal.save_runner(&r);
            if r.finished() {
                settle(state, req, r.outcome).await;
                return false;
            }
            true
        }
        Err(e) => {
            let since = req.handed_over_at.unwrap_or(req.started_at);
            let grace = i64::try_from(opts(state).runner_gone_after.as_millis())
                .unwrap_or(60_000)
                .saturating_mul(10);
            if now - since > grace {
                tracing::warn!(error = %e, "the package's manager stopped answering about the upgrade");
                give_up(state, req, Some(r)).await;
                return false;
            }
            true
        }
    }
}

fn manager_failure(f: Option<&qpkg::JobFailure>) -> Failure {
    let reason = f.map(|f| f.reason.as_str()).unwrap_or("unknown");
    let summary = match reason {
        "health_timeout" => CodedMessage::new("upgrade.health_timeout", m::UPGRADE_HEALTH_TIMEOUT)
            .arg("seconds", f.and_then(|f| f.seconds).unwrap_or(0)),
        "download_failed" => CodedMessage::new("upgrade.not_started", m::UPGRADE_NOT_STARTED),
        _ => CodedMessage::new(
            "upgrade.new_version_stopped",
            m::UPGRADE_NEW_VERSION_STOPPED,
        ),
    };
    let reason = match reason {
        "download_failed" => download_failed(),
        "out_of_memory" => CodedMessage::new("upgrade.out_of_memory", m::UPGRADE_OUT_OF_MEMORY)
            .arg("freeBytes", f.and_then(|f| f.free_bytes).unwrap_or(0)),
        "exited" => CodedMessage::new("upgrade.exited", m::UPGRADE_EXITED)
            .arg("exitCode", f.and_then(|f| f.exit_code).unwrap_or(0)),
        _ => CodedMessage::new("upgrade.unknown", m::UPGRADE_UNKNOWN),
    };
    Failure { summary, reason }
}

/// The background work: the slow timer for checks, and watching an
/// upgrade until it is finished.
pub(crate) async fn background_loop(state: AppState) {
    let mut last_timer_check = Instant::now();
    loop {
        let active = watch_once(&state).await;
        if last_timer_check.elapsed() >= opts(&state).background_every {
            last_timer_check = Instant::now();
            check_if_due(&state).await;
        }
        let wait = if active {
            opts(&state).watch_every
        } else {
            Duration::from_secs(30).min(opts(&state).background_every)
        };
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = updates(&state).wake.notified() => {}
            () = state.inner.stop.cancelled() => return,
        }
    }
}

/// The latest upgrade's whole log.
pub(crate) fn latest_log(state: &AppState) -> Option<Vec<String>> {
    let j = &updates(state).journal;
    let id = j.latest()?;
    let req = j.request(&id)?;
    let runner = j.runner(&id);
    Some(record::full_log(
        &req,
        runner.as_ref().filter(|_| req.handed_over_at.is_some()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docker_overrides_are_checked() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| (*v).to_owned())
            }
        };
        assert_eq!(
            docker_overrides(env(&[
                ("ICV_TEST_DOCKER_SOCKET", "/tmp/stand-in/docker.sock"),
                ("ICV_TEST_CONTAINER_ID", "icv-test-svc"),
            ])),
            (
                Some(PathBuf::from("/tmp/stand-in/docker.sock")),
                Some("icv-test-svc".into())
            )
        );
        assert_eq!(
            docker_overrides(env(&[
                ("ICV_TEST_DOCKER_SOCKET", "docker.sock"),
                ("ICV_TEST_CONTAINER_ID", "a b"),
            ])),
            (None, None)
        );
        assert_eq!(docker_overrides(env(&[])), (None, None));
    }

    #[test]
    fn times_from_the_manager() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:01Z"), Some(1000));
        assert_eq!(parse_rfc3339("1970-01-01T08:00:00.5+08:00"), Some(500));
        assert_eq!(
            parse_rfc3339(&rfc3339(1_764_000_123_000)),
            Some(1_764_000_123_000)
        );
        assert_eq!(parse_rfc3339("yesterday"), None);
    }
}
