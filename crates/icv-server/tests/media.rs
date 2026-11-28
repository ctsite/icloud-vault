//! What the server makes for browsers on its own (with libvips and
//! ffmpeg): after a sync of items without Apple's renditions, the media
//! queue that runs in `serve` makes thumbnails, previews, posters and
//! playable video in the cache, the API serves them in place of the
//! stand-ins, and the website hears of it. Needs the tools; skipped
//! without them unless `ICV_MEDIA_REQUIRE_TOOLS=1` (as in the development
//! container), which makes it fail instead.

mod common;

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use common::*;
use icv_catalog::{AssetId, DerivativeSource, Purpose};
use icv_media::{Capabilities, MediaConfig, MediaProcessor, ToolPaths};
use icv_testkit::{AppleAccount, Fake, NewItem};
use reqwest::Method;
use serde_json::json;

const PW: &str = "apple password 1";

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

async fn fetch(c: &Client, path: &str) -> (u16, String, Vec<u8>) {
    let res = c.request(Method::GET, path).send().await.unwrap();
    let status = res.status().as_u16();
    let kind = res
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    (status, kind, res.bytes().await.unwrap().to_vec())
}

#[tokio::test]
async fn thumbnails_show_while_a_first_sync_still_downloads() {
    let fake = Fake::start();
    fake.add_photos(0, 4);
    // The originals take their time (a first sync takes days); Apple's
    // thumbnails come first.
    fake.hold_downloads("public.heic");
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    let t = TestServer::with_fake_media(&fake, media_without_tools(), |_| {}).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let account = link_account(
        &t,
        &fake,
        &ann,
        "ann@example.invalid",
        PW,
        json!({"firstRun": "none"}),
    )
    .await;
    let mut events = Events::open(&ann, None).await;
    sync_now(&ann, &account).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        let r = ann.get("/api/v1/library/assets?limit=10").await;
        let items = r.body["items"].as_array().unwrap().clone();
        if items.len() == 4 && items.iter().all(|i| i["thumb"]["url"].is_string()) {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "no thumbnails during the sync: {}",
            r.text
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // The website hears of them, and the sync is still under way.
    assert!(
        events
            .until("\"reason\":\"media\"", Duration::from_secs(10))
            .await,
        "{}",
        events.seen
    );
    let a = ann.get(&format!("/api/v1/accounts/{account}")).await;
    assert!(!a.body["sync"].is_null(), "{}", a.text);
    fake.release_downloads("public.heic");
    settled(&ann, &account, "ok").await;
}

#[tokio::test]
async fn serve_makes_thumbnails_previews_posters_and_web_video() {
    let Some(processor) = tools_or_skip("serve_makes_thumbnails_previews_posters_and_web_video")
    else {
        return;
    };
    let work = tempfile::tempdir().unwrap();
    let jpg = work.path().join("a.jpg");
    let heic = work.path().join("b.heic");
    let mov = work.path().join("c.mov");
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
        "vips",
        &[
            "copy",
            &jpg.display().to_string(),
            &format!("{}[Q=60]", heic.display()),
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
    let fake = Fake::start();
    // A JPEG too large to show as it is, without Apple's renditions.
    let mut a = NewItem::photo(1);
    a.filename = "IMG_0001.JPG".into();
    a.uti = "public.jpeg";
    a.content = Some(bytes(&jpg));
    a.original_size = (3000, 2000);
    a.thumb = false;
    fake.add(1, a);
    // A HEIC with Apple's small thumbnail only: the preview is made here,
    // the thumbnail stands in until then.
    let mut b = NewItem::photo(2);
    b.filename = "IMG_0002.HEIC".into();
    b.uti = "public.heic";
    b.content = Some(bytes(&heic));
    b.original_size = (3000, 2000);
    b.thumb_content = Some((
        icv_testkit::library::THUMBS[0].to_vec(),
        icv_testkit::library::THUMB_SIZES[0],
    ));
    fake.add(2, b);
    // A QuickTime video without Apple's playable rendition.
    let mut c = NewItem::photo(3);
    c.filename = "IMG_0003.MOV".into();
    c.uti = "com.apple.quicktime-movie";
    c.content = Some(bytes(&mov));
    c.video = true;
    c.thumb = false;
    c.original_size = (640, 360);
    fake.add(3, c);
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    let t = TestServer::with_fake_media(&fake, processor, |_| {}).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let account = link_account(
        &t,
        &fake,
        &ann,
        "ann@example.invalid",
        PW,
        json!({"firstRun": "none"}),
    )
    .await;
    let mut events = Events::open(&ann, None).await;
    sync_now(&ann, &account).await;
    settled(&ann, &account, "ok").await;
    // The website hears that media was made.
    assert!(
        events
            .until("\"reason\":\"media\"", Duration::from_secs(240))
            .await,
        "{}",
        events.seen
    );
    let r = ann.get("/api/v1/library/assets?limit=10").await;
    let items = r.body["items"].as_array().unwrap().clone();
    assert_eq!(items.len(), 3);
    let by_name = |name: &str| {
        let ann = ann.clone();
        let name = name.to_owned();
        let items = items.clone();
        async move {
            for i in &items {
                let id = i["id"].as_str().unwrap();
                let d = ann.get(&format!("/api/v1/assets/{id}")).await;
                if d.body["master"]["filename"] == name.as_str() {
                    return d.body;
                }
            }
            panic!("no {name}");
        }
    };
    let local = |asset: &str, purpose: Purpose| {
        let id = AssetId::new(asset.parse().unwrap());
        t.catalog
            .writer()
            .unwrap()
            .derivative_path(id, purpose, DerivativeSource::Local)
            .unwrap()
    };
    // Every item gets its renditions within a few minutes (a slow NAS).
    let deadline = tokio::time::Instant::now() + Duration::from_secs(240);
    loop {
        let a = by_name("IMG_0001.JPG").await;
        let b = by_name("IMG_0002.HEIC").await;
        let c = by_name("IMG_0003.MOV").await;
        let id = |d: &serde_json::Value| d["summary"]["id"].as_str().unwrap().to_owned();
        let done = local(&id(&a), Purpose::Thumb).is_some()
            && local(&id(&a), Purpose::Preview).is_some()
            && local(&id(&b), Purpose::Preview).is_some()
            && local(&id(&c), Purpose::Poster).is_some()
            && local(&id(&c), Purpose::Video).is_some();
        if done {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "media not made in time: {a}\n{b}\n{c}"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let cache = t.dir.path().join("cache");
    // The JPEG: a thumbnail and a preview made here (WebP), served as made.
    let a = by_name("IMG_0001.JPG").await;
    let id = a["summary"]["id"].as_str().unwrap().to_owned();
    let (s, kind, body) = fetch(&ann, a["summary"]["thumb"]["url"].as_str().unwrap()).await;
    assert_eq!((s, kind.as_str()), (200, "image/webp"));
    assert_eq!(
        body,
        std::fs::read(cache.join(local(&id, Purpose::Thumb).unwrap())).unwrap()
    );
    let (s, kind, body) = fetch(&ann, a["renditions"]["preview"]["url"].as_str().unwrap()).await;
    assert_eq!((s, kind.as_str()), (200, "image/webp"));
    assert_eq!(
        body,
        std::fs::read(cache.join(local(&id, Purpose::Preview).unwrap())).unwrap()
    );
    // The HEIC: the preview made here replaced Apple's thumbnail.
    let b = by_name("IMG_0002.HEIC").await;
    let id = b["summary"]["id"].as_str().unwrap().to_owned();
    let (s, kind, body) = fetch(&ann, b["renditions"]["preview"]["url"].as_str().unwrap()).await;
    assert_eq!((s, kind.as_str()), (200, "image/webp"));
    assert_eq!(
        body,
        std::fs::read(cache.join(local(&id, Purpose::Preview).unwrap())).unwrap()
    );
    // The video: a poster and an MP4 for browsers, with ranges.
    let c = by_name("IMG_0003.MOV").await;
    let (s, kind, poster) = fetch(&ann, c["renditions"]["poster"]["url"].as_str().unwrap()).await;
    assert_eq!((s, kind.as_str()), (200, "image/jpeg"));
    assert_eq!(&poster[..2], b"\xFF\xD8");
    let url = c["renditions"]["video"]["url"].as_str().unwrap().to_owned();
    let (s, kind, video) = fetch(&ann, &url).await;
    assert_eq!((s, kind.as_str()), (200, "video/mp4"));
    assert_eq!(&video[4..8], b"ftyp");
    let res = ann
        .request(Method::GET, &url)
        .header("range", "bytes=0-99")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 206);
    assert_eq!(res.bytes().await.unwrap().len(), 100);
    // The web version of the video is that MP4.
    let (s, kind, web) = fetch(
        &ann,
        &format!(
            "/api/v1/assets/{}/web",
            c["summary"]["id"].as_str().unwrap()
        ),
    )
    .await;
    assert_eq!((s, kind.as_str()), (200, "video/mp4"));
    assert_eq!(web, video);
}
