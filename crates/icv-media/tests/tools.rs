//! Tests that run libvips, ffmpeg and ffprobe on sample media made by
//! those tools. Skipped where the tools are missing, unless
//! `ICV_MEDIA_REQUIRE_TOOLS=1` (set by `scripts/container-test.sh`), which
//! makes a missing tool a failure.

mod common;

use std::path::Path;
use std::time::Duration;

use common::*;
use icv_media::{
    Error, FileType, JobOutput, MediaConfig, MediaJob, Purpose, WebVideoAction, sniff_file,
};

fn assert_clean(dir: &Path) {
    let temp: Vec<String> = names(dir)
        .into_iter()
        .filter(|n| n.starts_with('.'))
        .collect();
    assert!(temp.is_empty(), "temporary files left: {temp:?}");
}

#[test]
fn tools_are_complete() {
    let Some(p) = processor("tools_are_complete") else {
        return;
    };
    let caps = p.capabilities();
    for line in caps.summary() {
        eprintln!("{line}");
    }
    let v = caps.vips.as_ref().unwrap();
    assert_eq!(
        v.heic_decodes,
        Some(true),
        "HEIC decoding: {:?}",
        caps.problems
    );
    assert!(v.has("webpsave") && v.has("thumbnail"));
    let f = caps.ffmpeg.as_ref().unwrap();
    for enc in ["libx264", "aac", "mjpeg"] {
        assert!(f.encoders.contains(enc), "{enc}");
    }
    for dec in ["h264", "hevc", "aac"] {
        assert!(f.decoders.contains(dec), "{dec}");
    }
    assert!(f.can_tonemap(), "zscale/tonemap missing");
}

#[test]
fn jpeg_thumbnail_and_preview_are_upright_webp() {
    let Some(p) = processor("jpeg_thumbnail_and_preview_are_upright_webp") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    // Stored 1200×800, orientation 6: shown 800×1200.
    let src = make_jpeg_with_exif(dir.path(), "IMG_0001.JPG", 1200, 800, &ExifSpec::phone(6));
    let out = dir.path().join("cache/derivatives/1/001/1");
    let thumb = p.still(&src, &out, Purpose::Thumb, None).unwrap();
    assert_eq!((thumb.width, thumb.height), (320, 480));
    assert_eq!(thumb.format, "webp");
    assert_eq!(sniff_file(&thumb.path, None).unwrap(), FileType::Webp);
    assert!(thumb.file_name.starts_with("thumb-") && thumb.file_name.ends_with(".webp"));
    assert_eq!(&thumb.file_name[6..22], &thumb.content_hash[..16]);
    assert_eq!(thumb.size, std::fs::metadata(&thumb.path).unwrap().len());
    let preview = p.still(&src, &out, Purpose::Preview, None).unwrap();
    // Never enlarged.
    assert_eq!((preview.width, preview.height), (800, 1200));
    // No metadata is carried over (no EXIF, no location).
    let bytes = std::fs::read(&preview.path).unwrap();
    assert!(!bytes.windows(4).any(|w| w == b"EXIF" || w == b"Exif"));
    assert_clean(&out);
    eprintln!("jpeg thumb {:?} rss {:?}", thumb.elapsed, thumb.peak_rss);
}

#[test]
fn display_p3_is_converted_to_srgb() {
    let Some(p) = processor("display_p3_is_converted_to_srgb") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    // Pure sRGB red, re-encoded in Display P3 with the profile embedded.
    let red = d.join("red.v");
    tool(
        "vips",
        &["black", s(&d.join("black.v")), "64", "64", "--bands", "3"],
    );
    tool(
        "vips",
        &[
            "linear",
            s(&d.join("black.v")),
            s(&red),
            "1 1 1",
            "255 0 0",
            "--uchar",
        ],
    );
    let p3 = d.join("p3.jpg");
    tool(
        "vips",
        &[
            "icc_transform",
            s(&red),
            &format!("{}[Q=95]", s(&p3)),
            "p3",
            "--input-profile",
            "srgb",
            "--embedded",
        ],
    );
    let encoded = pixel(&p3, 32, 32);
    assert!(
        encoded[0] < 245.0 && encoded[1] > 30.0,
        "P3 encoding of red: {encoded:?}"
    );
    let thumb = p.still(&p3, &d.join("out"), Purpose::Thumb, None).unwrap();
    let back = pixel(&thumb.path, 32, 32);
    assert!(
        back[0] > 245.0 && back[1] < 20.0 && back[2] < 20.0,
        "converted: {back:?}"
    );
}

