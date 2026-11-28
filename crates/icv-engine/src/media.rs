//! Media work after files land: metadata from the files themselves, and
//! the derivatives the website shows.
//!
//! Planning ([`Engine::plan_media`]) looks at each item whose files changed
//! and asks `icv_media::policy::plan` what to use for each purpose: one of
//! Apple's renditions or a file browsers show as it is (recorded at once as
//! a derivative pointing to that file), or something to make here, which
//! becomes a job in the catalog's queue. The original's metadata is read
//! by a job too (pure Rust, so it works without the media tools).
//!
//! A purpose whose best choice is a file still to be downloaded (Apple's
//! thumbnail of a sync under way, say) waits for it: nothing is made here
//! that the file would replace, and the item shows what there is
//! meanwhile. The file's landing makes the item due again, and so does a
//! file that stops coming (it failed for good, or is no longer wanted).
//!
//! A sync plans the items whose files landed as it goes
//! ([`Engine::plan_media_beside_sync`]), and the rest at its end. Planning
//! an account holds its planning lock, which the sync also takes to move
//! files (media jobs name their input by its path).
//!
//! The queue ([`Engine::run_media_jobs`]) runs with bounded concurrency on
//! the blocking pool. A job that needs a missing tool fails at once with a
//! message saying which ("missing tool: ..."), and such jobs are queued
//! again when the engine starts with the tools present.

use std::path::{Path, PathBuf};

use icv_catalog::{
    AccountId, AssetId, DerivativeInput, DerivativeSource, DerivativeState, Destination, Exif,
    FileId, FileKind, FileState, MediaFlags, MediaInputs, MediaKind, NewJob, Purpose, RetryPolicy,
};
use icv_media::policy::{
    self, AssetKind, AssetResources, Choice, Operation, PolicyOptions, Rendition, Resource,
};
use icv_media::{CacheLayout, FileType, JobOutput, MediaJob, MediaProcessor, WebVideoAction};
use serde::{Deserialize, Serialize};

use crate::Engine;
use crate::error::{EngineError, Result};
use crate::fsx;
use crate::progress::{Cancel, EngineEvent};

/// The kinds of media jobs.
pub const JOB_KINDS: &[&str] = &[
    "media.metadata",
    "media.still",
    "media.poster",
    "media.video_thumb",
    "media.web_video",
];

/// Errors of jobs that wait for a tool start with this.
const MISSING_TOOL: &str = "missing tool: ";

/// What the media step did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MediaReport {
    pub assets_planned: u64,
    pub apple_derivatives: u64,
    pub jobs_queued: u64,
    pub jobs_done: u64,
    pub jobs_failed: u64,
    pub jobs_waiting_for_tools: u64,
    pub metadata_read: u64,
}

/// A job's payload: the media job and what to record its result against.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Payload {
    job: MediaJob,
    /// The input file.
    file: FileId,
    /// `None` for metadata.
    purpose: Option<Purpose>,
}

fn rendition_of(kind: FileKind) -> Option<Rendition> {
    Some(match kind {
        FileKind::Original => Rendition::Original,
        FileKind::OriginalAlt => Rendition::OriginalAlt,
        FileKind::LiveVideo => Rendition::LiveVideo,
        FileKind::Full => Rendition::Full,
        FileKind::Large => Rendition::Large,
        FileKind::Medium => Rendition::Medium,
        FileKind::Thumb => Rendition::Thumb,
        FileKind::VideoFull => Rendition::VideoFull,
        FileKind::VideoMedium => Rendition::VideoMedium,
        FileKind::VideoSmall => Rendition::VideoSmall,
        FileKind::LiveVideoEdited => Rendition::LiveVideoEdited,
        FileKind::Sidecar => return None,
    })
}

fn purpose_of(p: policy::Purpose) -> Purpose {
    match p {
        policy::Purpose::Thumb => Purpose::Thumb,
        policy::Purpose::Preview => Purpose::Preview,
        policy::Purpose::Video => Purpose::Video,
        policy::Purpose::Poster => Purpose::Poster,
    }
}

