//! The functions the engine's media queue calls.
//!
//! Each job takes absolute paths: an input file (an original or one of
//! Apple's renditions, from the backup folder or the cache) and an output
//! directory (one asset's directory in the cache, [`crate::CacheLayout`]).
//! It runs the tools with the configured limits, writes the result
//! atomically under a name that contains its content hash, and returns
//! what the catalog's `derivatives` row needs. The calls block; run them on
//! a worker thread (`spawn_blocking` in an async program).
//!
//! When a derivative is made again, the new file has a new name; the
//! engine removes the old file after the catalog points to the new one.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::caps::Capabilities;
use crate::config::{MediaConfig, StillSpec};
use crate::error::{Error, Result};
use crate::exec::Invocation;
use crate::ffmpeg::{
    self, PosterParams, WebVideoAction, decide_web_video, poster_time, progress_of,
};
use crate::ffprobe::{self, VideoInfo};
use crate::metadata::{MediaMetadata, read_metadata};
use crate::output::{Persisted, TempLink, TempOutput};
use crate::policy::Purpose;
use crate::sniff::{FileType, MediaClass, sniff_file};
use crate::vips;

/// A unit of work for the media queue, as stored in the catalog's
/// `jobs.payload` (JSON with an `op` field). [`MediaJob::kind`] is the
/// `jobs.kind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum MediaJob {
    /// Read the file's metadata ([`MediaProcessor::metadata`]).
    Metadata {
        input: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name_hint: Option<String>,
    },
    /// A thumbnail or preview of a still image.
    Still {
        input: PathBuf,
        output_dir: PathBuf,
        purpose: Purpose,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name_hint: Option<String>,
    },
    /// A poster frame of a video.
    Poster { input: PathBuf, output_dir: PathBuf },
    /// A grid thumbnail of a video (from a frame).
    VideoThumb { input: PathBuf, output_dir: PathBuf },
    /// A browser-playable version of a video (or a Live Photo's motion).
    /// `action` forces remuxing or transcoding instead of deciding from
    /// the probe.
    WebVideo {
        input: PathBuf,
        output_dir: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<WebVideoAction>,
    },
}

impl MediaJob {
    /// The `jobs.kind` word.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Metadata { .. } => "media.metadata",
            Self::Still { .. } => "media.still",
            Self::Poster { .. } => "media.poster",
            Self::VideoThumb { .. } => "media.video_thumb",
            Self::WebVideo { .. } => "media.web_video",
        }
    }
}

/// A file this crate made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Derivative {
    pub purpose: Purpose,
    /// Absolute path of the file.
    pub path: PathBuf,
    pub file_name: String,
    /// `webp`, `jpeg` or `mp4` (the catalog's `derivatives.format`).
    pub format: String,
    pub mime: String,
    pub width: u32,
    pub height: u32,
    pub size: u64,
    /// SHA-256 of the content, hex (the catalog's `content_hash`).
    pub content_hash: String,
    /// For a video.
    pub duration_ms: Option<i64>,
    /// What the input turned out to be.
    pub source_type: FileType,
    /// For a web video: whether it was remuxed or transcoded.
    pub action: Option<WebVideoAction>,
    /// Whether HDR video was tone-mapped to SDR.
    pub tonemapped: bool,
    /// Time the tools ran.
    pub elapsed: Duration,
    /// The largest peak memory of the tool runs (Linux).
    pub peak_rss: Option<u64>,
}

/// What a job produced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "result")]
pub enum JobOutput {
    Metadata(Box<MediaMetadata>),
    Derivative(Box<Derivative>),
    /// The input itself is fine for browsers; nothing was written.
    UseSource,
}

/// A file's type, size and what browsers can do with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Probe {
    pub file_type: FileType,
    pub class: MediaClass,
    /// Displayed size.
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub orientation: Option<u16>,
    pub duration_ms: Option<i64>,
    pub video: Option<VideoInfo>,
    /// A still that browsers show as it is.
    pub browser_displayable: bool,
    /// For a video, what it takes to play it in a browser (`None` when it
    /// could not be probed).
    pub web_video: Option<WebVideoAction>,
}