#[test]
fn heic_metadata_and_derivatives() {
    let Some(p) = processor("heic_metadata_and_derivatives") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let jpeg = make_jpeg_with_exif(dir.path(), "src.jpg", 1600, 1200, &ExifSpec::phone(1));
    let heic = dir.path().join("IMG_0002.HEIC");
    vips_copy(&jpeg, &heic, "[compression=hevc,Q=60]");
    assert_eq!(sniff_file(&heic, None).unwrap(), FileType::Heic);
    let m = p.metadata(&heic, None).unwrap();
    assert_eq!(m.file_type, Some(FileType::Heic));
    assert_eq!((m.width, m.height), (Some(1600), Some(1200)));
    assert_eq!(m.camera_model.as_deref(), Some("Test Phone 1"), "{m:?}");
    assert_eq!(m.tz_offset, Some(8 * 3600));
    assert!(m.latitude.is_some());
    let out = dir.path().join("out");
    let thumb = p.still(&heic, &out, Purpose::Thumb, None).unwrap();
    assert_eq!((thumb.width, thumb.height), (480, 360));
    assert_eq!(thumb.source_type, FileType::Heic);
    let preview = p.still(&heic, &out, Purpose::Preview, None).unwrap();
    assert_eq!((preview.width, preview.height), (1600, 1200));
    // EXIF orientation 6 in a HEIF without an `irot` box: HEIF decoders
    // ignore the EXIF tag, and the metadata must agree with the pixels.
    let jpeg6 = make_jpeg_with_exif(dir.path(), "src6.jpg", 1600, 1200, &ExifSpec::phone(6));
    let heic6 = dir.path().join("IMG_0006.HEIC");
    vips_copy(&jpeg6, &heic6, "[compression=hevc,Q=60]");
    let m6 = p.metadata(&heic6, None).unwrap();
    assert_eq!(m6.orientation, Some(6));
    let t6 = p.still(&heic6, &out, Purpose::Thumb, None).unwrap();
    let meta_landscape = m6.width > m6.height;
    let thumb_landscape = t6.width > t6.height;
    assert_eq!(
        meta_landscape, thumb_landscape,
        "metadata {m6:?} vs thumb {}x{}",
        t6.width, t6.height
    );
    assert_clean(&out);
}

#[test]
fn png_tiff_and_odd_names() {
    let Some(p) = processor("png_tiff_and_odd_names") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let src = make_jpeg(dir.path(), "src.jpg", 640, 480);
    let out = dir.path().join("out dir [x]");
    for (name, opts) in [
        ("-leading dash [1] %d.png", ""),
        ("ends with bracket [2]", ""),
        ("plain.tif", "[compression=deflate]"),
        // A name in another script (these are CJK ideographs).
        ("\u{7167}\u{7247} \u{6e2c}\u{8a66}.png", ""),
    ] {
        let target = dir.path().join(name);
        // `vips copy` picks the format from the name; write a PNG for the
        // bracket name through a temporary and rename it.
        if name.ends_with(']') {
            let tmp = dir.path().join("tmp.png");
            vips_copy(&src, &tmp, "");
            std::fs::rename(&tmp, &target).unwrap();
        } else {
            vips_copy(&src, &target, opts);
        }
        let t = p
            .still(&target, &out, Purpose::Thumb, None)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((t.width, t.height), (480, 360), "{name}");
        let m = p.metadata(&target, None).unwrap();
        assert_eq!((m.width, m.height), (Some(640), Some(480)), "{name}");
    }
    assert_clean(&out);
}

