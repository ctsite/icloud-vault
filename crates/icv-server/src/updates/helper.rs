//! The upgrade helper: `icloud-vault upgrade-helper --upgrade <id>`, run by
//! the service in a short-lived container of the *new* image, with the
//! Docker socket and the data folder mounted. It replaces the service's
//! container the way the QNAP package does (recreate with rollback):
//!
//! 1. stop the old container (it pauses its syncs at a safe point), set its
//!    restart policy to `no` and rename it `<name>-previous`;
//! 2. create the new container under the old name with the same
//!    configuration and the new image, and start it;
//! 3. wait for its health check;
//! 4. success: remove the old container. Failure: remove the new one, put
//!    back the database copy if the new version had changed its structure,
//!    give the old container its name and restart policy back, start it.
//!
//! Every step is written to `runner.json` before and after it is taken. The
//! helper's container restarts on failure; a helper that finds a journal it
//! did not finish puts things back (or, if the new version had already
//! passed its health check, finishes the success).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use super::docker::{Docker, DockerError};
use super::record::{
    CodedMessage, Failure, Journal, Outcome, Request, RunnerState, Step, push_log,
};
use crate::messages as m;
use crate::util::now_ms;

/// The catalog's file name in the data folder.
pub const CATALOG_FILE: &str = "icloud-vault.db";

#[derive(Debug, Clone)]
pub struct HelperOptions {
    pub data_dir: PathBuf,
    pub socket: PathBuf,
    /// How often the new container is looked at.
    pub poll: Duration,
    /// Without a health check, a container counts as up after running this
    /// long.
    pub settle_without_healthcheck: Duration,
    /// Tests: stop (as if killed) right after this step's work.
    pub crash_after: Option<Step>,
}