fn written(state: FileState) -> bool {
    matches!(state, FileState::Downloaded | FileState::Verified)
}

/// Wanted and not downloaded yet (a sync brings it).
fn coming(state: FileState) -> bool {
    matches!(state, FileState::Pending | FileState::Downloading)
}

/// Which files the policy may use.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    /// What can be used or made now: the written files.
    Now,
    /// The same, as if the tools were all here: what should be made.
    Ideal,
    /// What is best once the files still coming are here.
    Expected,
    /// The written files as they are, nothing made: what stands in.
    AsIs,
}

/// The policy's view of an item.
fn resources(inputs: &MediaInputs, processor: &MediaProcessor, using: Use) -> AssetResources {
    let caps = processor.capabilities();
    let kind = match (
        inputs.media_kind,
        inputs.flags.contains(MediaFlags::LIVE_PHOTO),
    ) {
        (MediaKind::Video, _) => AssetKind::Video,
        (_, true) => AssetKind::LivePhoto,
        _ => AssetKind::Photo,
    };
    let resources = inputs
        .files
        .iter()
        .filter_map(|f| {
            let rendition = rendition_of(f.kind)?;
            let file_type = f.uti.as_deref().and_then(FileType::from_uti);
            let decodable = match file_type {
                _ if using == Use::AsIs => false,
                Some(_) if matches!(using, Use::Ideal | Use::Expected) => true,
                Some(t) if t.is_video() => caps.ffmpeg.is_some(),
                Some(t) => caps.require_still(t).is_ok(),
                None => false,
            };
            let dim = |v: Option<i64>| v.and_then(|x| u32::try_from(x).ok());
            Some(Resource {
                kind: rendition,
                owner: if f.on_asset {
                    policy::Owner::Asset
                } else {
                    policy::Owner::Master
                },
                available: written(f.state) || (using == Use::Expected && coming(f.state)),
                file_type,
                width: dim(f.width),
                height: dim(f.height),
                size_bytes: f.size.and_then(|s| u64::try_from(s).ok()),
                decodable,
                video: None,
            })
        })
        .collect();
    AssetResources {
        kind,
        edited: inputs.edited,
        resources,
    }
}

/// Which assets a planning looks at.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Due {
    /// Every asset whose media work is due.
    All,
    /// Only those with a file written (beside a sync).
    WithFiles,
}

/// What to record or queue for an item, by purpose, and the purposes
/// Apple's renditions now serve for good (a derivative made here earlier,
/// which would win, goes).
///
/// What should be made is decided as if the tools were all here (such jobs
/// wait for a missing tool, while the item shows what there is). A purpose
/// whose choice changes with the files still to be downloaded waits for
/// them: what there is stands in, nothing is made yet.
fn choose(
    inputs: &MediaInputs,
    processor: &MediaProcessor,
    opts: &PolicyOptions,
) -> (Vec<(policy::Purpose, Choice)>, Vec<Purpose>) {
    let now_plan = policy::plan(&resources(inputs, processor, Use::Now), opts);
    let ideal = policy::plan(&resources(inputs, processor, Use::Ideal), opts);
    let expected = policy::plan(&resources(inputs, processor, Use::Expected), opts);
    let as_is = policy::plan(&resources(inputs, processor, Use::AsIs), opts);
    let mut entries: Vec<(policy::Purpose, Choice)> = Vec::new();
    let mut settled: Vec<Purpose> = Vec::new();
    for (p, choice) in ideal.entries {
        // The two differ only by the files still coming.
        if expected.get(p).is_some_and(|c| *c != choice) {
            let stand_in = [now_plan.get(p), as_is.get(p)]
                .into_iter()
                .flatten()
                .find(|c| matches!(c, Choice::Apple { .. } | Choice::Direct { .. }));
            if let Some(c) = stand_in {
                entries.push((p, c.clone()));
            }
            continue;
        }
        let current = now_plan.get(p).cloned();
        if matches!(choice, Choice::Generate { .. })
            && let Some(c @ (Choice::Apple { .. } | Choice::Direct { .. })) = current
        {
            entries.push((p, c));
        }
        if let Choice::Apple { rendition } | Choice::Direct { rendition } = &choice
            && file_of(inputs, *rendition).is_some()
        {
            settled.push(purpose_of(p));
        }
        entries.push((p, choice));
    }
    (entries, settled)
}