/// Runs media jobs with one configuration and the capabilities found at
/// startup. Cheap to share between worker threads (`&self` only).
#[derive(Debug, Clone)]
pub struct MediaProcessor {
    config: MediaConfig,
    caps: Capabilities,
}

struct Run {
    elapsed: Duration,
    peak_rss: Option<u64>,
}

impl Run {
    fn new() -> Self {
        Self {
            elapsed: Duration::ZERO,
            peak_rss: None,
        }
    }

    fn add(&mut self, f: &crate::exec::Finished) {
        self.elapsed += f.elapsed;
        self.peak_rss = self.peak_rss.max(f.peak_rss);
    }
}

impl MediaProcessor {
    pub fn new(config: MediaConfig, caps: Capabilities) -> Self {
        Self { config, caps }
    }

    /// Detects the tools ([`Capabilities::detect`]) and builds a processor.
    pub fn detect(config: MediaConfig) -> Self {
        let caps = Capabilities::detect(&config.tools);
        Self { config, caps }
    }

    pub fn config(&self) -> &MediaConfig {
        &self.config
    }

    pub fn capabilities(&self) -> &Capabilities {
        &self.caps
    }

    /// Runs a job. `progress` gets fractions from 0 to 1 during long work
    /// (web video); use it to report progress and renew the job's lease.
    pub fn run(&self, job: &MediaJob, progress: &mut dyn FnMut(f64)) -> Result<JobOutput> {
        Ok(match job {
            MediaJob::Metadata { input, name_hint } => {
                JobOutput::Metadata(Box::new(self.metadata(input, name_hint.as_deref())?))
            }
            MediaJob::Still {
                input,
                output_dir,
                purpose,
                name_hint,
            } => JobOutput::Derivative(Box::new(self.still(
                input,
                output_dir,
                *purpose,
                name_hint.as_deref(),
            )?)),
            MediaJob::Poster { input, output_dir } => {
                JobOutput::Derivative(Box::new(self.poster(input, output_dir)?))
            }
            MediaJob::VideoThumb { input, output_dir } => {
                JobOutput::Derivative(Box::new(self.video_thumb(input, output_dir)?))
            }
            MediaJob::WebVideo {
                input,
                output_dir,
                action,
            } => match self.web_video(input, output_dir, *action, progress)? {
                Some(d) => JobOutput::Derivative(Box::new(d)),
                None => JobOutput::UseSource,
            },
        })
    }

    fn nice(&self) -> Option<(PathBuf, i32)> {
        Some((self.caps.nice.clone()?, self.config.limits.nice?))
    }

    fn threads(&self) -> u32 {
        self.config.limits.threads.max(1)
    }

    fn exec(&self, inv: Invocation, timeout: Duration, run: &mut Run) -> Result<()> {
        let inv = inv.timeout(timeout).nice(self.nice());
        let done = inv.run()?;
        run.add(&done);
        inv.check(done).map(|_| ())
    }

    /// The file's metadata: pure Rust for EXIF and QuickTime metadata,
    /// ffprobe for a video's streams when it is available.
    pub fn metadata(&self, input: &Path, name_hint: Option<&str>) -> Result<MediaMetadata> {
        self.metadata_and_video(input, name_hint).map(|(m, _)| m)
    }

    fn metadata_and_video(
        &self,
        input: &Path,
        name_hint: Option<&str>,
    ) -> Result<(MediaMetadata, Option<VideoInfo>)> {
        check_input(input)?;
        let t = sniff_file(input, name_hint)?;
        let mut m = read_metadata(input, t)?;
        let mut video = None;
        if t.is_video() {
            match self.probe_video(input) {
                Ok(v) => {
                    m.merge_video_probe(&v);
                    video = Some(v);
                }
                Err(e) => {
                    m.extra.insert(
                        "video_probe_error".into(),
                        serde_json::Value::from(e.to_string()),
                    );
                }
            }
        }
        Ok((m, video))
    }