impl HelperOptions {
    pub fn new(data_dir: impl Into<PathBuf>, socket: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            socket: socket.into(),
            poll: Duration::from_secs(1),
            settle_without_healthcheck: Duration::from_secs(15),
            crash_after: None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum HelperError {
    #[error("no upgrade {0} in the data folder")]
    NoUpgrade(String),
    #[error("upgrade {0} has no container to replace")]
    NoTarget(String),
    #[error("cannot write the journal: {0}")]
    Journal(#[from] std::io::Error),
    #[error(transparent)]
    Docker(#[from] DockerError),
    #[error("stopped on purpose after {0:?} (test)")]
    Crashed(Step),
}

struct Run {
    o: HelperOptions,
    journal: Journal,
    req: Request,
    docker: Docker,
    st: RunnerState,
}

impl Run {
    fn log(&mut self, text: &str) {
        tracing::info!("{text}");
        push_log(&mut self.st.log, now_ms(), text);
    }

    fn save(&self) -> Result<(), HelperError> {
        Ok(self.journal.save_runner(&self.st)?)
    }

    fn step(&mut self, step: Step) -> Result<(), HelperError> {
        self.st.step = step;
        self.st.step_started_at = now_ms();
        self.save()
    }

    fn crash_point(&self, step: Step) -> Result<(), HelperError> {
        if self.o.crash_after == Some(step) {
            return Err(HelperError::Crashed(step));
        }
        Ok(())
    }
}

/// Runs (or, after a crash, finishes) the upgrade `id`.
pub async fn run(o: HelperOptions, id: &str) -> Result<Outcome, HelperError> {
    let journal = Journal::new(&o.data_dir);
    let req = journal
        .request(id)
        .ok_or_else(|| HelperError::NoUpgrade(id.to_owned()))?;
    if req.target.is_none() {
        return Err(HelperError::NoTarget(id.to_owned()));
    }
    let st = journal
        .runner(id)
        .unwrap_or_else(|| RunnerState::new(id, now_ms()));
    let docker = Docker::new(&o.socket);
    let mut run = Run {
        o,
        journal,
        req,
        docker,
        st,
    };
    if run.st.finished() {
        return Ok(run.st.outcome);
    }
    run.st.attempts += 1;
    run.save()?;
    if run.st.attempts > 1 {
        run.log("The helper started again before the upgrade had finished");
        if run.st.verified {
            return finish(&mut run).await;
        }
        let f = Failure {
            summary: CodedMessage::new("upgrade.interrupted", m::UPGRADE_INTERRUPTED),
            reason: CodedMessage::new("upgrade.runner_failed", m::UPGRADE_RUNNER_FAILED),
        };
        return roll_back(&mut run, f).await;
    }
    match replace(&mut run).await {
        Ok(()) => finish(&mut run).await,
        Err(Step2::Failed(f)) => roll_back(&mut run, *f).await,
        Err(Step2::Fatal(e)) => {
            // Docker refused something while the old version was down:
            // put things back as far as possible.
            run.log(&format!("The upgrade cannot go on: {e}"));
            if matches!(e, HelperError::Crashed(_)) {
                return Err(e);
            }
            let f = Failure {
                summary: CodedMessage::new("upgrade.interrupted", m::UPGRADE_INTERRUPTED),
                reason: CodedMessage::new("upgrade.unknown", m::UPGRADE_UNKNOWN),
            };
            roll_back(&mut run, f).await
        }
    }
}

enum Step2 {
    /// The new version did not come up.
    Failed(Box<Failure>),
    /// Something else went wrong.
    Fatal(HelperError),
}

impl From<HelperError> for Step2 {
    fn from(e: HelperError) -> Self {
        Self::Fatal(e)
    }
}

impl From<DockerError> for Step2 {
    fn from(e: DockerError) -> Self {
        Self::Fatal(e.into())
    }
}

impl From<std::io::Error> for Step2 {
    fn from(e: std::io::Error) -> Self {
        Self::Fatal(e.into())
    }
}

/// Steps 1 to 3.
async fn replace(run: &mut Run) -> Result<(), Step2> {
    let target = run
        .req
        .target
        .clone()
        .ok_or(Step2::Fatal(HelperError::NoTarget(run.req.id.clone())))?;
    run.step(Step::Stop)?;
    let old = run
        .docker
        .inspect_container(&target.id)
        .await?
        .ok_or_else(|| {
            Step2::Fatal(HelperError::Docker(DockerError::Protocol(format!(
                "the container {} is gone",
                target.name
            ))))
        })?;
    let name = old
        .get("Name")
        .and_then(Value::as_str)
        .unwrap_or(&target.name)
        .trim_start_matches('/')
        .to_owned();
    run.st.old_name = Some(name.clone());
    run.st.old_restart_policy = old.pointer("/HostConfig/RestartPolicy").cloned();
    run.save()?;
    run.log(&format!(
        "Stopping icloud-vault {} (up to {} seconds)",
        run.req.from, run.req.stop_timeout_secs
    ));
    run.docker
        .stop(&target.id, run.req.stop_timeout_secs)
        .await?;
    run.st.old_stopped = true;
    run.save()?;
    // It must not come back by itself (at boot, say) and fight the new one.
    run.docker
        .set_restart_policy(&target.id, &json!({ "Name": "no" }))
        .await?;
    let aside = free_name(&run.docker, &format!("{name}-previous"), &run.req.id).await?;
    run.docker.rename(&target.id, &aside).await?;
    run.st.old_renamed_to = Some(aside.clone());
    run.save()?;
    run.log(&format!("Kept the old container aside as {aside}"));
    run.crash_point(Step::Stop)?;

    run.step(Step::Start)?;
    let image_id = old.get("Image").and_then(Value::as_str).unwrap_or("");
    let old_image = run.docker.inspect_image(image_id).await.ok().flatten();
    let body = recreate_body(&old, old_image.as_ref(), &run.req.image, &run.req.id);
    run.log(&format!(
        "Starting icloud-vault {} ({})",
        run.req.to, run.req.image
    ));
    let id = run.docker.create_container(&name, &body).await?;
    run.st.new_container = Some(id.clone());
    run.save()?;
    run.docker.start(&id).await?;
    run.crash_point(Step::Start)?;

    run.step(Step::Verify)?;
    let timeout = Duration::from_secs(run.req.health_timeout_secs);
    match wait_healthy(run, &id, timeout).await {
        Ok(()) => {
            run.st.verified = true;
            run.st.restarted_at = Some(now_ms());
            run.save()?;
            run.log(&format!(
                "icloud-vault {} passed the health check",
                run.req.to
            ));
            run.crash_point(Step::Verify)?;
            Ok(())
        }
        Err(f) => Err(Step2::Failed(f)),
    }
}

/// `wanted`, or `wanted-<id>` when another container has that name.
async fn free_name(docker: &Docker, wanted: &str, id: &str) -> Result<String, HelperError> {
    if docker.inspect_container(wanted).await?.is_none() {
        return Ok(wanted.to_owned());
    }
    Ok(format!("{wanted}-{id}"))
}

/// Waits until the container passes its health check. A container that
/// stops, restarts or does not pass in time fails, with the reason.
async fn wait_healthy(run: &mut Run, id: &str, timeout: Duration) -> Result<(), Box<Failure>> {
    let started = Instant::now();
    let mut running_since: Option<Instant> = None;
    // Restarts before this wait (an old container may have some) count not.
    let mut base_restarts: Option<u64> = None;
    loop {
        let inspect = match run.docker.inspect_container(id).await {
            Ok(Some(v)) => v,
            Ok(None) => {
                return Err(Box::new(Failure {
                    summary: CodedMessage::new(
                        "upgrade.new_version_stopped",
                        m::UPGRADE_NEW_VERSION_STOPPED,
                    ),
                    reason: CodedMessage::new("upgrade.unknown", m::UPGRADE_UNKNOWN),
                }));
            }
            Err(e) => {
                run.log(&format!("Cannot look at the new container: {e}"));
                if started.elapsed() > timeout {
                    return Err(Box::new(timed_out(timeout)));
                }
                tokio::time::sleep(run.o.poll).await;
                continue;
            }
        };
        let state = inspect.get("State").cloned().unwrap_or(Value::Null);
        let status = state.get("Status").and_then(Value::as_str).unwrap_or("");
        let restarts = inspect
            .get("RestartCount")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let base = *base_restarts.get_or_insert(restarts);
        if matches!(status, "exited" | "dead") || restarts > base || status == "restarting" {
            let failure = stopped_failure(&state);
            capture_logs(run, id).await;
            return Err(Box::new(failure));
        }
        match state.pointer("/Health/Status").and_then(Value::as_str) {
            Some("healthy") => return Ok(()),
            Some(_) => {}
            None if status == "running" => {
                let since = *running_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= run.o.settle_without_healthcheck {
                    return Ok(());
                }
            }
            None => {}
        }
        if started.elapsed() > timeout {
            run.log(&format!(
                "No answer to the health check within {} seconds",
                timeout.as_secs()
            ));
            capture_logs(run, id).await;
            return Err(Box::new(timed_out(timeout)));
        }
        tokio::time::sleep(run.o.poll).await;
    }
}

fn timed_out(timeout: Duration) -> Failure {
    Failure {
        summary: CodedMessage::new("upgrade.health_timeout", m::UPGRADE_HEALTH_TIMEOUT)
            .arg("seconds", timeout.as_secs()),
        reason: CodedMessage::new("upgrade.unknown", m::UPGRADE_UNKNOWN),
    }
}

/// Why a container that stopped did so.
fn stopped_failure(state: &Value) -> Failure {
    let oom = state.get("OOMKilled").and_then(Value::as_bool) == Some(true);
    let code = state.get("ExitCode").and_then(Value::as_i64).unwrap_or(0);
    let reason = if oom {
        CodedMessage::new("upgrade.out_of_memory", m::UPGRADE_OUT_OF_MEMORY)
            .arg("freeBytes", available_memory().unwrap_or(0))
    } else if code != 0 {
        CodedMessage::new("upgrade.exited", m::UPGRADE_EXITED).arg("exitCode", code)
    } else {
        CodedMessage::new("upgrade.unknown", m::UPGRADE_UNKNOWN)
    };
    Failure {
        summary: CodedMessage::new(
            "upgrade.new_version_stopped",
            m::UPGRADE_NEW_VERSION_STOPPED,
        ),
        reason,
    }
}

/// `MemAvailable` of the host, in bytes.
fn available_memory() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find(|l| l.starts_with("MemAvailable:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

async fn capture_logs(run: &mut Run, id: &str) {
    if let Ok(lines) = run.docker.logs(id, 30).await {
        for l in lines {
            let l: String = l.chars().take(400).collect();
            run.log(&format!("| {l}"));
        }
    }
}

/// Step 4, success: the old container goes.
async fn finish(run: &mut Run) -> Result<Outcome, HelperError> {
    if let Some(aside) = run.st.old_renamed_to.clone() {
        match run.docker.remove(&aside).await {
            Ok(()) => run.log(&format!("Removed the old container {aside}")),
            Err(e) => run.log(&format!("Could not remove the old container {aside}: {e}")),
        }
    }
    run.st.outcome = Outcome::Succeeded;
    run.st.finished_at = Some(now_ms());
    run.log(&format!("Upgrade to {} finished", run.req.to));
    run.save()?;
    Ok(Outcome::Succeeded)
}

/// Step 4, failure: everything back as it was.
async fn roll_back(run: &mut Run, failure: Failure) -> Result<Outcome, HelperError> {
    run.log(&format!("Rolling back to icloud-vault {}", run.req.from));
    let target = run
        .req
        .target
        .clone()
        .ok_or_else(|| HelperError::NoTarget(run.req.id.clone()))?;
    // The new container, also one created before a crash and not recorded.
    let mut new_ones: Vec<String> = run.st.new_container.iter().cloned().collect();
    if let Ok(list) = run
        .docker
        .containers_with_label(&format!("{}={}", LABEL_UPGRADE, run.req.id))
        .await
    {
        for c in list {
            let role = c
                .pointer("/Labels/icloud-vault.role")
                .and_then(Value::as_str);
            if role == Some(ROLE_SERVICE)
                && let Some(id) = c.get("Id").and_then(Value::as_str)
                && !new_ones.iter().any(|x| x == id)
            {
                new_ones.push(id.to_owned());
            }
        }
    }
    for id in &new_ones {
        if id == &target.id {
            continue;
        }
        if let Err(e) = run.docker.stop(id, 10).await
            && e.status() != Some(404)
        {
            run.log(&format!("Could not stop the new container: {e}"));
        }
        match run.docker.remove(id).await {
            Ok(()) => run.log("Removed the new container"),
            Err(e) => run.log(&format!("Could not remove the new container: {e}")),
        }
    }
    restore_database(run);
    let _ = run.save();
    if let Some(name) = run.st.old_name.clone()
        && run.st.old_renamed_to.is_some()
    {
        match run.docker.rename(&target.id, &name).await {
            Ok(()) => {
                run.st.old_renamed_to = None;
                let _ = run.save();
            }
            Err(e) => run.log(&format!(
                "Could not give the old container its name back: {e}"
            )),
        }
    }
    if let Some(policy) = run.st.old_restart_policy.clone()
        && let Err(e) = run.docker.set_restart_policy(&target.id, &policy).await
    {
        run.log(&format!("Could not restore the old restart policy: {e}"));
    }
    match run.docker.start(&target.id).await {
        Ok(()) => {
            let timeout = Duration::from_secs(run.req.health_timeout_secs);
            match wait_healthy(run, &target.id, timeout).await {
                Ok(()) => {
                    run.st.restarted_at = Some(now_ms());
                    run.log(&format!(
                        "icloud-vault {} passed the health check",
                        run.req.from
                    ));
                }
                Err(_) => run.log(&format!(
                    "icloud-vault {} did not pass its health check either",
                    run.req.from
                )),
            }
        }
        Err(e) => run.log(&format!("Could not start the old container: {e}")),
    }
    run.st.outcome = Outcome::RolledBack;
    run.st.failure = Some(failure);
    run.st.finished_at = Some(now_ms());
    run.log("Upgrade rolled back");
    run.save()?;
    Ok(Outcome::RolledBack)
}

/// Puts back the database copy made before the upgrade when the new
/// version changed the database's structure (the old version refuses a
/// newer one). The changed file is kept beside it.
fn restore_database(run: &mut Run) {
    let Some(backup) = run.req.backup.clone() else {
        return;
    };
    if run.st.database_restored {
        return;
    }
    let db = run.o.data_dir.join(CATALOG_FILE);
    let copy = run.o.data_dir.join(&backup.file_name);
    let now = match icv_catalog::schema_version_of(&db) {
        Ok(v) => v,
        Err(e) => {
            run.log(&format!("Cannot read the database's version: {e}"));
            return;
        }
    };
    if now <= backup.schema_version {
        return;
    }
    run.log(&format!(
        "The new version changed the database (structure {} to {now}); putting back {}",
        backup.schema_version, backup.file_name
    ));
    let kept = run
        .o
        .data_dir
        .join(format!("{CATALOG_FILE}.failed-{}", run.req.to));
    let result = (|| -> std::io::Result<()> {
        std::fs::rename(&db, &kept)?;
        for ext in ["-wal", "-shm"] {
            let side = sidecar(&db, ext);
            if side.exists() {
                std::fs::rename(&side, sidecar(&kept, ext))?;
            }
        }
        let tmp = run.o.data_dir.join(format!(".{CATALOG_FILE}.restore"));
        std::fs::copy(&copy, &tmp)?;
        std::fs::rename(&tmp, &db)?;
        Ok(())
    })();
    match result {
        Ok(()) => {
            run.st.database_restored = true;
            run.log(&format!("Put back {}", backup.file_name));
        }
        Err(e) => run.log(&format!("Could not put the database copy back: {e}")),
    }
}

fn sidecar(db: &Path, ext: &str) -> PathBuf {
    let mut s = db.as_os_str().to_owned();
    s.push(ext);
    PathBuf::from(s)
}

/// The label every container an upgrade creates carries (its id).
pub const LABEL_UPGRADE: &str = "icloud-vault.upgrade";
/// What the container is: `service` or `upgrade-helper`.
pub const LABEL_ROLE: &str = "icloud-vault.role";
pub const ROLE_SERVICE: &str = "service";
pub const ROLE_HELPER: &str = "upgrade-helper";

/// The body that creates the new container: the old one's configuration
/// with the new image. Image defaults that the old container merely
/// inherited (environment, command, labels, health check, ...) are left
/// out, so that the new image's own apply; what the user set is kept.
pub fn recreate_body(
    container: &Value,
    old_image: Option<&Value>,
    image: &str,
    upgrade: &str,
) -> Value {
    let empty = Value::Object(Map::new());
    let cfg = container.get("Config").unwrap_or(&empty);
    let img = old_image.and_then(|i| i.get("Config")).unwrap_or(&empty);
    let id = container.get("Id").and_then(Value::as_str).unwrap_or("");
    let mut out = Map::new();
    let same = |key: &str| cfg.get(key) == img.get(key);
    for key in [
        "Domainname",
        "AttachStdin",
        "AttachStdout",
        "AttachStderr",
        "Tty",
        "OpenStdin",
        "StdinOnce",
        "StopTimeout",
        "NetworkDisabled",
    ] {
        if let Some(v) = cfg.get(key).filter(|v| !v.is_null()) {
            out.insert(key.into(), v.clone());
        }
    }
    for key in [
        "User",
        "Cmd",
        "Entrypoint",
        "WorkingDir",
        "Healthcheck",
        "StopSignal",
        "Shell",
        "OnBuild",
    ] {
        if let Some(v) = cfg.get(key).filter(|v| !v.is_null())
            && !same(key)
        {
            out.insert(key.into(), v.clone());
        }
    }
    if let Some(h) = cfg.get("Hostname").and_then(Value::as_str)
        && !h.is_empty()
        && !(id.len() >= 12 && id.starts_with(h))
    {
        out.insert("Hostname".into(), h.into());
    }
    if let Some(env) = cfg.get("Env").and_then(Value::as_array) {
        let base: Vec<&Value> = img
            .get("Env")
            .and_then(Value::as_array)
            .map(|a| a.iter().collect())
            .unwrap_or_default();
        let own: Vec<Value> = env.iter().filter(|e| !base.contains(e)).cloned().collect();
        if !own.is_empty() {
            out.insert("Env".into(), own.into());
        }
    }
    let mut labels = Map::new();
    if let Some(l) = cfg.get("Labels").and_then(Value::as_object) {
        let base = img.get("Labels").and_then(Value::as_object);
        for (k, v) in l {
            if base.and_then(|b| b.get(k)) != Some(v) && k != LABEL_UPGRADE && k != LABEL_ROLE {
                labels.insert(k.clone(), v.clone());
            }
        }
    }
    labels.insert(LABEL_UPGRADE.into(), upgrade.into());
    labels.insert(LABEL_ROLE.into(), ROLE_SERVICE.into());
    out.insert("Labels".into(), labels.into());
    for key in ["ExposedPorts", "Volumes"] {
        if let Some(m) = cfg.get(key).and_then(Value::as_object) {
            let base = img.get(key).and_then(Value::as_object);
            let own: Map<String, Value> = m
                .iter()
                .filter(|(k, _)| base.is_none_or(|b| !b.contains_key(*k)))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            if !own.is_empty() {
                out.insert(key.into(), own.into());
            }
        }
    }
    out.insert("Image".into(), image.into());

    let mut host = container
        .get("HostConfig")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    // Volumes Docker made on its own (the image's VOLUME without a mount)
    // are not in HostConfig: name them, or the new container gets empty ones.
    let mut binds: Vec<Value> = host
        .get("Binds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let covered = |dest: &str, binds: &[Value], host: &Map<String, Value>| {
        binds.iter().filter_map(Value::as_str).any(|b| {
            let mut parts = b.split(':');
            parts.next();
            parts.next() == Some(dest)
        }) || host
            .get("Mounts")
            .and_then(Value::as_array)
            .is_some_and(|ms| {
                ms.iter()
                    .any(|m| m.get("Target").and_then(Value::as_str) == Some(dest))
            })
    };
    if let Some(mounts) = container.get("Mounts").and_then(Value::as_array) {
        for m in mounts {
            if m.get("Type").and_then(Value::as_str) != Some("volume") {
                continue;
            }
            let (Some(name), Some(dest)) = (
                m.get("Name").and_then(Value::as_str),
                m.get("Destination").and_then(Value::as_str),
            ) else {
                continue;
            };
            if !covered(dest, &binds, &host) {
                let ro = m.get("RW").and_then(Value::as_bool) == Some(false);
                binds.push(format!("{name}:{dest}{}", if ro { ":ro" } else { "" }).into());
            }
        }
    }
    if !binds.is_empty() {
        host.insert("Binds".into(), binds.into());
    }
    let mode = host
        .get("NetworkMode")
        .and_then(Value::as_str)
        .unwrap_or("default")
        .to_owned();
    out.insert("HostConfig".into(), host.into());

    let shared = mode == "host" || mode == "none" || mode.starts_with("container:");
    let user_mac = cfg
        .get("MacAddress")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty());
    if !shared
        && let Some(nets) = container
            .pointer("/NetworkSettings/Networks")
            .and_then(Value::as_object)
    {
        let mut endpoints = Map::new();
        for (net, ep) in nets {
            let mut e = Map::new();
            for key in ["IPAMConfig", "Links", "DriverOpts"] {
                if let Some(v) = ep
                    .get(key)
                    .filter(|v| !v.is_null() && v.as_str() != Some(""))
                {
                    e.insert(key.into(), v.clone());
                }
            }
            // Docker gives every endpoint a MAC address; only one the user
            // chose (it shows in the configuration too) is kept, or the
            // assigned one could later clash with another container's.
            if let Some(mac) =
                user_mac.filter(|m| ep.get("MacAddress").and_then(Value::as_str) == Some(*m))
            {
                e.insert("MacAddress".into(), mac.into());
            }
            // Docker adds the container's short id as an alias; the
            // default bridge takes no aliases at all.
            if net != "bridge"
                && let Some(aliases) = ep.get("Aliases").and_then(Value::as_array)
            {
                let keep: Vec<Value> = aliases
                    .iter()
                    .filter(|a| {
                        a.as_str()
                            .is_some_and(|s| !(s.len() >= 12 && id.starts_with(s)))
                    })
                    .cloned()
                    .collect();
                if !keep.is_empty() {
                    e.insert("Aliases".into(), keep.into());
                }
            }
            endpoints.insert(net.clone(), e.into());
        }
        out.insert(
            "NetworkingConfig".into(),
            json!({ "EndpointsConfig": endpoints }),
        );
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_new_container_keeps_what_the_user_set_and_takes_the_new_images_defaults() {
        let id = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
        let container = json!({
            "Id": id,
            "Name": "/icloud-vault",
            "Image": "sha256:old",
            "Config": {
                "Hostname": "abcdef012345",
                "Env": ["PATH=/usr/bin", "ICV_DATA_DIR=/data", "PUID=500", "TZ=Asia/Taipei"],
                "Cmd": ["serve"],
                "Entrypoint": ["/sbin/tini", "--", "/usr/local/bin/docker-entrypoint"],
                "Labels": {"org.opencontainers.image.version": "0.1.0", "com.docker.compose.project": "photos"},
                "ExposedPorts": {"8484/tcp": {}, "8485/tcp": {}},
                "Volumes": {"/data": {}, "/cache": {}},
                "Healthcheck": {"Test": ["CMD", "icloud-vault", "healthcheck"]},
                "User": ""
            },
            "HostConfig": {
                "Binds": ["/share/photos:/photos", "/share/vault:/data"],
                "RestartPolicy": {"Name": "unless-stopped"},
                "NetworkMode": "photos_default",
                "NanoCpus": 2000000000u64,
                "Memory": 4294967296u64
            },
            "Mounts": [
                {"Type": "bind", "Source": "/share/vault", "Destination": "/data", "RW": true},
                {"Type": "volume", "Name": "f00d", "Destination": "/cache", "RW": true}
            ],
            "NetworkSettings": {"Networks": {"photos_default": {
                "Aliases": ["icloud-vault", "abcdef012345"], "IPAMConfig": null, "MacAddress": "02:42:ac:11:00:02"
            }}}
        });
        let image = json!({"Config": {
            "Env": ["PATH=/usr/bin", "ICV_DATA_DIR=/data", "PUID=1000"],
            "Cmd": ["serve"],
            "Entrypoint": ["/sbin/tini", "--", "/usr/local/bin/docker-entrypoint"],
            "Labels": {"org.opencontainers.image.version": "0.1.0"},
            "ExposedPorts": {"8484/tcp": {}, "8485/tcp": {}},
            "Volumes": {"/data": {}, "/cache": {}},
            "Healthcheck": {"Test": ["CMD", "icloud-vault", "healthcheck"]},
            "User": ""
        }});
        let b = recreate_body(
            &container,
            Some(&image),
            "ghcr.io/ctsite/icloud-vault@sha256:new",
            "u1",
        );
        assert_eq!(b["Image"], "ghcr.io/ctsite/icloud-vault@sha256:new");
        assert_eq!(b["Env"], json!(["PUID=500", "TZ=Asia/Taipei"]));
        for gone in [
            "Cmd",
            "Entrypoint",
            "Healthcheck",
            "Hostname",
            "ExposedPorts",
            "Volumes",
            "User",
        ] {
            assert!(b.get(gone).is_none(), "{gone}");
        }
        assert_eq!(
            b["Labels"],
            json!({"com.docker.compose.project": "photos", "icloud-vault.upgrade": "u1", "icloud-vault.role": "service"})
        );
        assert_eq!(
            b["HostConfig"]["Binds"],
            json!(["/share/photos:/photos", "/share/vault:/data", "f00d:/cache"])
        );
        assert_eq!(b["HostConfig"]["RestartPolicy"]["Name"], "unless-stopped");
        assert_eq!(b["HostConfig"]["Memory"], 4294967296u64);
        let ep = &b["NetworkingConfig"]["EndpointsConfig"]["photos_default"];
        assert_eq!(ep["Aliases"], json!(["icloud-vault"]));
        // Assigned by Docker, not chosen: not pinned.
        assert!(ep.get("MacAddress").is_none());
        assert!(ep.get("IPAMConfig").is_none());
        // Chosen by the user: kept.
        let mut chosen = container.clone();
        chosen["Config"]["MacAddress"] = json!("02:42:ac:11:00:02");
        let b = recreate_body(&chosen, Some(&image), "x@sha256:new", "u1");
        assert_eq!(
            b["NetworkingConfig"]["EndpointsConfig"]["photos_default"]["MacAddress"],
            "02:42:ac:11:00:02"
        );
        assert!(b.get("MacAddress").is_none());
    }
}
