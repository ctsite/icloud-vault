//! Media work after a sync: metadata read in Rust, Apple's renditions used
//! where they fit, derivatives made with libvips and ffmpeg where they do
//! not. The test that makes real derivatives needs the tools; it is
//! skipped without them unless `ICV_MEDIA_REQUIRE_TOOLS=1` (as in the
//! development container), which makes it fail instead.

mod common;

use std::path::Path;
use std::process::Command;

use common::*;
use icv_catalog::{AssetId, DerivativeSource, JobState, Purpose, RunStatus};
use icv_engine::{Cancel, Engine, SyncMode, SyncRequest};
use icv_media::{Capabilities, MediaConfig, MediaProcessor, ToolPaths};

fn engine_with_media(
    h: &Harness,
    processor: MediaProcessor,
    rt: &tokio::runtime::Runtime,
) -> Engine {
    let store = icv_engine::FileSessionStore::new(&h.sessions).unwrap();
    let engine = Engine::new(
        h.catalog(),
        h.config(),
        std::sync::Arc::new(store),
        Some(processor),
    );
    rt.block_on(engine.recover()).unwrap();
    engine
}

fn assets(h: &Harness) -> Vec<AssetId> {
    let mut v: Vec<AssetId> = h
        .catalog()
        .writer()
        .unwrap()
        .local_files(Some(h.account), None, None, 1000)
        .unwrap()
        .into_iter()
        .filter_map(|f| f.asset)
        .collect();
    v.sort();
    v.dedup();
    v
}

#[test]
fn without_tools_metadata_is_read_and_derivatives_wait() {
    let h = Harness::new();
    // HEIC originals with Apple's thumbnail and no medium rendition: the
    // thumbnail is Apple's, the preview has to be made here.
    h.fake.add_photos(0, 2);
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
    let processor = MediaProcessor::new(config, Capabilities::detect(&none));
    let rt = runtime();
    let engine = engine_with_media(&h, processor, &rt);
    let r = rt
        .block_on(engine.sync_account(h.account, SyncRequest::new(SyncMode::Auto)))
        .unwrap();
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    // The sync planned the media work of what it downloaded.
    let p = r.media.unwrap();
    assert_eq!(p.assets_planned, 2);
    // Apple's thumbnail serves as thumbnail and, until a preview can be
    // made, as preview.
    assert_eq!(p.apple_derivatives, 4, "{p:?}");
    assert_eq!(p.jobs_queued, 4, "previews and metadata: {p:?}");
    let ran = rt
        .block_on(engine.run_media_jobs(None, Cancel::new()))
        .unwrap();
    assert_eq!(ran.metadata_read, 2, "{ran:?}");
    assert_eq!(ran.jobs_waiting_for_tools, 2, "{ran:?}");
    // Planned once: nothing new to plan until a file changes.
    let p = rt.block_on(engine.plan_media(h.account)).unwrap();
    assert_eq!(p.assets_planned, 0);
    // Apple's thumbnail is recorded as the item's thumbnail.
    let cat = h.catalog();
    for a in assets(&h) {
        assert!(
            cat.writer()
                .unwrap()
                .derivative_path(a, Purpose::Thumb, DerivativeSource::Apple)
                .unwrap()
                .is_none(),
            "Apple's renditions are recorded by file, not path"
        );
    }
    // Once tools are there, the waiting jobs are queued again.
    let n = cat
        .writer()
        .unwrap()
        .requeue_failed_jobs(&["media.still"], Some("missing tool: "), 0)
        .unwrap();
    assert_eq!(n, 2);
}

/// A media processor that finds none of its tools: planning works, the
/// jobs wait.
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

/// Waits (up to 20 seconds) for `done`.
fn eventually(mut done: impl FnMut() -> bool) -> bool {
    for _ in 0..400 {
        if done() {
            return true;
        }
        pause(50);
    }
    false
}