/// The written file of a rendition (the asset's own first).
fn file_of(inputs: &MediaInputs, r: Rendition) -> Option<&icv_catalog::MediaFile> {
    let mut found = inputs
        .files
        .iter()
        .filter(|f| rendition_of(f.kind) == Some(r) && written(f.state) && f.local_path.is_some());
    let first = found.next()?;
    Some(
        std::iter::once(first)
            .chain(found)
            .find(|f| f.on_asset)
            .unwrap_or(first),
    )
}

impl Engine {
    fn file_path(&self, backup_dir: &Path, f: &icv_catalog::MediaFile) -> Option<PathBuf> {
        let root = match f.destination {
            Destination::Backup => backup_dir.to_path_buf(),
            Destination::Cache => self.inner.config.cache_dir.clone(),
        };
        fsx::check_no_links(&root, f.local_path.as_deref()?).ok()
    }

    /// Plans the media work of an account's items whose files changed.
    pub async fn plan_media(&self, account: AccountId) -> Result<MediaReport> {
        self.plan_media_of(account, Due::All, None).await
    }

    /// Plans the media work of the account's items whose files landed,
    /// beside the account's sync, until `stop` is set.
    pub(crate) async fn plan_media_beside_sync(
        &self,
        account: AccountId,
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<MediaReport> {
        self.plan_media_of(account, Due::WithFiles, Some(stop))
            .await
    }

    async fn plan_media_of(
        &self,
        account: AccountId,
        due: Due,
        stop: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<MediaReport> {
        let mut report = MediaReport::default();
        let Some(processor) = self.inner.media.clone() else {
            return Ok(report);
        };
        let inner = &self.inner;
        if let Some(msg) = crate::hooks::failure(
            &inner.config.hooks,
            crate::hooks::HookPoint::PlanningMedia {
                account: account.get(),
            },
        ) {
            return Err(EngineError::Task(msg));
        }
        let lock = self.planning_lock(account);
        let acct = inner
            .db(move |c| c.reader()?.account(account))
            .await?
            .ok_or_else(|| EngineError::Invalid("no such account".into()))?;
        let backup = PathBuf::from(&acct.backup_dir);
        let opts = PolicyOptions {
            browser: processor.config().browser,
            ..PolicyOptions::default()
        };
        let stopped = || stop.is_some_and(|s| s.load(std::sync::atomic::Ordering::SeqCst));
        let mut after = None;
        let result = loop {
            if stopped() {
                break Ok(());
            }
            let ids = match inner
                .db(move |c| match due {
                    Due::All => c.writer()?.assets_due_for_media(account, after, 200),
                    Due::WithFiles => c
                        .writer()?
                        .assets_with_files_due_for_media(account, after, 200),
                })
                .await
            {
                Ok(ids) => ids,
                Err(e) => break Err(e),
            };
            let Some(last) = ids.last().copied() else {
                break Ok(());
            };
            after = Some(last);
            // Held a batch at a time, so that a sync waiting to move files
            // waits for one batch, not for a whole library.
            let planning = lock.lock().await;
            let before = report.clone();
            let mut outcome = None;
            for asset in ids {
                if stopped() {
                    outcome = Some(Ok(()));
                    break;
                }
                if let Err(e) = self
                    .plan_asset(account, asset, &processor, &opts, &backup, &mut report)
                    .await
                {
                    outcome = Some(Err(e));
                    break;
                }
            }
            drop(planning);
            // Told a batch at a time: a library planned for the first time
            // fills in as it goes.
            self.tell_planned(account, &before, &report);
            if let Some(o) = outcome {
                break o;
            }
        };
        result.map(|()| report)
    }

    fn tell_planned(&self, account: AccountId, before: &MediaReport, after: &MediaReport) {
        let derivatives = after.apple_derivatives - before.apple_derivatives;
        let jobs_queued = after.jobs_queued - before.jobs_queued;
        if derivatives + jobs_queued > 0 {
            self.emit(EngineEvent::MediaPlanned {
                account,
                derivatives,
                jobs_queued,
            });
        }
    }

    /// Plans one item's media work.
    async fn plan_asset(
        &self,
        account: AccountId,
        asset: AssetId,
        processor: &MediaProcessor,
        opts: &PolicyOptions,
        backup: &Path,
        report: &mut MediaReport,
    ) -> Result<()> {
        let inner = &self.inner;
        let layout = CacheLayout::new(&inner.config.cache_dir);
        let Some(inputs) = inner.db(move |c| c.writer()?.media_inputs(asset)).await? else {
            return Ok(());
        };
        let out_dir = layout.asset_dir(account.get(), asset.get());
        let (entries, settled) = choose(&inputs, processor, opts);
        for purpose in settled {
            let old = inner
                .db(move |c| {
                    c.writer()?
                        .remove_derivative(asset, purpose, DerivativeSource::Local)
                })
                .await?;
            if let Some(p) = old.and_then(|o| layout.resolve(&o)) {
                let _ = fsx::remove_if_exists(&p);
            }
        }
        for (p, choice) in entries {
            let purpose = purpose_of(p);
            match choice {
                Choice::Apple { rendition } | Choice::Direct { rendition } => {
                    if let Some(f) = file_of(&inputs, rendition) {
                        let file = f.file;
                        let (w, h, size) = (f.width, f.height, f.size);
                        inner
                            .db(move |c| {
                                c.writer()?.put_derivative(
                                    asset,
                                    &DerivativeInput {
                                        purpose,
                                        source: DerivativeSource::Apple,
                                        file: Some(file),
                                        path: None,
                                        format: None,
                                        width: w,
                                        height: h,
                                        size,
                                        content_hash: None,
                                        state: DerivativeState::Ready,
                                        error: None,
                                    },
                                    icv_catalog::time::now_ms(),
                                )
                            })
                            .await?;
                        report.apple_derivatives += 1;
                    }
                }
                Choice::Generate { from, op } => {
                    let Some(f) = file_of(&inputs, from) else {
                        continue;
                    };
                    let Some(input) = self.file_path(backup, f) else {
                        continue;
                    };
                    let job = match op {
                        Operation::Still => MediaJob::Still {
                            input,
                            output_dir: out_dir.clone(),
                            purpose: p,
                            name_hint: inputs.filename.clone(),
                        },
                        Operation::VideoThumb => MediaJob::VideoThumb {
                            input,
                            output_dir: out_dir.clone(),
                        },
                        Operation::Poster => MediaJob::Poster {
                            input,
                            output_dir: out_dir.clone(),
                        },
                        Operation::WebVideo | Operation::Remux | Operation::Transcode => {
                            MediaJob::WebVideo {
                                input,
                                output_dir: out_dir.clone(),
                                action: match op {
                                    Operation::Remux => Some(WebVideoAction::Remux),
                                    Operation::Transcode => Some(WebVideoAction::Transcode),
                                    _ => None,
                                },
                            }
                        }
                    };
                    if self
                        .enqueue(account, asset, f.file, Some(purpose), job, 10)
                        .await?
                    {
                        report.jobs_queued += 1;
                    }
                }
                Choice::Unavailable { .. } => {}
            }
        }
        // The original's own metadata.
        if !inputs.has_exif
            && let Some(f) = file_of(&inputs, Rendition::Original)
            && let Some(input) = self.file_path(backup, f)
        {
            let job = MediaJob::Metadata {
                input,
                name_hint: inputs.filename.clone(),
            };
            if self.enqueue(account, asset, f.file, None, job, 5).await? {
                report.jobs_queued += 1;
            }
        }
        // Marked only if its files are still as they were read: what a
        // sync wrote meanwhile is planned again.
        let now = icv_catalog::time::now_ms();
        let read = inputs.files;
        inner
            .db(move |c| c.writer()?.mark_media_planned_as_read(asset, &read, now))
            .await?;
        report.assets_planned += 1;
        Ok(())
    }

    async fn enqueue(
        &self,
        account: AccountId,
        asset: AssetId,
        file: FileId,
        purpose: Option<Purpose>,
        job: MediaJob,
        priority: i64,
    ) -> Result<bool> {
        let kind = job.kind();
        let key = format!(
            "media:{}:{}",
            asset.get(),
            purpose.map_or("metadata", Purpose::as_str)
        );
        let payload = serde_json::to_value(Payload { job, file, purpose })
            .map_err(|e| EngineError::Invalid(e.to_string()))?;
        let now = icv_catalog::time::now_ms();
        let id = self
            .inner
            .db(move |c| {
                c.writer()?.enqueue_job(
                    &NewJob {
                        kind,
                        account: Some(account),
                        asset: Some(asset),
                        payload,
                        priority,
                        run_after: now,
                        max_attempts: 4,
                        dedupe_key: Some(&key),
                    },
                    now,
                )
            })
            .await?;
        Ok(id.is_some())
    }

    /// Runs queued media jobs until none is due (at most `max`, all when
    /// `None`), `media_concurrency` at a time.
    pub async fn run_media_jobs(&self, max: Option<usize>, cancel: Cancel) -> Result<MediaReport> {
        let mut report = MediaReport::default();
        let Some(processor) = self.inner.media.clone() else {
            return Ok(report);
        };
        let workers = self.inner.config.media_concurrency.max(1);
        let mut set = tokio::task::JoinSet::new();
        let mut started = 0usize;
        let mut exhausted = false;
        loop {
            while !exhausted && set.len() < workers && max.is_none_or(|m| started < m) {
                if cancel.is_cancelled() {
                    exhausted = true;
                    break;
                }
                let now = icv_catalog::time::now_ms();
                let lease = lease_ms(&self.inner.config);
                let job = self
                    .inner
                    .db(move |c| c.writer()?.claim_job(JOB_KINDS, lease, now))
                    .await?;
                let Some(job) = job else {
                    exhausted = true;
                    break;
                };
                started += 1;
                let me = self.clone();
                let p = processor.clone();
                set.spawn(async move { me.run_job(p, job).await });
            }
            match set.join_next().await {
                None => break,
                Some(r) => match r? {
                    Ok(JobResult::Done { metadata }) => {
                        report.jobs_done += 1;
                        if metadata {
                            report.metadata_read += 1;
                        }
                    }
                    Ok(JobResult::Failed) => report.jobs_failed += 1,
                    Ok(JobResult::NeedsTool) => report.jobs_waiting_for_tools += 1,
                    Err(e) => return Err(e),
                },
            }
            if max.is_some_and(|m| started >= m) && set.is_empty() {
                break;
            }
        }
        Ok(report)
    }

    async fn run_job(
        &self,
        processor: std::sync::Arc<MediaProcessor>,
        job: icv_catalog::Job,
    ) -> Result<JobResult> {
        let inner = &self.inner;
        let id = job.id;
        let kind = job.kind.clone();
        let payload: Payload = match serde_json::from_value(job.payload.clone()) {
            Ok(p) => p,
            Err(e) => {
                let msg = format!("unreadable job: {e}");
                let now = icv_catalog::time::now_ms();
                inner
                    .db(move |c| {
                        c.writer()?
                            .fail_job(id, &msg, false, &RetryPolicy::default(), now)
                    })
                    .await?;
                return Ok(JobResult::Failed);
            }
        };
        let Some(asset) = job.asset else {
            return Ok(JobResult::Failed);
        };
        let media_job = payload.job.clone();
        // While the job runs, its lease is renewed with its progress, so a
        // long one (a video on a slow NAS) is not taken for abandoned.
        let progress = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(f64::NAN.to_bits()));
        let heartbeat = {
            let inner = inner.clone();
            let progress = progress.clone();
            let lease = lease_ms(&inner.config);
            let every =
                std::time::Duration::from_millis(u64::try_from(lease / 4).unwrap_or(1).max(1));
            let task = tokio::spawn(async move {
                loop {
                    tokio::time::sleep(every).await;
                    let p = f64::from_bits(progress.load(std::sync::atomic::Ordering::Relaxed));
                    let p = (!p.is_nan()).then_some(p);
                    let now = icv_catalog::time::now_ms();
                    let r = inner
                        .db(move |c| c.writer()?.heartbeat_job(id, p, now + lease, now))
                        .await;
                    if let Err(e) = r {
                        tracing::warn!(job = id.get(), error = %e, "cannot renew a media job's lease");
                    }
                }
            });
            AbortOnDrop(task)
        };
        crate::hooks::reach(
            &inner.config.hooks,
            crate::hooks::HookPoint::MediaJobStarted { job: id.get() },
        )
        .await;
        let p2 = progress.clone();
        let output = tokio::task::spawn_blocking(move || {
            processor.run(&media_job, &mut |x| {
                p2.store(
                    x.clamp(0.0, 1.0).to_bits(),
                    std::sync::atomic::Ordering::Relaxed,
                );
            })
        })
        .await;
        drop(heartbeat);
        let output = output?;
        let now = icv_catalog::time::now_ms();
        let result = match output {
            Ok(JobOutput::Metadata(m)) => {
                let exif = Exif {
                    file: Some(payload.file),
                    camera_make: m.camera_make.clone(),
                    camera_model: m.camera_model.clone(),
                    lens: m.lens.clone(),
                    focal_length: m.focal_length,
                    focal_length_35mm: m.focal_length_35mm,
                    f_number: m.f_number,
                    exposure_time: m.exposure_time,
                    iso: m.iso,
                    taken_at: m.taken_at,
                    tz_offset: m.tz_offset,
                    latitude: m.latitude,
                    longitude: m.longitude,
                    altitude: m.altitude,
                    width: m.width,
                    height: m.height,
                    duration_ms: m.duration_ms,
                    video_codec: m.video_codec.clone(),
                    frame_rate: m.frame_rate,
                    extra: m.extra_json(),
                };
                inner
                    .db(move |c| {
                        c.writer()?.put_exif(asset, &exif, now)?;
                        c.writer()?.complete_job(id, now)
                    })
                    .await?;
                JobResult::Done { metadata: true }
            }
            Ok(JobOutput::Derivative(d)) => {
                let purpose = payload.purpose.unwrap_or(Purpose::Thumb);
                let layout = CacheLayout::new(&inner.config.cache_dir);
                let rel = layout
                    .relative(&d.path)
                    .ok_or_else(|| EngineError::Invalid("a derivative outside the cache".into()))?;
                let old = inner
                    .db(move |c| {
                        c.writer()?
                            .derivative_path(asset, purpose, DerivativeSource::Local)
                    })
                    .await?;
                let (rel2, format, hash) = (rel.clone(), d.format.clone(), d.content_hash.clone());
                let (w, h, size) = (
                    i64::from(d.width),
                    i64::from(d.height),
                    i64::try_from(d.size).ok(),
                );
                inner
                    .db(move |c| {
                        c.writer()?.put_derivative(
                            asset,
                            &DerivativeInput {
                                purpose,
                                source: DerivativeSource::Local,
                                file: None,
                                path: Some(&rel2),
                                format: Some(&format),
                                width: Some(w),
                                height: Some(h),
                                size,
                                content_hash: Some(&hash),
                                state: DerivativeState::Ready,
                                error: None,
                            },
                            now,
                        )?;
                        c.writer()?.complete_job(id, now)
                    })
                    .await?;
                if let Some(old) = old
                    && old != rel
                    && let Some(p) = layout.resolve(&old)
                {
                    let _ = fsx::remove_if_exists(&p);
                }
                JobResult::Done { metadata: false }
            }
            Ok(JobOutput::UseSource) => {
                let purpose = payload.purpose.unwrap_or(Purpose::Video);
                let file = payload.file;
                inner
                    .db(move |c| {
                        c.writer()?.put_derivative(
                            asset,
                            &DerivativeInput {
                                purpose,
                                source: DerivativeSource::Apple,
                                file: Some(file),
                                path: None,
                                format: None,
                                width: None,
                                height: None,
                                size: None,
                                content_hash: None,
                                state: DerivativeState::Ready,
                                error: None,
                            },
                            now,
                        )?;
                        c.writer()?.complete_job(id, now)
                    })
                    .await?;
                JobResult::Done { metadata: false }
            }
            Err(e) => {
                let missing = matches!(e, icv_media::Error::Unsupported { .. })
                    || matches!(&e, icv_media::Error::Spawn { source, .. }
                        if source.kind() == std::io::ErrorKind::NotFound);
                let retryable = e.is_retryable();
                let msg = if missing {
                    format!("{MISSING_TOOL}{e}")
                } else {
                    e.to_string()
                };
                tracing::warn!(job = id.get(), kind = %kind, error = %msg, "media job failed");
                let retry = RetryPolicy {
                    max_attempts: 4,
                    base_delay_ms: 60_000,
                    max_delay_ms: 3_600_000,
                };
                inner
                    .db(move |c| {
                        c.writer()?
                            .fail_job(id, &msg, retryable && !missing, &retry, now)
                    })
                    .await?;
                if missing {
                    JobResult::NeedsTool
                } else {
                    JobResult::Failed
                }
            }
        };
        self.emit(EngineEvent::MediaJobDone {
            account: job.account,
            kind,
            ok: matches!(result, JobResult::Done { .. }),
        });
        Ok(result)
    }
}

enum JobResult {
    Done { metadata: bool },
    Failed,
    NeedsTool,
}

/// Queues again the jobs that failed for a missing tool, when the tools
/// they need are now present.
pub(crate) async fn requeue_for_tools(engine: &Engine) -> Result<usize> {
    let Some(p) = &engine.inner.media else {
        return Ok(0);
    };
    let caps = p.capabilities();
    let mut kinds: Vec<&'static str> = Vec::new();
    if caps.vips.is_some() {
        kinds.push("media.still");
    }
    if caps.ffmpeg.is_some() {
        kinds.extend(["media.poster", "media.video_thumb", "media.web_video"]);
    }
    if caps.ffprobe.is_some() {
        kinds.push("media.metadata");
    }
    if kinds.is_empty() {
        return Ok(0);
    }
    let now = icv_catalog::time::now_ms();
    engine
        .inner
        .db(move |c| {
            c.writer()?
                .requeue_failed_jobs(&kinds, Some(MISSING_TOOL), now)
        })
        .await
}

fn lease_ms(config: &crate::config::EngineConfig) -> i64 {
    i64::try_from(config.media_lease.as_millis())
        .unwrap_or(600_000)
        .max(1)
}

/// Stops a background task when the work it accompanies ends, also when
/// that work is dropped half-way.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
mod tests {
    use icv_catalog::{Area, MediaFile};
    use icv_media::{Capabilities, MediaConfig, ToolPaths};