    /// ffprobe's view of a video.
    pub fn probe_video(&self, input: &Path) -> Result<VideoInfo> {
        check_input(input)?;
        let program = self.caps.require_ffprobe()?;
        let inv = ffprobe::probe_invocation(program, input, self.config.limits.probe_timeout)
            .nice(self.nice());
        ffprobe::parse(&inv.run_ok()?.stdout)
    }

    /// Type, size, orientation and length, and whether browsers can take
    /// the file as it is.
    pub fn probe(&self, input: &Path, name_hint: Option<&str>) -> Result<Probe> {
        let (m, video) = self.metadata_and_video(input, name_hint)?;
        let t = m.file_type.unwrap_or(FileType::Unknown);
        let web_video = video
            .as_ref()
            .map(|v| decide_web_video(v, &self.config.browser));
        Ok(Probe {
            file_type: t,
            class: t.class(),
            width: m.width,
            height: m.height,
            orientation: m.orientation,
            duration_ms: m.duration_ms,
            browser_displayable: t.browser_displayable(&self.config.browser),
            video,
            web_video,
        })
    }

    /// A WebP thumbnail or preview of a still image.
    pub fn still(
        &self,
        input: &Path,
        output_dir: &Path,
        purpose: Purpose,
        name_hint: Option<&str>,
    ) -> Result<Derivative> {
        check_input(input)?;
        let spec = match purpose {
            Purpose::Thumb => self.config.thumb,
            Purpose::Preview | Purpose::Poster => self.config.preview,
            Purpose::Video => {
                return Err(Error::Invalid("a still cannot be a video".into()));
            }
        };
        let t = sniff_file(input, name_hint)?;
        let v = self.caps.require_still(t)?;
        let mut run = Run::new();
        let out = TempOutput::new(output_dir, purpose.as_str(), "webp")?;
        let link = if vips::needs_link(input) {
            Some(TempLink::new(output_dir, input)?)
        } else {
            None
        };
        let input = link.as_ref().map_or(input, |l| l.path());
        let timeout = self.config.limits.still_timeout;
        if t.class() == MediaClass::Raw {
            // `vips thumbnail` would pick the TIFF loader for TIFF-based
            // RAW files and get an embedded preview; load with the RAW
            // loader into a temporary image first.
            let loader = v.raw_loader().unwrap_or("dcrawload");
            let tmp = TempOutput::new(output_dir, "raw", "v")?;
            self.exec(
                Invocation::new("vips", &v.program)
                    .env("VIPS_CONCURRENCY", self.threads().to_string())
                    .arg(loader)
                    .arg(vips::input_arg(input))
                    .arg(tmp.path()),
                timeout,
                &mut run,
            )?;
            self.exec(
                vips::thumbnail_invocation(v, self.threads(), tmp.path(), out.path(), &spec),
                timeout,
                &mut run,
            )?;
        } else {
            self.exec(
                vips::thumbnail_invocation(v, self.threads(), input, out.path(), &spec),
                timeout,
                &mut run,
            )?;
        }
        let saved = out.persist()?;
        image_derivative(purpose, saved, "webp", t, run)
    }

    /// A JPEG poster frame of a video, fitted into the preview size.
    pub fn poster(&self, input: &Path, output_dir: &Path) -> Result<Derivative> {
        self.frame(input, output_dir, Purpose::Poster, &self.config.preview)
    }

    /// A grid thumbnail of a video: a frame, made into a WebP like a
    /// photo's thumbnail (a JPEG straight from ffmpeg without libvips).
    pub fn video_thumb(&self, input: &Path, output_dir: &Path) -> Result<Derivative> {
        let Ok(v) = self.caps.require_still(FileType::Jpeg) else {
            return self.frame(input, output_dir, Purpose::Thumb, &self.config.thumb);
        };
        check_input(input)?;
        let info = self.probe_video(input)?;
        let mut run = Run::new();
        let frame = self.write_frame(input, output_dir, &info, &self.config.preview, &mut run)?;
        let out = TempOutput::new(output_dir, Purpose::Thumb.as_str(), "webp")?;
        self.exec(
            vips::thumbnail_invocation(
                v,
                self.threads(),
                frame.path(),
                out.path(),
                &self.config.thumb,
            ),
            self.config.limits.still_timeout,
            &mut run,
        )?;
        drop(frame);
        let saved = out.persist()?;
        image_derivative(Purpose::Thumb, saved, "webp", sniff_file(input, None)?, run)
    }