/// The items of the account without a ready thumbnail (the summary's
/// `thumb` is null for them).
fn without_thumb(h: &Harness) -> Vec<AssetId> {
    h.catalog()
        .writer()
        .unwrap()
        .assets_missing_derivative(h.account, Purpose::Thumb, None, 1000)
        .unwrap()
}

#[test]
fn renditions_show_while_the_sync_still_downloads() {
    let h = Harness::new();
    h.fake.add_photos(0, 3);
    // The originals take their time; Apple's thumbnails come first.
    h.fake.hold_downloads("public.heic");
    let rt = runtime();
    let mut config = h.config();
    config.media_plan_interval = std::time::Duration::from_millis(50);
    let store = icv_engine::FileSessionStore::new(&h.sessions).unwrap();
    let engine = Engine::new(
        h.catalog(),
        config,
        std::sync::Arc::new(store),
        Some(without_tools()),
    );
    rt.block_on(engine.recover()).unwrap();
    let mut events = engine.subscribe();
    let account = h.account;
    let e2 = engine.clone();
    let sync = rt.spawn(async move {
        e2.sync_account(account, SyncRequest::new(SyncMode::Auto))
            .await
    });
    // Every item shows its thumbnail while the originals still download.
    let shown = eventually(|| {
        // Every item is listed (photos have no poster), none without its
        // thumbnail.
        let listed = h
            .catalog()
            .writer()
            .unwrap()
            .assets_missing_derivative(h.account, Purpose::Poster, None, 1000)
            .unwrap()
            .len();
        listed == 3 && without_thumb(&h).is_empty()
    });
    assert!(
        shown,
        "no thumbnails during the sync: {:?}",
        without_thumb(&h)
    );
    assert!(!sync.is_finished() && engine.is_running(account));
    // And it was told.
    let told = rt.block_on(async {
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                match events.recv().await {
                    Ok(icv_engine::EngineEvent::MediaPlanned {
                        account: a,
                        derivatives,
                        ..
                    }) if a == account && derivatives > 0 => return true,
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => return false,
                }
            }
        })
        .await
        .unwrap_or(false)
    });
    assert!(told);
    h.fake.release_downloads("public.heic");
    let r = rt.block_on(sync).unwrap().unwrap();
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert!(without_thumb(&h).is_empty());
    h.check_invariants();
}

#[test]
fn nothing_is_made_here_for_apples_thumbnail_still_to_come() {
    let h = Harness::new();
    h.fake.add_photos(0, 3);
    // Apple's thumbnails take their time; the originals land first.
    h.fake.hold_downloads("public.jpeg");
    let rt = runtime();
    let mut config = h.config();
    config.media_plan_interval = std::time::Duration::from_millis(50);
    let store = icv_engine::FileSessionStore::new(&h.sessions).unwrap();
    let engine = Engine::new(
        h.catalog(),
        config,
        std::sync::Arc::new(store),
        Some(without_tools()),
    );
    rt.block_on(engine.recover()).unwrap();
    let account = h.account;
    let e2 = engine.clone();
    let sync = rt.spawn(async move {
        e2.sync_account(account, SyncRequest::new(SyncMode::Auto))
            .await
    });
    let queued = |h: &Harness| {
        h.catalog()
            .reader()
            .unwrap()
            .jobs(JobState::Queued, 100)
            .unwrap()
    };
    // The originals are in and planned: their metadata is to be read, a
    // preview made (no medium rendition), but no thumbnail.
    let planned = eventually(|| {
        queued(&h)
            .iter()
            .filter(|j| j.kind == "media.metadata")
            .count()
            == 3
    });
    assert!(planned, "{:?}", queued(&h));
    pause(300);
    let thumbs = |h: &Harness| {
        queued(h)
            .into_iter()
            .filter(|j| j.payload["purpose"] == "thumb")
            .count()
    };
    assert_eq!(thumbs(&h), 0, "{:?}", queued(&h));
    assert!(!sync.is_finished());
    h.fake.release_downloads("public.jpeg");
    let r = rt.block_on(sync).unwrap().unwrap();
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    // Apple's thumbnails, once there.
    assert!(without_thumb(&h).is_empty());
    assert_eq!(thumbs(&h), 0);
    h.check_invariants();
}

