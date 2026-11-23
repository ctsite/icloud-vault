//! The upgrade journal: files under `<data>/upgrades/<id>/` that every
//! party of an upgrade can read, and that outlive the restart.
//!
//! * `request.json`, written only by the service that started the upgrade
//!   (until it hands over): who asked, from and to which version, the image,
//!   the download, the database backup, the syncs it paused.
//! * `runner.json`, written only by whoever replaces the container: the
//!   helper container (Docker socket), the service relaying what the QNAP
//!   package reports, or a restarted service that finds the runner gone.
//!   It is also the helper's journal: what it has done so far, so that a
//!   helper started again after a crash can put things back.
//! * `settled.json`, written by the service that finished the record (the
//!   new version, or the old one put back): the audit entry, the
//!   notification and the resumed syncs are done.
//!
//! One writer per file; every write goes through a temporary file and a
//! rename. The files are kept in a folder of their own rather than in the
//! catalog because a rollback may put back the database copy made before
//! the upgrade, which would erase a record kept there. Later versions must
//! keep reading `format` 1.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use super::store::write_atomic;
use crate::messages::{Key, Message};

pub const DIR: &str = "upgrades";
/// Lines kept in a log.
const MAX_LOG: usize = 400;

/// A message with its stable code, as the website shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct CodedMessage {
    pub code: String,
    /// English message key with `{placeholders}`.
    pub message: String,
    #[schema(value_type = Object)]
    pub args: serde_json::Map<String, Value>,
}

impl CodedMessage {
    pub fn new(code: &str, key: Key) -> Self {
        Self {
            code: code.to_owned(),
            message: key.text().to_owned(),
            args: Default::default(),
        }
    }

    pub fn arg(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.args.insert(name.to_owned(), value.into());
        self
    }

    pub fn english(&self) -> String {
        Message {
            message: self.message.clone(),
            args: self.args.clone(),
        }
        .english()
    }
}

/// Who replaces the container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Runner {
    Qpkg,
    DockerSocket,
}

/// The steps the website shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Download,
    Backup,
    Stop,
    Start,
    Verify,
}

/// How an upgrade stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Running,
    Succeeded,
    /// Ended without changing the version: the old one runs again (or
    /// never stopped).
    RolledBack,
}

/// Why an upgrade did not finish.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Failure {
    /// What happened, in one sentence.
    pub summary: CodedMessage,
    /// Why, with the next step.
    pub reason: CodedMessage,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub done_bytes: u64,
    pub total_bytes: u64,
    /// How long it took, once done.
    pub seconds: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    pub file_name: String,
    pub size_bytes: u64,
    /// The catalog's schema version when it was copied.
    pub schema_version: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartedBy {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub avatar_color: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PausedAccount {
    pub id: String,
    pub name: String,
}

/// The container being replaced (Docker socket).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub id: String,
    pub name: String,
    /// The helper container's name.
    pub helper: String,
}

/// `request.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub format: u32,
    pub id: String,
    pub from: String,
    pub to: String,
    pub runner: Runner,
    /// `repository@sha256:...`, from the release's notes.
    pub image: String,
    pub started_at: i64,
    pub started_by: Option<StartedBy>,
    pub target: Option<Target>,
    /// How long the new version may take to pass its health check.
    pub health_timeout_secs: u64,
    /// How long the old version gets to stop.
    pub stop_timeout_secs: u64,
    pub step: Step,
    pub step_started_at: i64,
    pub download: Download,
    pub backup: Option<Backup>,
    pub paused_accounts: Vec<PausedAccount>,
    pub new_features: Vec<String>,
    /// When the runner took over.
    pub handed_over_at: Option<i64>,
    /// Set when the upgrade ended before handing over.
    pub failure: Option<Failure>,
    pub finished_at: Option<i64>,
    pub log: Vec<String>,
}

