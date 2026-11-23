//! Media work after a sync: metadata read in Rust, Apple's renditions used
//! where they fit, derivatives made with libvips and ffmpeg where they do
//! not. The test that makes real derivatives needs the tools; it is
//! skipped without them unless `ICV_MEDIA_REQUIRE_TOOLS=1` (as in the
//! development container), which makes it fail instead.

mod common;

use std::path::Path;
use std::process::Command;

use common::*;
use icv_catalog::{AssetId, DerivativeSource, Purpose, RunStatus};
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
    let p = rt.block_on(engine.plan_media(h.account)).unwrap();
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
    let p = rt.block_on(engine.plan_media(h.account)).unwrap();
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