fn tools_or_skip(test: &str) -> Option<MediaProcessor> {
    let caps = Capabilities::detect(&ToolPaths::default());
    let complete = caps.vips.is_some() && caps.ffmpeg.is_some() && caps.ffprobe.is_some();
    if !complete {
        assert!(
            std::env::var("ICV_MEDIA_REQUIRE_TOOLS").as_deref() != Ok("1"),
            "{test}: ICV_MEDIA_REQUIRE_TOOLS=1 but tools are missing: {:?}",
            caps.problems
        );
        eprintln!("{test}: SKIPPED (no libvips/ffmpeg here)");
        return None;
    }
    Some(MediaProcessor::new(MediaConfig::default(), caps))
}

fn run(program: &str, args: &[&str]) {
    let out = Command::new(program).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "{program} {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn derivatives_are_made_where_the_tools_are() {
    let Some(processor) = tools_or_skip("derivatives_are_made_where_the_tools_are") else {
        return;
    };
    let h = Harness::new();
    let work = h.dir.path().join("samples");
    std::fs::create_dir_all(&work).unwrap();
    let jpg = work.join("a.jpg");
    let mov = work.join("b.mov");
    run(
        "vips",
        &[
            "gaussnoise",
            &format!("{}[Q=85]", jpg.display()),
            "3000",
            "2000",
        ],
    );
    run(
        "ffmpeg",
        &[
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x360:rate=24",
            "-t",
            "2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-y",
            mov.to_str().unwrap(),
        ],
    );
    let bytes = |p: &Path| std::fs::read(p).unwrap();
    h.fake
        .add_content(1, "IMG_0001.JPG", "public.jpeg", bytes(&jpg), false);
    h.fake.add_content(
        2,
        "IMG_0002.MOV",
        "com.apple.quicktime-movie",
        bytes(&mov),
        true,
    );
    let rt = runtime();
    let engine = engine_with_media(&h, processor, &rt);
    let r = rt
        .block_on(engine.sync_account(h.account, SyncRequest::new(SyncMode::Auto)))
        .unwrap();
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    let p = r.media.unwrap();
    assert_eq!(p.assets_planned, 2, "{p:?}");
    let ran = rt
        .block_on(engine.run_media_jobs(None, Cancel::new()))
        .unwrap();
    assert_eq!(ran.jobs_failed + ran.jobs_waiting_for_tools, 0, "{ran:?}");
    assert_eq!(ran.metadata_read, 2, "{ran:?}");
    let cat = h.catalog();
    let mut made = 0;
    for a in assets(&h) {
        for purpose in [
            Purpose::Thumb,
            Purpose::Preview,
            Purpose::Poster,
            Purpose::Video,
        ] {
            if let Some(path) = cat
                .writer()
                .unwrap()
                .derivative_path(a, purpose, DerivativeSource::Local)
                .unwrap()
            {
                let full = h.cache.join(&path);
                let len = std::fs::metadata(&full).unwrap().len();
                assert!(len > 0, "{}", full.display());
                made += 1;
            }
        }
    }
    // The photo's thumbnail and preview (too large to show directly), the
    // video's thumbnail, poster and web version.
    assert!(made >= 4, "made {made} derivatives, jobs {ran:?}");
    eprintln!("made {made} derivatives: {ran:?}");
}