/// `runner.json`: the runner's progress and journal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunnerState {
    pub format: u32,
    pub id: String,
    pub step: Step,
    pub step_started_at: i64,
    pub outcome: Outcome,
    /// Times the helper started on this upgrade (more than one: it was
    /// started again after a crash).
    pub attempts: u32,
    // The journal (Docker socket).
    /// The old container's name and restart policy before it was touched.
    pub old_name: Option<String>,
    pub old_restart_policy: Option<Value>,
    pub old_stopped: bool,
    /// Its name while it is kept aside.
    pub old_renamed_to: Option<String>,
    pub new_container: Option<String>,
    pub verified: bool,
    pub database_restored: bool,
    /// When the new version (or, after a rollback, the old one) answered.
    pub restarted_at: Option<i64>,
    pub failure: Option<Failure>,
    pub finished_at: Option<i64>,
    pub log: Vec<String>,
}

impl RunnerState {
    pub fn new(id: &str, now: i64) -> Self {
        Self {
            format: 1,
            id: id.to_owned(),
            step: Step::Stop,
            step_started_at: now,
            outcome: Outcome::Running,
            attempts: 0,
            old_name: None,
            old_restart_policy: None,
            old_stopped: false,
            old_renamed_to: None,
            new_container: None,
            verified: false,
            database_restored: false,
            restarted_at: None,
            failure: None,
            finished_at: None,
            log: Vec::new(),
        }
    }

    pub fn finished(&self) -> bool {
        self.outcome != Outcome::Running
    }
}

/// `settled.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settled {
    pub at: i64,
    /// The version that settled it.
    pub by: String,
}

/// One log line: its time and the text.
pub fn log_line(now_ms: i64, text: &str) -> String {
    format!("{} {text}", crate::util::rfc3339(now_ms))
}

pub fn push_log(log: &mut Vec<String>, now_ms: i64, text: &str) {
    log.push(log_line(now_ms, text));
    if log.len() > MAX_LOG {
        let extra = log.len() - MAX_LOG;
        log.drain(..extra);
    }
}

/// The journal of all upgrades in a data folder.
#[derive(Debug, Clone)]
pub struct Journal {
    dir: PathBuf,
}