/// RAW: decoded when libvips has a RAW loader, a clear "unsupported"
/// error otherwise.
#[test]
fn raw_dng() {
    let Some(p) = processor("raw_dng") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let dng = dir.path().join("RAW_0001.DNG");
    std::fs::write(&dng, synthetic_dng(320, 240, &ExifSpec::phone(1))).unwrap();
    let out = dir.path().join("out");
    let loader = p.capabilities().vips.as_ref().unwrap().raw_loader();
    eprintln!("raw_dng: RAW loader {loader:?}");
    match loader {
        Some(_) => {
            let t = p.still(&dng, &out, Purpose::Thumb, None).unwrap();
            assert_eq!((t.width, t.height), (320, 240));
        }
        None => {
            let err = p.still(&dng, &out, Purpose::Thumb, None).unwrap_err();
            assert!(matches!(err, Error::Unsupported { .. }), "{err}");
            assert!(err.to_string().starts_with("DNG decoding"), "{err}");
        }
    }
    assert_clean(&out);
}

#[test]
fn bad_inputs_fail_cleanly() {
    let Some(p) = processor("bad_inputs_fail_cleanly") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    // A JPEG cut in half decodes partly (libvips is lenient) or fails, but
    // never leaves files behind; random bytes are refused.
    let src = make_jpeg(dir.path(), "src.jpg", 640, 480);
    let bytes = std::fs::read(&src).unwrap();
    let cut = dir.path().join("cut.jpg");
    std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    let _ = p.still(&cut, &out, Purpose::Thumb, None);
    let junk = dir.path().join("junk.jpg");
    std::fs::write(&junk, b"definitely not an image, just some bytes").unwrap();
    let err = p.still(&junk, &out, Purpose::Thumb, None).unwrap_err();
    assert!(matches!(err, Error::UnsupportedFile(_)), "{err}");
    let fake = dir.path().join("fake.heic");
    let mut b = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic".to_vec();
    b.extend_from_slice(&[0u8; 100]);
    std::fs::write(&fake, b).unwrap();
    let err = p.still(&fake, &out, Purpose::Thumb, None).unwrap_err();
    assert!(matches!(err, Error::ToolFailed { .. }), "{err}");
    assert!(err.to_string().contains("vips"), "{err}");
    let err = p.web_video(&junk, &out, None, &mut |_| {}).unwrap_err();
    assert!(matches!(err, Error::ToolFailed { .. }), "{err}");
    assert_clean(&out);
}

#[test]
fn timeouts_kill_the_tool_and_leave_nothing() {
    let mut config = MediaConfig::default();
    config.limits.still_timeout = Duration::from_millis(1);
    let Some(p) = processor_with("timeouts_kill_the_tool_and_leave_nothing", config) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let src = make_jpeg(dir.path(), "big.jpg", 4000, 3000);
    let out = dir.path().join("out");
    let err = p.still(&src, &out, Purpose::Preview, None).unwrap_err();
    assert!(matches!(err, Error::Timeout { .. }), "{err}");
    assert!(err.is_retryable());
    assert_clean(&out);
}

#[test]
fn h264_mp4_plays_as_it_is_and_mov_is_remuxed() {
    let Some(p) = processor("h264_mp4_plays_as_it_is_and_mov_is_remuxed") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let h264 = [
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
    ];
    let clip = |extra| Clip {
        w: 640,
        h: 360,
        secs: 2,
        audio: true,
        video: &h264,
        extra,
    };
    let mp4 = make_clip(dir.path(), "a.mp4", &clip(&["-movflags", "+faststart"]));
    let mov = make_clip(dir.path(), "b.mov", &clip(&[]));
    let out = dir.path().join("out");
    assert_eq!(p.web_video(&mp4, &out, None, &mut |_| {}).unwrap(), None);
    let probe = p.probe(&mov, None).unwrap();
    assert_eq!(probe.file_type, FileType::Mov);
    assert_eq!(probe.web_video, Some(WebVideoAction::Remux));
    let d = p.web_video(&mov, &out, None, &mut |_| {}).unwrap().unwrap();
    assert_eq!(d.action, Some(WebVideoAction::Remux));
    assert_eq!((d.width, d.height), (640, 360));
    let boxes = top_level_boxes(&d.path);
    let moov = boxes.iter().position(|b| b == "moov").unwrap();
    let mdat = boxes.iter().position(|b| b == "mdat").unwrap();
    assert!(moov < mdat, "not faststart: {boxes:?}");
    let again = p.probe(&d.path, None).unwrap();
    assert_eq!(again.web_video, Some(WebVideoAction::UseSource));
    // A file name in another script (CJK ideographs), for ffmpeg.
    let named = dir.path().join("\u{5f71}\u{7247} \u{4e00}.mov");
    std::fs::copy(&mov, &named).unwrap();
    let poster = p.poster(&named, &out).unwrap();
    assert_eq!((poster.width, poster.height), (640, 360));
    let m = p.metadata(&named, None).unwrap();
    assert_eq!(m.video_codec.as_deref(), Some("h264"));
    assert_clean(&out);
}