    use super::*;

    fn without_tools() -> MediaProcessor {
        let none = ToolPaths {
            vips: "/nonexistent/vips".into(),
            ffmpeg: "/nonexistent/ffmpeg".into(),
            ffprobe: "/nonexistent/ffprobe".into(),
            nice: None,
        };
        let config = MediaConfig {
            tools: none.clone(),
            ..MediaConfig::default()
        };
        MediaProcessor::new(config, Capabilities::detect(&none))
    }

    fn file(
        id: i64,
        kind: FileKind,
        on_asset: bool,
        uti: &str,
        size: (i64, i64),
        state: FileState,
    ) -> MediaFile {
        let destination = if kind == FileKind::Original || (kind == FileKind::Full && on_asset) {
            Destination::Backup
        } else {
            Destination::Cache
        };
        MediaFile {
            file: FileId::new(id),
            kind,
            on_asset,
            destination,
            uti: Some(uti.into()),
            width: Some(size.0),
            height: Some(size.1),
            size: Some(100_000),
            state,
            local_path: written(state).then(|| format!("f{id}")),
        }
    }

    fn photo(edited: bool, files: Vec<MediaFile>) -> MediaInputs {
        MediaInputs {
            asset: AssetId::new(1),
            account: AccountId::new(1),
            media_kind: MediaKind::Photo,
            flags: MediaFlags::empty(),
            edited,
            filename: Some("IMG_0001.HEIC".into()),
            area: Area::Library,
            has_exif: false,
            files,
        }
    }