fn no_tools() -> MediaProcessor {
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

/// Fails the planning of media work, or holds the first media job until
/// the test opens the gate.
struct Faults {
    fail_planning: bool,
    gate: Option<std::sync::Arc<tokio::sync::Notify>>,
    paused: std::sync::atomic::AtomicBool,
}

impl icv_engine::hooks::Hooks for Faults {
    fn at(&self, point: icv_engine::hooks::HookPoint) -> Option<icv_engine::hooks::HookFuture> {
        if matches!(point, icv_engine::hooks::HookPoint::MediaJobStarted { .. })
            && let Some(gate) = &self.gate
            && !self.paused.swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            let gate = gate.clone();
            return Some(Box::pin(async move { gate.notified().await }));
        }
        None
    }

    fn fail(&self, point: icv_engine::hooks::HookPoint) -> Option<String> {
        (self.fail_planning && matches!(point, icv_engine::hooks::HookPoint::PlanningMedia { .. }))
            .then(|| "planning broke".to_owned())
    }
}

fn engine_with(
    h: &Harness,
    config: icv_engine::EngineConfig,
    rt: &tokio::runtime::Runtime,
) -> Engine {
    let store = icv_engine::FileSessionStore::new(&h.sessions).unwrap();
    let engine = Engine::new(
        h.catalog(),
        config,
        std::sync::Arc::new(store),
        Some(no_tools()),
    );
    rt.block_on(engine.recover()).unwrap();
    engine
}

#[test]
fn a_failure_to_plan_media_work_does_not_fail_the_sync() {
    let h = Harness::new();
    h.fake.add_photos(0, 2);
    let rt = runtime();
    let mut config = h.config();
    config.hooks = Some(std::sync::Arc::new(Faults {
        fail_planning: true,
        gate: None,
        paused: Default::default(),
    }));
    let engine = engine_with(&h, config, &rt);
    let r = rt
        .block_on(engine.sync_account(h.account, SyncRequest::new(SyncMode::Auto)))
        .unwrap();
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    assert_eq!(r.downloads.files, 4);
    assert!(r.media.is_none());
    assert!(r.media_error.as_deref().unwrap().contains("planning broke"));
    let open = |h: &Harness| -> Vec<String> {
        h.catalog()
            .reader()
            .unwrap()
            .sync_failures(h.account, None, true, 10)
            .unwrap()
            .into_iter()
            .map(|f| f.stage)
            .collect()
    };
    assert_eq!(open(&h), ["media"]);
    // The next run plans what is due, and the failure is resolved.
    let engine = engine_with(&h, h.config(), &rt);
    let r = rt
        .block_on(engine.sync_account(h.account, SyncRequest::new(SyncMode::Auto)))
        .unwrap();
    assert_eq!(r.media.unwrap().assets_planned, 2);
    assert!(open(&h).is_empty());
}