impl Journal {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            dir: data_dir.join(DIR),
        }
    }

    fn folder(&self, id: &str) -> PathBuf {
        self.dir.join(id)
    }

    /// A new upgrade's id: a time, so that ids sort by age.
    pub fn new_id(now_ms: i64) -> String {
        format!("u{now_ms}")
    }

    fn valid_id(id: &str) -> bool {
        id.len() > 1
            && id.len() < 40
            && id.starts_with('u')
            && id[1..].bytes().all(|b| b.is_ascii_digit())
    }

    /// The newest upgrade's id.
    pub fn latest(&self) -> Option<String> {
        let entries = std::fs::read_dir(&self.dir).ok()?;
        entries
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| Self::valid_id(n))
            .max_by_key(|n| n[1..].parse::<u64>().unwrap_or(0))
    }

    fn read<T: for<'de> Deserialize<'de>>(&self, id: &str, file: &str) -> Option<T> {
        if !Self::valid_id(id) {
            return None;
        }
        let bytes = std::fs::read(self.folder(id).join(file)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    fn write<T: Serialize>(&self, id: &str, file: &str, value: &T) -> std::io::Result<()> {
        if !Self::valid_id(id) {
            return Err(std::io::Error::other("not an upgrade id"));
        }
        let dir = self.folder(id);
        std::fs::create_dir_all(&dir)?;
        let bytes = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
        write_atomic(&dir.join(file), &bytes)
    }

    pub fn request(&self, id: &str) -> Option<Request> {
        self.read(id, "request.json")
    }

    pub fn save_request(&self, r: &Request) -> std::io::Result<()> {
        self.write(&r.id, "request.json", r)
    }

    pub fn runner(&self, id: &str) -> Option<RunnerState> {
        self.read(id, "runner.json")
    }

    pub fn save_runner(&self, r: &RunnerState) -> std::io::Result<()> {
        self.write(&r.id, "runner.json", r)
    }

    pub fn settled(&self, id: &str) -> Option<Settled> {
        self.read(id, "settled.json")
    }

    pub fn save_settled(&self, id: &str, s: &Settled) -> std::io::Result<()> {
        self.write(id, "settled.json", s)
    }
}

/// An upgrade, as the website shows it (`GET /upgrade`).
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeView {
    pub id: String,
    pub from: String,
    pub to: String,
    pub runner: Runner,
    pub state: Outcome,
    /// The current step, or the last one reached.
    pub step: Step,
    pub step_started_at: String,
    pub started_at: String,
    pub started_by: Option<crate::routes::views::UserSummary>,
    pub finished_at: Option<String>,
    pub download: DownloadView,
    pub backup: Option<BackupView>,
    pub paused_accounts: Vec<PausedAccountView>,
    pub restarted_at: Option<String>,
    /// The target release's "Added" notes.
    pub new_features: Vec<String>,
    pub failure: Option<FailureView>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DownloadView {
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub seconds: Option<f64>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BackupView {
    pub file_name: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PausedAccountView {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FailureView {
    pub summary: CodedMessage,
    pub reason: CodedMessage,
    /// The last lines of the log.
    pub log: Vec<String>,
}

/// The whole log of an upgrade: the service's lines, then the runner's.
pub fn full_log(req: &Request, runner: Option<&RunnerState>) -> Vec<String> {
    let mut lines = req.log.clone();
    if let Some(r) = runner {
        lines.extend(r.log.iter().cloned());
    }
    lines
}

impl UpgradeView {
    pub fn of(req: &Request, runner: Option<&RunnerState>) -> Self {
        use crate::util::{rfc3339, rfc3339_opt};
        let r = runner.filter(|_| req.handed_over_at.is_some());
        let (state, step, step_started_at, failure, finished_at, restarted_at) =
            match (r, &req.failure) {
                (_, Some(f)) => (
                    Outcome::RolledBack,
                    req.step,
                    req.step_started_at,
                    Some(f.clone()),
                    req.finished_at,
                    None,
                ),
                (Some(r), None) => (
                    r.outcome,
                    r.step,
                    r.step_started_at,
                    r.failure.clone(),
                    r.finished_at,
                    r.restarted_at,
                ),
                (None, None) => (
                    Outcome::Running,
                    req.step,
                    req.step_started_at,
                    None,
                    None,
                    None,
                ),
            };
        let log = full_log(req, r);
        Self {
            id: req.id.clone(),
            from: req.from.clone(),
            to: req.to.clone(),
            runner: req.runner,
            state,
            step,
            step_started_at: rfc3339(step_started_at),
            started_at: rfc3339(req.started_at),
            started_by: req
                .started_by
                .as_ref()
                .map(|s| crate::routes::views::UserSummary {
                    id: s.id.clone(),
                    username: s.username.clone(),
                    display_name: s.display_name.clone(),
                    avatar_color: s.avatar_color,
                }),
            finished_at: rfc3339_opt(finished_at),
            download: DownloadView {
                done_bytes: req.download.done_bytes,
                total_bytes: req.download.total_bytes,
                seconds: req.download.seconds,
            },
            backup: req.backup.as_ref().map(|b| BackupView {
                file_name: b.file_name.clone(),
                size_bytes: b.size_bytes,
            }),
            paused_accounts: req
                .paused_accounts
                .iter()
                .map(|a| PausedAccountView {
                    id: a.id.clone(),
                    name: a.name.clone(),
                })
                .collect(),
            restarted_at: rfc3339_opt(restarted_at),
            new_features: req.new_features.clone(),
            failure: failure.map(|f| FailureView {
                summary: f.summary,
                reason: f.reason,
                log: log.iter().rev().take(8).rev().cloned().collect(),
            }),
        }
    }
}