    fn made_here(entries: &[(policy::Purpose, Choice)]) -> Vec<policy::Purpose> {
        entries
            .iter()
            .filter(|(_, c)| matches!(c, Choice::Generate { .. }))
            .map(|(p, _)| *p)
            .collect()
    }

    const HEIC: &str = "public.heic";
    const JPEG: &str = "public.jpeg";
    const DONE: FileState = FileState::Verified;
    const COMING: FileState = FileState::Pending;

    #[test]
    fn apples_thumbnail_still_to_come_is_waited_for() {
        let inputs = photo(
            false,
            vec![
                file(1, FileKind::Original, false, HEIC, (4032, 3024), DONE),
                file(2, FileKind::Thumb, false, JPEG, (480, 360), COMING),
                file(3, FileKind::Medium, false, JPEG, (2048, 1536), DONE),
            ],
        );
        let (entries, settled) = choose(&inputs, &without_tools(), &PolicyOptions::default());
        assert!(made_here(&entries).is_empty(), "{entries:?}");
        // Apple's medium still stands in for the thumbnail meanwhile.
        assert!(entries.contains(&(
            policy::Purpose::Thumb,
            Choice::Apple {
                rendition: Rendition::Medium
            }
        )));
        assert_eq!(settled, [Purpose::Preview]);
    }

