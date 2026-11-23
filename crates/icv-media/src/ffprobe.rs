//! What ffprobe says about a video.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::exec::Invocation;

/// A video's streams and container, from `ffprobe -show_format
/// -show_streams` (the first video and the first audio stream).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VideoInfo {
    /// ffprobe's format name (`mov,mp4,m4a,3gp,3g2,mj2`, `matroska,webm`).
    pub container: String,
    pub duration_ms: Option<i64>,
    /// Coded size, before rotation.
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Clockwise rotation to apply for display: 0, 90, 180 or 270.
    pub rotation: u32,
    /// ffprobe codec name (`h264`, `hevc`, `prores`).
    pub video_codec: Option<String>,
    pub profile: Option<String>,
    pub pix_fmt: Option<String>,
    pub bit_depth: Option<u32>,
    /// Average frame rate, else the stream's base rate.
    pub frame_rate: Option<f64>,
    pub color_transfer: Option<String>,
    pub color_primaries: Option<String>,
    pub color_space: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_channels: Option<u32>,
    pub bit_rate: Option<i64>,
    /// Container tags, keys in lower case (`creation_time`,
    /// `com.apple.quicktime.location.iso6709`, …).
    pub tags: BTreeMap<String, String>,
}

impl VideoInfo {
    /// The size as displayed, after rotation.
    pub fn display_size(&self) -> Option<(u32, u32)> {
        let (w, h) = (self.width?, self.height?);
        Some(if self.rotation % 180 == 90 {
            (h, w)
        } else {
            (w, h)
        })
    }

    /// Whether the video is HDR (HLG or PQ transfer), so an SDR version
    /// needs tone mapping.
    pub fn is_hdr(&self) -> bool {
        matches!(
            self.color_transfer.as_deref(),
            Some("arib-std-b67" | "smpte2084")
        )
    }

    pub fn has_video(&self) -> bool {
        self.video_codec.is_some()
    }

    /// Whether the container is MP4-like (MP4, MOV, M4V, 3GP).
    pub fn is_iso_media(&self) -> bool {
        self.container.split(',').any(|f| f == "mov" || f == "mp4")
    }
}

