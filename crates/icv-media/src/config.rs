//! Settings: where the tools are, how much of the machine they may use,
//! and the sizes and qualities of what is made.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::sniff::BrowserSupport;

/// The programs, by name (looked up on `PATH`) or path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolPaths {
    pub vips: PathBuf,
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    /// `nice`; `None` looks it up on `PATH`.
    pub nice: Option<PathBuf>,
}

impl Default for ToolPaths {
    fn default() -> Self {
        Self {
            vips: "vips".into(),
            ffmpeg: "ffmpeg".into(),
            ffprobe: "ffprobe".into(),
            nice: None,
        }
    }
}

/// The largest size of a still derivative: it fits inside `width` ×
/// `height` keeping its aspect ratio, and is never enlarged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoxSize {
    pub width: u32,
    pub height: u32,
}

impl BoxSize {
    pub const fn square(edge: u32) -> Self {
        Self {
            width: edge,
            height: edge,
        }
    }

    /// The size of a `w`×`h` image fitted inside this box (never larger
    /// than it was), at least 1×1.
    pub fn fit(&self, w: u32, h: u32) -> (u32, u32) {
        if w == 0 || h == 0 {
            return (w.max(1), h.max(1));
        }
        if w <= self.width && h <= self.height {
            return (w, h);
        }
        let sx = f64::from(self.width) / f64::from(w);
        let sy = f64::from(self.height) / f64::from(h);
        let s = sx.min(sy);
        let fw = (f64::from(w) * s).round().max(1.0);
        let fh = (f64::from(h) * s).round().max(1.0);
        (fw as u32, fh as u32)
    }
}

/// A still derivative's size and encoding (WebP).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StillSpec {
    pub size: BoxSize,
    /// WebP quality, 1–100.
    pub quality: u8,
}

/// The web version of a video: H.264 (High profile, 8-bit 4:2:0) with AAC
/// in MP4, `faststart` so playback can begin before the download ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoSpec {
    /// The shorter side is scaled down to at most this (1080 makes a 4K
    /// video 1920×1080).
    pub max_short_side: u32,
    /// x264 constant rate factor (lower is better and larger).
    pub crf: u8,
    /// x264 preset (`veryfast`, `faster`, `medium`, …).
    pub preset: String,
    /// Frame rate cap (slow-motion videos are recorded at up to 240).
    pub max_fps: u32,
    pub audio_kbps: u32,
}

impl Default for VideoSpec {
    fn default() -> Self {
        Self {
            max_short_side: 1080,
            crf: 23,
            preset: "veryfast".into(),
            max_fps: 60,
            audio_kbps: 128,
        }
    }
}

/// How the tools run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    /// Threads per tool run: libvips' concurrency and ffmpeg's `-threads`.
    /// Libraries inside them (libheif, libde265) may start their own.
    pub threads: u32,
    /// `nice` increment for every tool run; `None` runs at normal priority.
    pub nice: Option<i32>,
    /// Deadline of a probe (ffprobe, metadata).
    #[serde(with = "seconds")]
    pub probe_timeout: Duration,
    /// Deadline of a thumbnail or preview.
    #[serde(with = "seconds")]
    pub still_timeout: Duration,
    /// Deadline of a poster frame.
    #[serde(with = "seconds")]
    pub poster_timeout: Duration,
    /// Deadline of a web video: this much plus [`Self::video_timeout_factor`]
    /// times the video's length.
    #[serde(with = "seconds")]
    pub video_timeout: Duration,
    pub video_timeout_factor: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            threads: 2,
            nice: Some(10),
            probe_timeout: Duration::from_secs(30),
            still_timeout: Duration::from_secs(120),
            poster_timeout: Duration::from_secs(120),
            video_timeout: Duration::from_secs(300),
            video_timeout_factor: 20,
        }
    }
}

/// Durations in settings are whole seconds.
mod seconds {
    use std::time::Duration;

    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(d: &Duration, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_u64(d.as_secs())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
        u64::deserialize(d).map(Duration::from_secs)
    }
}

/// All settings of the media code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaConfig {
    pub tools: ToolPaths,
    pub limits: Limits,
    /// Grid thumbnails (Apple's own are about 480×360).
    pub thumb: StillSpec,
    /// Viewer stills and video posters (Apple's medium size is about
    /// 2048×1536).
    pub preview: StillSpec,
    pub video: VideoSpec,
    pub browser: BrowserSupport,
}

impl Default for MediaConfig {
    fn default() -> Self {
        Self {
            tools: ToolPaths::default(),
            limits: Limits::default(),
            thumb: StillSpec {
                size: BoxSize::square(480),
                quality: 75,
            },
            preview: StillSpec {
                size: BoxSize::square(2048),
                quality: 80,
            },
            video: VideoSpec::default(),
            browser: BrowserSupport::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_inside_the_box() {
        let b = BoxSize::square(480);
        assert_eq!(b.fit(4032, 3024), (480, 360));
        assert_eq!(b.fit(3024, 4032), (360, 480));
        assert_eq!(b.fit(300, 200), (300, 200));
        assert_eq!(b.fit(10000, 10), (480, 1));
        assert_eq!(b.fit(0, 5), (1, 5));
        assert_eq!(
            BoxSize {
                width: 1920,
                height: 1080
            }
            .fit(3840, 2160),
            (1920, 1080)
        );
    }

    #[test]
    fn config_reads_partial_json() {
        let c: MediaConfig = serde_json::from_str(
            r#"{"limits":{"threads":1,"still_timeout":9},"video":{"crf":20}}"#,
        )
        .unwrap();
        assert_eq!(c.limits.threads, 1);
        assert_eq!(c.limits.still_timeout, Duration::from_secs(9));
        assert_eq!(c.limits.nice, Some(10));
        assert_eq!(c.video.crf, 20);
        assert_eq!(c.video.max_short_side, 1080);
        assert_eq!(c.thumb.size, BoxSize::square(480));
    }
}