#[test]
fn hdr_hevc_portrait_is_transcoded_upright_and_tone_mapped() {
    let Some(p) = processor("hdr_hevc_portrait_is_transcoded_upright_and_tone_mapped") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    // 10-bit HEVC tagged HLG/BT.2020 like an iPhone's, landscape coded and
    // rotated for display with a display matrix.
    let hevc = [
        "-c:v",
        "libx265",
        "-preset",
        "ultrafast",
        "-x265-params",
        "log-level=error",
        "-pix_fmt",
        "yuv420p10le",
        "-tag:v",
        "hvc1",
        "-vf",
        "setparams=color_trc=arib-std-b67:color_primaries=bt2020:colorspace=bt2020nc",
    ];
    let coded = make_clip(
        dir.path(),
        "coded.mov",
        &Clip {
            w: 640,
            h: 360,
            secs: 3,
            audio: true,
            video: &hevc,
            extra: &[],
        },
    );
    let rotated = dir.path().join("IMG_0003.MOV");
    tool(
        "ffmpeg",
        &[
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-display_rotation",
            "90",
            "-i",
            s(&coded),
            "-c",
            "copy",
            "-movflags",
            "use_metadata_tags",
            "-metadata",
            "com.apple.quicktime.make=TestMaker",
            "-metadata",
            "com.apple.quicktime.model=Test Phone 1",
            "-metadata",
            "com.apple.quicktime.creationdate=2024-05-01T10:00:00+0800",
            "-metadata",
            "com.apple.quicktime.location.ISO6709=+25.0330+121.5654+010.000/",
            &format!("file:{}", s(&rotated)),
        ],
    );
    let info = p.probe_video(&rotated).unwrap();
    assert_eq!(info.rotation % 180, 90, "{info:?}");
    assert!(info.is_hdr());
    assert_eq!(info.display_size(), Some((360, 640)));

    let m = p.metadata(&rotated, None).unwrap();
    assert_eq!(m.video_codec.as_deref(), Some("hevc"));
    assert_eq!((m.width, m.height), (Some(360), Some(640)));
    assert_eq!(
        m.duration_ms.map(|d| (d + 50) / 100),
        Some(30),
        "{:?}",
        m.duration_ms
    );
    assert_eq!(m.frame_rate, Some(30.0));
    assert_eq!(m.camera_make.as_deref(), Some("TestMaker"), "{m:?}");
    assert_eq!(m.camera_model.as_deref(), Some("Test Phone 1"));
    assert_eq!(m.tz_offset, Some(8 * 3600), "{m:?}");
    assert_eq!(m.taken_at, Some(1_714_528_800_000));
    assert!((m.latitude.unwrap() - 25.033).abs() < 1e-6, "{m:?}");
    assert_eq!(m.extra["hdr"], true);

    let out = dir.path().join("out");
    let mut seen = Vec::new();
    let d = p
        .web_video(&rotated, &out, None, &mut |f| seen.push(f))
        .unwrap()
        .unwrap();
    assert_eq!(d.action, Some(WebVideoAction::Transcode));
    assert!(d.tonemapped);
    assert_eq!((d.width, d.height), (360, 640));
    assert!(
        seen.last() == Some(&1.0) && seen.windows(2).all(|w| w[0] <= w[1]),
        "{seen:?}"
    );
    let made = p.probe_video(&d.path).unwrap();
    assert_eq!(made.video_codec.as_deref(), Some("h264"));
    assert_eq!(made.pix_fmt.as_deref(), Some("yuv420p"));
    assert_eq!(made.audio_codec.as_deref(), Some("aac"));
    assert_eq!(made.rotation, 0);
    assert_eq!(made.color_transfer.as_deref(), Some("bt709"));
    // The location is not copied into the web version.
    assert!(
        !made.tags.keys().any(|k| k.contains("location")),
        "{:?}",
        made.tags
    );

    let poster = p.poster(&rotated, &out).unwrap();
    assert_eq!((poster.width, poster.height), (360, 640));
    assert!(poster.tonemapped);
    assert_eq!(poster.format, "jpeg");
    let thumb = p.video_thumb(&rotated, &out).unwrap();
    assert_eq!((thumb.width, thumb.height), (270, 480));
    assert_eq!(thumb.format, "webp");
    assert_clean(&out);
}