    fn frame(
        &self,
        input: &Path,
        output_dir: &Path,
        purpose: Purpose,
        spec: &StillSpec,
    ) -> Result<Derivative> {
        check_input(input)?;
        let info = self.probe_video(input)?;
        let mut run = Run::new();
        let frame = self.write_frame(input, output_dir, &info, spec, &mut run)?;
        let saved = frame.persist()?;
        let mut d = image_derivative(purpose, saved, "jpeg", sniff_file(input, None)?, run)?;
        d.tonemapped = info.is_hdr() && self.caps.ffmpeg.as_ref().is_some_and(|f| f.can_tonemap());
        d.duration_ms = info.duration_ms;
        Ok(d)
    }

    /// Writes a JPEG frame of the video into a temporary file of
    /// `output_dir`, named for its purpose.
    fn write_frame(
        &self,
        input: &Path,
        output_dir: &Path,
        info: &VideoInfo,
        spec: &StillSpec,
        run: &mut Run,
    ) -> Result<TempOutput> {
        let ff = self
            .caps
            .require_video_decoder(info.video_codec.as_deref())?;
        if !info.has_video() {
            return Err(Error::UnsupportedFile(
                "the file has no video stream".into(),
            ));
        }
        let out = TempOutput::new(output_dir, Purpose::Poster.as_str(), "jpg")?;
        let params = PosterParams {
            size: spec.size,
            tonemap: info.is_hdr() && ff.can_tonemap(),
            at: poster_time(info.duration_ms),
        };
        self.exec(
            ffmpeg::poster_invocation(ff, self.threads(), info, input, out.path(), &params),
            self.config.limits.poster_timeout,
            run,
        )?;
        Ok(out)
    }

    /// A browser-playable MP4 of a video, or `None` when the file plays as
    /// it is. HDR is tone-mapped to SDR when ffmpeg can.
    pub fn web_video(
        &self,
        input: &Path,
        output_dir: &Path,
        action: Option<WebVideoAction>,
        progress: &mut dyn FnMut(f64),
    ) -> Result<Option<Derivative>> {
        check_input(input)?;
        let info = self.probe_video(input)?;
        if !info.has_video() {
            return Err(Error::UnsupportedFile(
                "the file has no video stream".into(),
            ));
        }
        let action = action.unwrap_or_else(|| decide_web_video(&info, &self.config.browser));
        let ff = match action {
            WebVideoAction::UseSource => return Ok(None),
            WebVideoAction::Remux => self.caps.require_ffmpeg()?,
            WebVideoAction::Transcode => {
                self.caps
                    .require_video_decoder(info.video_codec.as_deref())?;
                self.caps.require_web_video_encoders()?
            }
        };
        let limits = &self.config.limits;
        let length_s = u64::try_from(info.duration_ms.unwrap_or(0) / 1000 + 1).unwrap_or(1);
        let timeout = limits.video_timeout
            + Duration::from_secs(length_s.saturating_mul(u64::from(limits.video_timeout_factor)));
        let out = TempOutput::new(output_dir, Purpose::Video.as_str(), "mp4")?;
        let tonemap = action == WebVideoAction::Transcode && info.is_hdr() && ff.can_tonemap();
        let inv = match action {
            WebVideoAction::Remux => ffmpeg::remux_invocation(ff, &info, input, out.path()),
            _ => ffmpeg::web_video_invocation(
                ff,
                self.threads(),
                &info,
                input,
                out.path(),
                &self.config.video,
                tonemap,
            ),
        }
        .timeout(timeout)
        .nice(self.nice());
        let mut run = Run::new();
        let duration = info.duration_ms;
        let done = inv.run_with_lines(&mut |line| {
            if let Some(f) = progress_of(line, duration) {
                progress(f);
            }
        })?;
        run.add(&done);
        inv.check(done)?;
        let saved = out.persist()?;
        let made = self.probe_video(&saved.path)?;
        let (width, height) = made.display_size().unwrap_or((0, 0));
        Ok(Some(Derivative {
            purpose: Purpose::Video,
            path: saved.path,
            file_name: saved.file_name,
            format: "mp4".into(),
            mime: "video/mp4".into(),
            width,
            height,
            size: saved.size,
            content_hash: saved.sha256,
            duration_ms: made.duration_ms,
            source_type: sniff_file(input, None)?,
            action: Some(action),
            tonemapped: tonemap,
            elapsed: run.elapsed,
            peak_rss: run.peak_rss,
        }))
    }
}

