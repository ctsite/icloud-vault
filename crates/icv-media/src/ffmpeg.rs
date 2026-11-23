//! ffmpeg command lines: poster frames, web video (H.264 + AAC in MP4) and
//! remuxing, and what to do with a video for the web.

use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::caps::FfmpegCaps;
use crate::config::{BoxSize, VideoSpec};
use crate::exec::Invocation;
use crate::ffprobe::VideoInfo;
use crate::sniff::BrowserSupport;

/// `file:<path>`: ffmpeg then takes the path literally (no protocol
/// prefixes, no image sequence patterns).
pub fn file_url(path: &Path) -> OsString {
    let mut s = OsString::from("file:");
    s.push(path.as_os_str());
    s
}

/// What to do with a video so a browser can play it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebVideoAction {
    /// The file plays as it is (H.264/AAC in MP4).
    UseSource,
    /// The streams play but the container does not (H.264 in QuickTime):
    /// copy them into MP4.
    Remux,
    /// Encode H.264/AAC.
    Transcode,
}

/// Decides from the probe whether `info` can go to browsers as it is.
/// Pure; the rules are the conservative ones of [`BrowserSupport`]:
/// H.264 in 8-bit 4:2:0 (HEVC only when allowed), AAC or MP3 or no audio,
/// in MP4 (QuickTime is remuxed).
pub fn decide_web_video(info: &VideoInfo, browser: &BrowserSupport) -> WebVideoAction {
    let eight_bit_420 = matches!(info.pix_fmt.as_deref(), Some("yuv420p" | "yuvj420p"));
    let video_ok = match info.video_codec.as_deref() {
        Some("h264") => eight_bit_420,
        Some("hevc") => {
            browser.hevc && matches!(info.pix_fmt.as_deref(), Some("yuv420p" | "yuv420p10le"))
        }
        _ => false,
    };
    let audio_ok = matches!(info.audio_codec.as_deref(), None | Some("aac" | "mp3"));
    if !(video_ok && audio_ok && info.is_iso_media()) {
        return WebVideoAction::Transcode;
    }
    let mp4 = info
        .tags
        .get("major_brand")
        .is_some_and(|b| b.trim() != "qt");
    if mp4 {
        WebVideoAction::UseSource
    } else {
        WebVideoAction::Remux
    }
}

/// When to take the poster frame: one second in (the first frames are
/// often dark or blurred), or the start of a clip of two seconds or less.
pub fn poster_time(duration_ms: Option<i64>) -> Duration {
    match duration_ms {
        Some(d) if d > 2000 => Duration::from_secs(1),
        _ => Duration::ZERO,
    }
}

/// Fits a displayed `w`×`h` into `size` with even sides (4:2:0 needs them).
pub fn even_fit(size: &BoxSize, w: u32, h: u32) -> (u32, u32) {
    let (fw, fh) = size.fit(w, h);
    let even = |n: u32| (n - n % 2).max(2);
    (even(fw), even(fh))
}

/// The filters that tone-map HLG or PQ video to SDR BT.709 at `w`×`h`
/// (zscale with the Hable curve), taking the input's own transfer, matrix
/// and primaries when known. The first zscale also resizes, so the
/// expensive linear-light float stages run at the output size, not at 4K.
pub fn tonemap_chain(info: &VideoInfo, w: u32, h: u32) -> String {
    let mut first = format!("zscale=w={w}:h={h}:t=linear:npl=100");
    if let Some(t) = &info.color_transfer {
        first.push_str(&format!(":tin={t}"));
    }
    if let Some(m) = &info.color_space {
        first.push_str(&format!(":min={m}"));
    }
    if let Some(p) = &info.color_primaries {
        first.push_str(&format!(":pin={p}"));
    }
    format!(
        "{first},format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=hable:desat=0,\
         zscale=t=bt709:m=bt709:r=tv,format=yuv420p"
    )
}

/// Common start of every ffmpeg run.
fn base(ff: &FfmpegCaps, threads: u32) -> Invocation {
    Invocation::new("ffmpeg", &ff.program)
        .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y"])
        .args(["-threads", &threads.to_string()])
        .args(["-filter_threads", &threads.to_string()])
}