#[test]
fn jobs_run_from_their_json() {
    let Some(p) = processor("jobs_run_from_their_json") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let src = make_jpeg_with_exif(dir.path(), "a.jpg", 800, 600, &ExifSpec::phone(1));
    let job: MediaJob = serde_json::from_value(serde_json::json!({
        "op": "still",
        "input": src,
        "output_dir": dir.path().join("out"),
        "purpose": "thumb",
    }))
    .unwrap();
    match p.run(&job, &mut |_| {}).unwrap() {
        JobOutput::Derivative(d) => assert_eq!((d.width, d.height), (480, 360)),
        other => panic!("{other:?}"),
    }
    let job = MediaJob::Metadata {
        input: src,
        name_hint: None,
    };
    match p.run(&job, &mut |_| {}).unwrap() {
        JobOutput::Metadata(m) => assert_eq!(m.iso, Some(64)),
        other => panic!("{other:?}"),
    }
}

/// nom-exif and kamadak-exif on what the tools make (printed; run with
/// `--nocapture` to see the table). nom-exif must read all of them.
#[test]
fn exif_readers_on_tool_made_files() {
    let Some(p) = processor("exif_readers_on_tool_made_files") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let jpeg = make_jpeg_with_exif(d, "x.jpg", 320, 240, &ExifSpec::phone(1));
    let heic = d.join("x.heic");
    vips_copy(&jpeg, &heic, "[compression=hevc,Q=50]");
    let png = d.join("x.png");
    vips_copy(&jpeg, &png, "");
    let webp = d.join("x.webp");
    vips_copy(&jpeg, &webp, "");
    // (libvips does not write EXIF into TIFF; the synthetic TIFF in
    // tests/metadata.rs covers that format.)
    let h264 = [
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
    ];
    let meta = [
        "-movflags",
        "use_metadata_tags",
        "-metadata",
        "com.apple.quicktime.model=Test Phone 1",
        "-metadata",
        "com.apple.quicktime.creationdate=2024-05-01T10:00:00+0800",
    ];
    let clip = Clip {
        w: 320,
        h: 240,
        secs: 1,
        audio: true,
        video: &h264,
        extra: &meta,
    };
    let mov = make_clip(d, "x.mov", &clip);
    let mp4 = make_clip(d, "x.mp4", &clip);
    eprintln!(
        "{:<6} {:<36} {:<36} {:<28}",
        "file", "merged model / offset", "nom-exif alone", "kamadak-exif model"
    );
    for f in [&jpeg, &heic, &png, &webp, &mov, &mp4] {
        let m = p.metadata(f, None).unwrap();
        // What the pure-Rust parser found alone, before ffprobe's tags.
        let own = icv_media::read_metadata(f, sniff_file(f, None).unwrap()).unwrap();
        let kamadak = std::fs::File::open(f).ok().and_then(|file| {
            let e = exif::Reader::new()
                .read_from_container(&mut std::io::BufReader::new(file))
                .ok()?;
            e.get_field(exif::Tag::Model, exif::In::PRIMARY)
                .map(|x| x.display_value().to_string())
        });
        let ext = f.extension().unwrap().to_string_lossy().into_owned();
        eprintln!(
            "{:<6} {:<36} {:<36} {:<28}",
            ext,
            format!("{:?} / {:?}", m.camera_model, m.tz_offset),
            format!("{:?} / {:?}", own.camera_model, own.tz_offset),
            format!("{kamadak:?}")
        );
        assert_eq!(
            m.camera_model.as_deref(),
            Some("Test Phone 1"),
            "{ext}: {m:?}"
        );
        assert_eq!(m.tz_offset, Some(8 * 3600), "{ext}: {m:?}");
    }
}