fn check_input(input: &Path) -> Result<()> {
    if !input.is_absolute() {
        return Err(Error::Invalid(format!(
            "input {} is not absolute",
            input.display()
        )));
    }
    let meta = std::fs::metadata(input).map_err(|e| Error::io(input, e))?;
    if !meta.is_file() {
        return Err(Error::Invalid(format!(
            "input {} is not a file",
            input.display()
        )));
    }
    Ok(())
}

fn image_derivative(
    purpose: Purpose,
    saved: Persisted,
    format: &str,
    source_type: FileType,
    run: Run,
) -> Result<Derivative> {
    let size = imagesize::size(&saved.path).map_err(|e| Error::BadOutput {
        tool: "output".into(),
        detail: format!("cannot read the size of {}: {e}", saved.file_name),
    })?;
    Ok(Derivative {
        purpose,
        file_name: saved.file_name,
        format: format.into(),
        mime: if format == "webp" {
            "image/webp"
        } else {
            "image/jpeg"
        }
        .into(),
        width: u32::try_from(size.width).unwrap_or(0),
        height: u32::try_from(size.height).unwrap_or(0),
        size: saved.size,
        content_hash: saved.sha256,
        path: saved.path,
        duration_ms: None,
        source_type,
        action: None,
        tonemapped: false,
        elapsed: run.elapsed,
        peak_rss: run.peak_rss,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_round_trip_as_json() {
        let j = MediaJob::Still {
            input: "/icloud/a.heic".into(),
            output_dir: "/cache/derivatives/1/001/1".into(),
            purpose: Purpose::Thumb,
            name_hint: None,
        };
        let s = serde_json::to_string(&j).unwrap();
        assert_eq!(
            s,
            r#"{"op":"still","input":"/icloud/a.heic","output_dir":"/cache/derivatives/1/001/1","purpose":"thumb"}"#
        );
        assert_eq!(serde_json::from_str::<MediaJob>(&s).unwrap(), j);
        assert_eq!(j.kind(), "media.still");
        let w: MediaJob = serde_json::from_str(
            r#"{"op":"web_video","input":"/a.mov","output_dir":"/c","action":"remux"}"#,
        )
        .unwrap();
        assert_eq!(w.kind(), "media.web_video");
    }

    #[test]
    fn without_tools_jobs_fail_clearly() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("a.jpg");
        std::fs::write(&input, [0xFF, 0xD8, 0xFF, 0xE0, 0, 0]).unwrap();
        let p = MediaProcessor::new(MediaConfig::default(), Capabilities::default());
        let err = p
            .still(&input, &dir.path().join("out"), Purpose::Thumb, None)
            .unwrap_err();
        assert!(matches!(err, Error::Unsupported { .. }), "{err}");
        let err = p.poster(&input, dir.path()).unwrap_err();
        assert!(err.to_string().contains("ffprobe"), "{err}");
        let err = p
            .still(Path::new("rel.jpg"), dir.path(), Purpose::Thumb, None)
            .unwrap_err();
        assert!(matches!(err, Error::Invalid(_)), "{err}");
        // Nothing was left behind.
        assert!(
            !dir.path().join("out").exists()
                || std::fs::read_dir(dir.path().join("out")).unwrap().count() == 0
        );
        // Metadata needs no tools.
        let m = p.metadata(&input, None).unwrap();
        assert_eq!(m.file_type, Some(FileType::Jpeg));
    }
}