#[test]
fn a_long_media_job_keeps_its_lease() {
    let h = Harness::new();
    h.fake.add_photos(0, 1);
    let rt = runtime();
    let gate = std::sync::Arc::new(tokio::sync::Notify::new());
    let mut config = h.config();
    // Renewed every second: only a stall of three seconds would let it
    // lapse, however busy the machine.
    config.media_lease = std::time::Duration::from_secs(4);
    config.hooks = Some(std::sync::Arc::new(Faults {
        fail_planning: false,
        gate: Some(gate.clone()),
        paused: Default::default(),
    }));
    let engine = engine_with(&h, config, &rt);
    let r = rt
        .block_on(engine.sync_account(h.account, SyncRequest::new(SyncMode::Auto)))
        .unwrap();
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    let runner = {
        let engine = engine.clone();
        rt.spawn(async move { engine.run_media_jobs(Some(1), Cancel::new()).await })
    };
    let running = |h: &Harness| {
        h.catalog()
            .reader()
            .unwrap()
            .jobs(icv_catalog::JobState::Running, 10)
            .unwrap()
    };
    let wait = |what: &str, cond: &mut dyn FnMut() -> bool| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !cond() {
            assert!(
                std::time::Instant::now() < until,
                "timed out waiting for {what}"
            );
            pause(20);
        }
    };
    // The job is held at its start; its lease is renewed meanwhile, past
    // the first one.
    wait("the job to start", &mut || !running(&h).is_empty());
    let job = running(&h)[0].clone();
    let first = job.lease_until.unwrap();
    wait("a renewal", &mut || {
        running(&h)
            .first()
            .and_then(|j| j.lease_until)
            .is_some_and(|l| l > first)
    });
    wait("the first lease to run out", &mut || {
        icv_catalog::time::now_ms() > first + 100
    });
    let jobs = running(&h);
    assert_eq!(jobs.len(), 1, "still running");
    assert_eq!(jobs[0].id, job.id);
    assert!(jobs[0].lease_until.unwrap() > icv_catalog::time::now_ms());
    // Another worker finds it reserved.
    let now = icv_catalog::time::now_ms();
    let taken = h
        .catalog()
        .writer()
        .unwrap()
        .claim_job(&[job.kind.as_str()], 1000, now)
        .unwrap();
    if let Some(other) = taken {
        assert_ne!(other.id, job.id);
        h.catalog()
            .writer()
            .unwrap()
            .complete_job(other.id, now)
            .unwrap();
    }
    gate.notify_one();
    let report = rt.block_on(runner).unwrap().unwrap();
    assert_eq!(
        report.jobs_done + report.jobs_failed + report.jobs_waiting_for_tools,
        1
    );
    assert!(running(&h).is_empty());
}

/// A preview made here earlier (it would win over Apple's) goes once a
/// rendition of Apple's, or the original itself, serves for good: an item
/// edited in iCloud must not keep showing its old version.
#[test]
fn a_derivative_made_here_goes_when_apple_serves_for_good() {
    let h = Harness::new();
    // A small JPEG: browsers show the original as it is.
    let mut a = NewItem::photo(1);
    a.filename = "IMG_0001.JPG".into();
    a.uti = "public.jpeg";
    a.content = Some(icv_testkit::library::PHOTOS[0].to_vec());
    a.original_size = (640, 480);
    h.fake.add(1, a);
    let rt = runtime();
    let engine = engine_with_media(&h, no_tools(), &rt);
    let r = rt
        .block_on(engine.sync_account(h.account, SyncRequest::new(SyncMode::Auto)))
        .unwrap();
    assert_eq!(r.status, RunStatus::Succeeded, "{:?}", r.error);
    let asset = assets(&h)[0];
    let cat = h.catalog();
    // As if a preview had been made here before.
    let old = "derivatives/1/001/1/preview-0123456789abcdef.webp";
    let path = h.cache.join(old);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"old preview").unwrap();
    cat.writer()
        .unwrap()
        .put_derivative(
            asset,
            &icv_catalog::DerivativeInput {
                purpose: Purpose::Preview,
                source: DerivativeSource::Local,
                file: None,
                path: Some(old),
                format: Some("webp"),
                width: Some(640),
                height: Some(480),
                size: Some(11),
                content_hash: Some("0123456789abcdef"),
                state: icv_catalog::DerivativeState::Ready,
                error: None,
            },
            0,
        )
        .unwrap();
    // A file of the item changed: its media work is planned again.
    {
        let path = h.catalog_path.clone();
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute("UPDATE assets SET media_planned_at = NULL", [])
            .unwrap();
    }
    let p = rt.block_on(engine.plan_media(h.account)).unwrap();
    assert_eq!(p.assets_planned, 1);
    assert!(
        cat.writer()
            .unwrap()
            .derivative_path(asset, Purpose::Preview, DerivativeSource::Local)
            .unwrap()
            .is_none()
    );
    assert!(!path.exists(), "its file is deleted");
    // The original serves as the preview.
    assert!(
        cat.writer()
            .unwrap()
            .derivative_path(asset, Purpose::Preview, DerivativeSource::Apple)
            .unwrap()
            .is_none(),
        "Apple's (or the original) is recorded by file"
    );
}