    #[test]
    fn an_edits_own_renditions_still_to_come_are_waited_for() {
        // The master's renditions are there but show the photo unedited;
        // the asset's own (the edit) are still to come.
        let inputs = photo(
            true,
            vec![
                file(1, FileKind::Original, false, HEIC, (4032, 3024), DONE),
                file(2, FileKind::Thumb, false, JPEG, (480, 360), DONE),
                file(3, FileKind::Medium, false, JPEG, (2048, 1536), DONE),
                file(4, FileKind::Full, true, JPEG, (4032, 3024), COMING),
                file(5, FileKind::Thumb, true, JPEG, (480, 360), COMING),
                file(6, FileKind::Medium, true, JPEG, (2048, 1536), COMING),
            ],
        );
        let (entries, _) = choose(&inputs, &without_tools(), &PolicyOptions::default());
        assert!(made_here(&entries).is_empty(), "{entries:?}");
    }

    #[test]
    fn what_no_coming_file_replaces_is_made_here() {
        // Apple's thumbnail is too small for the grid.
        let inputs = photo(
            false,
            vec![
                file(1, FileKind::Original, false, HEIC, (4032, 3024), DONE),
                file(2, FileKind::Thumb, false, JPEG, (120, 90), DONE),
            ],
        );
        let (entries, _) = choose(&inputs, &without_tools(), &PolicyOptions::default());
        assert_eq!(
            made_here(&entries),
            [policy::Purpose::Thumb, policy::Purpose::Preview]
        );
    }
}