/// Video filters: scaling to `w`×`h` (the input is already rotated
/// upright by ffmpeg), tone mapping when asked, then 8-bit 4:2:0.
fn video_filters(info: &VideoInfo, tonemap: bool, w: u32, h: u32) -> String {
    if tonemap {
        tonemap_chain(info, w, h)
    } else {
        format!("scale={w}:{h}:flags=lanczos,format=yuv420p")
    }
}

/// How to take a poster frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PosterParams {
    /// The frame is fitted into this.
    pub size: BoxSize,
    pub tonemap: bool,
    /// Where in the video ([`poster_time`]).
    pub at: Duration,
}

/// A JPEG poster frame of `input`.
pub fn poster_invocation(
    ff: &FfmpegCaps,
    threads: u32,
    info: &VideoInfo,
    input: &Path,
    output: &Path,
    p: &PosterParams,
) -> Invocation {
    let (dw, dh) = info.display_size().unwrap_or((p.size.width, p.size.height));
    let (w, h) = even_fit(&p.size, dw, dh);
    let (tonemap, at) = (p.tonemap, p.at);
    let mut inv = base(ff, threads);
    if !at.is_zero() {
        inv = inv.args(["-ss", &format!("{:.3}", at.as_secs_f64())]);
    }
    inv.arg("-i")
        .arg(file_url(input))
        .args(["-map", "0:v:0", "-frames:v", "1", "-an", "-sn", "-dn"])
        .args(["-vf", &video_filters(info, tonemap, w, h)])
        .args(["-c:v", "mjpeg", "-q:v", "2", "-f", "image2", "-update", "1"])
        .arg(file_url(output))
}

/// The web version of `input`: H.264 + AAC in MP4 with `faststart`, the
/// shorter side at most `spec.max_short_side`. Progress goes to stdout
/// (`-progress pipe:1`), see [`progress_of`].
pub fn web_video_invocation(
    ff: &FfmpegCaps,
    threads: u32,
    info: &VideoInfo,
    input: &Path,
    output: &Path,
    spec: &VideoSpec,
    tonemap: bool,
) -> Invocation {
    let (dw, dh) = info.display_size().unwrap_or((1280, 720));
    let short = dw.min(dh).max(1);
    let scale = (f64::from(spec.max_short_side) / f64::from(short)).min(1.0);
    let target = BoxSize {
        width: (f64::from(dw) * scale).round() as u32,
        height: (f64::from(dh) * scale).round() as u32,
    };
    let (w, h) = even_fit(&target, dw, dh);
    let mut inv = base(ff, threads)
        .args(["-nostats", "-progress", "pipe:1"])
        .arg("-i")
        .arg(file_url(input))
        .args(["-map", "0:v:0", "-map", "0:a:0?", "-sn", "-dn"])
        .args(["-map_metadata", "-1", "-map_chapters", "-1"])
        .args(["-vf", &video_filters(info, tonemap, w, h)])
        .args(["-c:v", "libx264", "-preset", &spec.preset])
        .args([
            "-crf",
            &spec.crf.to_string(),
            "-profile:v",
            "high",
            "-pix_fmt",
            "yuv420p",
        ])
        .args(["-threads", &threads.to_string()])
        .args(["-fpsmax", &spec.max_fps.to_string()]);
    if tonemap {
        inv = inv.args([
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
            "-colorspace",
            "bt709",
        ]);
    }
    inv = if info.audio_codec.as_deref() == Some("aac") && info.audio_channels.unwrap_or(2) <= 2 {
        inv.args(["-c:a", "copy"])
    } else {
        let mut i = inv.args(["-c:a", "aac", "-b:a", &format!("{}k", spec.audio_kbps)]);
        if info.audio_channels.unwrap_or(2) > 2 {
            i = i.args(["-ac", "2"]);
        }
        i
    };
    inv.args(["-movflags", "+faststart", "-f", "mp4"])
        .arg(file_url(output))
}

/// Copies the first video and audio stream of `input` into MP4.
/// The video is tagged the way browsers expect it in MP4: `avc1` for
/// H.264, `hvc1` for HEVC (Safari plays HEVC only with that tag).
pub fn remux_invocation(
    ff: &FfmpegCaps,
    info: &VideoInfo,
    input: &Path,
    output: &Path,
) -> Invocation {
    let mut inv = base(ff, 1)
        .arg("-i")
        .arg(file_url(input))
        .args([
            "-map", "0:v:0", "-map", "0:a:0?", "-sn", "-dn", "-c", "copy",
        ])
        .args(["-map_metadata", "-1", "-map_chapters", "-1"]);
    match info.video_codec.as_deref() {
        Some("h264") => inv = inv.args(["-tag:v", "avc1"]),
        Some("hevc") => inv = inv.args(["-tag:v", "hvc1"]),
        _ => {}
    }
    inv.args(["-movflags", "+faststart", "-f", "mp4"])
        .arg(file_url(output))
}