/// The invocation that probes `input` (an absolute path).
pub fn probe_invocation(program: &Path, input: &Path, timeout: Duration) -> Invocation {
    Invocation::new("ffprobe", program)
        .args([
            "-v",
            "error",
            "-hide_banner",
            "-of",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(crate::ffmpeg::file_url(input))
        .timeout(timeout)
        .stdout_limit(8 << 20)
}

/// Runs ffprobe on `input`.
pub fn probe(program: &Path, input: &Path, timeout: Duration) -> Result<VideoInfo> {
    let out = probe_invocation(program, input, timeout).run_ok()?;
    parse(&out.stdout)
}

/// Reads ffprobe's JSON.
pub fn parse(json: &[u8]) -> Result<VideoInfo> {
    let v: Value = serde_json::from_slice(json).map_err(|e| Error::BadOutput {
        tool: "ffprobe".into(),
        detail: e.to_string(),
    })?;
    let streams = v["streams"].as_array().cloned().unwrap_or_default();
    let video = streams.iter().find(|s| {
        s["codec_type"] == "video" && s["disposition"]["attached_pic"].as_i64() != Some(1)
    });
    let audio = streams.iter().find(|s| s["codec_type"] == "audio");
    let format = &v["format"];
    let mut info = VideoInfo {
        container: str_of(&format["format_name"]).unwrap_or_default(),
        bit_rate: num_of(&format["bit_rate"]).map(|b| b as i64),
        tags: tags_of(&format["tags"]),
        ..Default::default()
    };
    let duration = num_of(&format["duration"])
        .or_else(|| video.and_then(|s| num_of(&s["duration"])))
        .or_else(|| audio.and_then(|s| num_of(&s["duration"])));
    info.duration_ms = duration
        .filter(|d| d.is_finite() && *d >= 0.0)
        .map(|d| (d * 1000.0).round() as i64);
    if let Some(s) = video {
        info.video_codec = str_of(&s["codec_name"]);
        info.profile = str_of(&s["profile"]);
        info.pix_fmt = str_of(&s["pix_fmt"]);
        info.width = s["width"].as_u64().and_then(|w| u32::try_from(w).ok());
        info.height = s["height"].as_u64().and_then(|h| u32::try_from(h).ok());
        info.bit_depth = num_of(&s["bits_per_raw_sample"])
            .map(|b| b as u32)
            .or_else(|| info.pix_fmt.as_deref().map(depth_of_pix_fmt));
        info.frame_rate = rate_of(&s["avg_frame_rate"]).or_else(|| rate_of(&s["r_frame_rate"]));
        info.color_transfer = str_of(&s["color_transfer"]);
        info.color_primaries = str_of(&s["color_primaries"]);
        info.color_space = str_of(&s["color_space"]);
        info.rotation = rotation_of(s);
    }
    if let Some(s) = audio {
        info.audio_codec = str_of(&s["codec_name"]);
        info.audio_channels = s["channels"].as_u64().and_then(|c| u32::try_from(c).ok());
    }
    Ok(info)
}

fn str_of(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "unknown")
        .map(str::to_string)
}

/// A number that ffprobe writes as a string (`"12.345000"`) or a number.
fn num_of(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// `"30000/1001"` → 29.97; `"0/0"` → none.
fn rate_of(v: &Value) -> Option<f64> {
    let s = v.as_str()?;
    let (n, d) = s.split_once('/')?;
    let (n, d): (f64, f64) = (n.parse().ok()?, d.parse().ok()?);
    (n > 0.0 && d > 0.0).then(|| (n / d * 1000.0).round() / 1000.0)
}

fn tags_of(v: &Value) -> BTreeMap<String, String> {
    v.as_object()
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some((k.to_ascii_lowercase(), v.as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

/// Clockwise display rotation from the display matrix (ffmpeg 5 and
/// later report its counter-clockwise angle as `rotation`, e.g. -90) or
/// the old `rotate` tag (clockwise, e.g. "90").
fn rotation_of(stream: &Value) -> u32 {
    let from_matrix = stream["side_data_list"].as_array().and_then(|list| {
        list.iter()
            .find_map(|sd| num_of(&sd["rotation"]))
            .map(|r| -r)
    });
    let from_tag = || num_of(&stream["tags"]["rotate"]);
    let Some(deg) = from_matrix.or_else(from_tag) else {
        return 0;
    };
    let quarter = (deg / 90.0).round() as i64;
    (quarter.rem_euclid(4) * 90) as u32
}

fn depth_of_pix_fmt(p: &str) -> u32 {
    if p.contains("p10") || p.contains("10le") || p.contains("10be") {
        10
    } else if p.contains("p12") || p.contains("12le") {
        12
    } else {
        8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Shaped like ffprobe 8's output for a portrait iPhone HEVC video
    // (values are made up).
    const IPHONE_HEVC: &str = r#"{
      "streams": [
        {"index": 0, "codec_name": "hevc", "profile": "Main 10", "codec_type": "video",
         "width": 1920, "height": 1080, "pix_fmt": "yuv420p10le",
         "color_space": "bt2020nc", "color_transfer": "arib-std-b67", "color_primaries": "bt2020",
         "r_frame_rate": "30/1", "avg_frame_rate": "16200/541", "duration": "5.410000",
         "disposition": {"default": 1, "attached_pic": 0},
         "side_data_list": [{"side_data_type": "Display Matrix", "displaymatrix": "...", "rotation": -90}]},
        {"index": 1, "codec_name": "aac", "codec_type": "audio", "channels": 2, "duration": "5.410000"},
        {"index": 2, "codec_type": "data", "codec_tag_string": "mebx"}
      ],
      "format": {"filename": "file:/in/clip.mov", "format_name": "mov,mp4,m4a,3gp,3g2,mj2",
                 "duration": "5.410000", "bit_rate": "10234567",
                 "tags": {"creation_time": "2024-05-01T02:00:00.000000Z",
                          "com.apple.quicktime.make": "Apple",
                          "com.apple.quicktime.location.ISO6709": "+25.0330+121.5654+010.000/"}}
    }"#;

    #[test]
    fn reads_an_iphone_style_video() {
        let v = parse(IPHONE_HEVC.as_bytes()).unwrap();
        assert_eq!(v.video_codec.as_deref(), Some("hevc"));
        assert_eq!(v.audio_codec.as_deref(), Some("aac"));
        assert_eq!(v.duration_ms, Some(5410));
        assert_eq!(v.rotation, 90);
        assert_eq!(v.display_size(), Some((1080, 1920)));
        assert_eq!(v.bit_depth, Some(10));
        assert_eq!(v.frame_rate, Some(29.945));
        assert!(v.is_hdr());
        assert!(v.is_iso_media());
        assert_eq!(v.bit_rate, Some(10_234_567));
        assert_eq!(
            v.tags
                .get("com.apple.quicktime.location.iso6709")
                .map(String::as_str),
            Some("+25.0330+121.5654+010.000/")
        );
    }

    #[test]
    fn reads_old_rotate_tags_and_odd_values() {
        let j = r#"{"streams":[{"codec_type":"video","codec_name":"h264","width":640,"height":480,
            "pix_fmt":"yuv420p","avg_frame_rate":"0/0","r_frame_rate":"25/1","tags":{"rotate":"270"}},
            {"codec_type":"video","codec_name":"mjpeg","disposition":{"attached_pic":1}}],
            "format":{"format_name":"mov,mp4,m4a,3gp,3g2,mj2","duration":"N/A"}}"#;
        let v = parse(j.as_bytes()).unwrap();
        assert_eq!(v.rotation, 270);
        assert_eq!(v.frame_rate, Some(25.0));
        assert_eq!(v.duration_ms, None);
        assert_eq!(v.bit_depth, Some(8));
        assert!(!v.is_hdr());
        assert_eq!(v.audio_codec, None);
    }

    #[test]
    fn rotation_normalises() {
        for (r, want) in [
            (-90.0, 90),
            (90.0, 270),
            (180.0, 180),
            (-180.0, 180),
            (0.0, 0),
            (-270.0, 270),
        ] {
            let s = serde_json::json!({"side_data_list": [{"rotation": r}]});
            assert_eq!(rotation_of(&s), want, "{r}");
        }
    }

    #[test]
    fn audio_only_and_garbage() {
        let v = parse(br#"{"streams":[{"codec_type":"audio","codec_name":"aac"}],"format":{}}"#)
            .unwrap();
        assert!(!v.has_video());
        assert!(parse(b"not json").is_err());
    }
}