/// How far a run is, from a `-progress` line: the fraction of `duration_ms`
/// done (`out_time_us=`), or 1.0 at `progress=end`.
pub fn progress_of(line: &str, duration_ms: Option<i64>) -> Option<f64> {
    if line.trim() == "progress=end" {
        return Some(1.0);
    }
    let us: i64 = line
        .strip_prefix("out_time_us=")
        .or_else(|| line.strip_prefix("out_time_ms="))?
        .trim()
        .parse()
        .ok()?;
    let total = duration_ms.filter(|d| *d > 0)? * 1000;
    Some((us as f64 / total as f64).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn caps() -> FfmpegCaps {
        FfmpegCaps {
            program: "ffmpeg".into(),
            version: "8.1.3".into(),
            configuration: String::new(),
            decoders: BTreeSet::new(),
            encoders: BTreeSet::new(),
            filters: BTreeSet::new(),
        }
    }

    fn info(codec: &str, pix: &str, audio: Option<&str>, brand: &str) -> VideoInfo {
        let mut v = VideoInfo {
            container: "mov,mp4,m4a,3gp,3g2,mj2".into(),
            video_codec: Some(codec.into()),
            pix_fmt: Some(pix.into()),
            audio_codec: audio.map(str::to_string),
            width: Some(3840),
            height: Some(2160),
            duration_ms: Some(10_000),
            ..Default::default()
        };
        v.tags.insert("major_brand".into(), brand.into());
        v
    }

    fn strings(inv: &Invocation) -> Vec<String> {
        inv.argv()
            .into_iter()
            .map(|a| a.into_string().unwrap())
            .collect()
    }

    #[test]
    fn decides_what_browsers_get() {
        let b = BrowserSupport::default();
        assert_eq!(
            decide_web_video(&info("h264", "yuv420p", Some("aac"), "mp42"), &b),
            WebVideoAction::UseSource
        );
        assert_eq!(
            decide_web_video(&info("h264", "yuv420p", None, "isom"), &b),
            WebVideoAction::UseSource
        );
        assert_eq!(
            decide_web_video(&info("h264", "yuv420p", Some("aac"), "qt  "), &b),
            WebVideoAction::Remux
        );
        assert_eq!(
            decide_web_video(&info("h264", "yuv420p10le", Some("aac"), "mp42"), &b),
            WebVideoAction::Transcode
        );
        assert_eq!(
            decide_web_video(&info("h264", "yuv420p", Some("pcm_s16le"), "mp42"), &b),
            WebVideoAction::Transcode
        );
        assert_eq!(
            decide_web_video(&info("hevc", "yuv420p10le", Some("aac"), "qt  "), &b),
            WebVideoAction::Transcode
        );
        let safari = BrowserSupport { hevc: true, ..b };
        assert_eq!(
            decide_web_video(&info("hevc", "yuv420p10le", Some("aac"), "qt  "), &safari),
            WebVideoAction::Remux
        );
        let mut mkv = info("h264", "yuv420p", Some("aac"), "mp42");
        mkv.container = "matroska,webm".into();
        assert_eq!(decide_web_video(&mkv, &b), WebVideoAction::Transcode);
    }

    #[test]
    fn web_video_command() {
        let mut v = info("hevc", "yuv420p10le", Some("aac"), "qt  ");
        v.rotation = 90;
        v.audio_channels = Some(2);
        let inv = web_video_invocation(
            &caps(),
            2,
            &v,
            Path::new("/in/-a clip [x] %d.mov"),
            Path::new("/out/.video-1.tmp.mp4"),
            &VideoSpec::default(),
            false,
        );
        let a = strings(&inv);
        let joined = a.join(" ");
        // Portrait 2160×3840 becomes 1080×1920.
        assert!(
            joined.contains("-vf scale=1080:1920:flags=lanczos,format=yuv420p"),
            "{joined}"
        );
        assert!(
            joined.contains("-c:v libx264 -preset veryfast -crf 23"),
            "{joined}"
        );
        assert!(joined.contains("-c:a copy"), "{joined}");
        assert!(joined.contains("-progress pipe:1"), "{joined}");
        assert!(a.contains(&"file:/in/-a clip [x] %d.mov".to_string()));
        assert_eq!(a.last().unwrap(), "file:/out/.video-1.tmp.mp4");
        assert_eq!(a[a.len() - 2], "mp4");
        let i = a.iter().position(|x| x == "-i").unwrap();
        assert_eq!(a[i + 1], "file:/in/-a clip [x] %d.mov");
    }

    #[test]
    fn web_video_tonemaps_and_downmixes() {
        let mut v = info("hevc", "yuv420p10le", Some("pcm_s24le"), "qt  ");
        v.color_transfer = Some("arib-std-b67".into());
        v.color_space = Some("bt2020nc".into());
        v.color_primaries = Some("bt2020".into());
        v.audio_channels = Some(6);
        v.width = Some(1280);
        v.height = Some(720);
        let inv = web_video_invocation(
            &caps(),
            1,
            &v,
            Path::new("/a.mov"),
            Path::new("/b.mp4"),
            &VideoSpec::default(),
            true,
        );
        let joined = strings(&inv).join(" ");
        assert!(
            joined.contains(
                "-vf zscale=w=1280:h=720:t=linear:npl=100:tin=arib-std-b67:min=bt2020nc:pin=bt2020,"
            ),
            "{joined}"
        );
        assert!(!joined.contains("flags=lanczos"), "{joined}");
        assert!(joined.contains("-c:a aac -b:a 128k -ac 2"), "{joined}");
        assert!(joined.contains("-color_trc bt709"), "{joined}");
    }

    #[test]
    fn poster_command() {
        let v = info("h264", "yuv420p", None, "mp42");
        let inv = poster_invocation(
            &caps(),
            2,
            &v,
            Path::new("/in/a.mp4"),
            Path::new("/out/.poster-1.tmp.jpg"),
            &PosterParams {
                size: BoxSize::square(2048),
                tonemap: false,
                at: poster_time(v.duration_ms),
            },
        );
        let joined = strings(&inv).join(" ");
        assert!(joined.contains("-ss 1.000 -i file:/in/a.mp4"), "{joined}");
        assert!(joined.contains("-frames:v 1"), "{joined}");
        assert!(joined.contains("scale=2048:1152"), "{joined}");
        assert!(
            joined.contains("-update 1 file:/out/.poster-1.tmp.jpg"),
            "{joined}"
        );
        assert_eq!(poster_time(Some(1500)), Duration::ZERO);
        assert_eq!(poster_time(None), Duration::ZERO);
    }

    #[test]
    fn remux_command() {
        let remux = |codec: &str| {
            strings(&remux_invocation(
                &caps(),
                &info(codec, "yuv420p", Some("aac"), "qt  "),
                Path::new("/a.mov"),
                Path::new("/b.mp4"),
            ))
            .join(" ")
        };
        assert!(remux("hevc").contains("-tag:v hvc1"));
        assert!(!remux("vp9").contains("-tag:v"));
        let joined = remux("h264");
        assert!(joined.contains("-tag:v avc1"), "{joined}");
        assert!(joined.contains("-c copy"), "{joined}");
        assert!(
            joined.contains("-movflags +faststart -f mp4 file:/b.mp4"),
            "{joined}"
        );
    }

    #[test]
    fn even_sizes() {
        assert_eq!(even_fit(&BoxSize::square(480), 4032, 3024), (480, 360));
        assert_eq!(even_fit(&BoxSize::square(101), 101, 51), (100, 50));
        assert_eq!(even_fit(&BoxSize::square(480), 1, 1), (2, 2));
    }

    #[test]
    fn reads_progress() {
        assert_eq!(progress_of("out_time_us=5000000", Some(10_000)), Some(0.5));
        assert_eq!(progress_of("out_time_ms=20000000", Some(10_000)), Some(1.0));
        assert_eq!(progress_of("progress=end", None), Some(1.0));
        assert_eq!(progress_of("out_time_us=N/A", Some(10_000)), None);
        assert_eq!(progress_of("frame=10", Some(10_000)), None);
        assert_eq!(progress_of("out_time_us=1", None), None);
    }
}
