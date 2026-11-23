//! What the installed tools can do.
//!
//! [`Capabilities::detect`] runs once at startup: it asks libvips for its
//! version and operations, decodes a tiny HEIC to make sure HEVC decoding
//! really works (libvips can have a HEIF loader whose HEVC plugin is
//! missing), and asks ffmpeg for its build, decoders, encoders and filters.
//! It never fails; what is missing is recorded with the reason, and the
//! `require_*` methods turn that into an [`Error::Unsupported`] that says
//! what is needed. So a service without HEIF support still makes
//! thumbnails of JPEGs and fails HEIC jobs with a clear message.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::config::ToolPaths;
use crate::error::{Error, Result};
use crate::exec::{Invocation, last_lines};
use crate::sniff::FileType;

/// A tiny synthetic HEIC (16×16, one colour), used to check that HEVC
/// decoding works.
const PROBE_HEIC: &[u8] = include_bytes!("../assets/probe.heic");

const DETECT_TIMEOUT: Duration = Duration::from_secs(20);

/// A `major.minor.patch` version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// Reads the first `a.b[.c]` in `text`.
    pub fn find_in(text: &str) -> Option<Self> {
        let start = text.find(|c: char| c.is_ascii_digit())?;
        let rest = &text[start..];
        let end = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        let mut parts = rest[..end].split('.').filter(|p| !p.is_empty());
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
        Some(Self(major, minor, patch))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// libvips, as found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VipsCaps {
    pub program: PathBuf,
    pub version: Version,
    /// Operation nicknames from `vips -l` (`heifload`, `webpsave`, …).
    pub operations: BTreeSet<String>,
    /// Whether decoding the probe HEIC worked; `None` without a HEIF
    /// loader.
    pub heic_decodes: Option<bool>,
}

impl VipsCaps {
    pub fn has(&self, op: &str) -> bool {
        self.operations.contains(op)
    }

    /// libvips 8.15 replaced the `strip` save option with `keep`.
    pub fn has_keep_option(&self) -> bool {
        self.version >= Version(8, 15, 0)
    }

    /// The loader used for camera RAW files, if any: libraw
    /// (`dcrawload`, libvips 8.17 and later) or ImageMagick (`magickload`).
    pub fn raw_loader(&self) -> Option<&'static str> {
        if self.has("dcrawload") {
            Some("dcrawload")
        } else if self.has("magickload") {
            Some("magickload")
        } else {
            None
        }
    }
}

/// ffmpeg (and ffprobe), as found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FfmpegCaps {
    pub program: PathBuf,
    /// The version as printed (`8.1.3`, `7.1.2-0+deb13u1`, `N-12345-g…`).
    pub version: String,
    /// The `configuration:` line of `ffmpeg -version`.
    pub configuration: String,
    pub decoders: BTreeSet<String>,
    pub encoders: BTreeSet<String>,
    pub filters: BTreeSet<String>,
}

impl FfmpegCaps {
    /// The licence the build is under, from its configuration: `GPL-3.0`,
    /// `GPL-2.0`, `LGPL-3.0` or `LGPL-2.1` (all "or later"), with
    /// `+nonfree` when it may not be redistributed at all.
    pub fn licence(&self) -> String {
        let has = |flag: &str| self.configuration.split_whitespace().any(|w| w == flag);
        let base = match (has("--enable-gpl"), has("--enable-version3")) {
            (true, true) => "GPL-3.0-or-later",
            (true, false) => "GPL-2.0-or-later",
            (false, true) => "LGPL-3.0-or-later",
            (false, false) => "LGPL-2.1-or-later",
        };
        if has("--enable-nonfree") {
            format!("{base}+nonfree")
        } else {
            base.to_string()
        }
    }

    /// Whether HDR video can be tone-mapped to SDR (zscale and tonemap).
    pub fn can_tonemap(&self) -> bool {
        self.filters.contains("zscale") && self.filters.contains("tonemap")
    }
}

/// Everything found at startup.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub vips: Option<VipsCaps>,
    pub ffmpeg: Option<FfmpegCaps>,
    /// ffprobe's program, if it runs.
    pub ffprobe: Option<PathBuf>,
    /// `nice`, to run the tools at a lower priority.
    pub nice: Option<PathBuf>,
    /// What is missing or broken, and why, in words for a log.
    pub problems: Vec<String>,
}

impl Capabilities {
    /// Finds out what the tools can do. Takes a second or two (it runs
    /// each tool a few times).
    pub fn detect(paths: &ToolPaths) -> Self {
        let mut caps = Self::default();
        match detect_vips(&paths.vips) {
            Ok(v) => {
                if v.heic_decodes == Some(false) {
                    caps.problems.push(
                        "HEIC: libvips has a HEIF loader but cannot decode HEVC \
                         (is libheif's HEVC decoder plugin installed?)"
                            .into(),
                    );
                } else if v.heic_decodes.is_none() {
                    caps.problems
                        .push("HEIC: libvips was built without HEIF support (no heifload)".into());
                }
                if !v.has("webpsave") {
                    caps.problems
                        .push("WebP: libvips was built without WebP support (no webpsave)".into());
                }
                if v.raw_loader().is_none() {
                    caps.problems.push(
                        "RAW: libvips has neither libraw (dcrawload) nor ImageMagick (magickload)"
                            .into(),
                    );
                }
                caps.vips = Some(v);
            }
            Err(e) => caps.problems.push(format!("libvips: {e}")),
        }
        match detect_ffmpeg(&paths.ffmpeg) {
            Ok(f) => {
                for (what, ok) in [
                    ("H.264 encoder libx264", f.encoders.contains("libx264")),
                    ("AAC encoder", f.encoders.contains("aac")),
                    ("HEVC decoder", f.decoders.contains("hevc")),
                    ("tone mapping (zscale, tonemap)", f.can_tonemap()),
                ] {
                    if !ok {
                        caps.problems.push(format!("ffmpeg: no {what}"));
                    }
                }
                caps.ffmpeg = Some(f);
            }
            Err(e) => caps.problems.push(format!("ffmpeg: {e}")),
        }
        match Invocation::new("ffprobe", &paths.ffprobe)
            .args(["-hide_banner", "-version"])
            .timeout(DETECT_TIMEOUT)
            .run_ok()
        {
            Ok(_) => caps.ffprobe = Some(paths.ffprobe.clone()),
            Err(e) => caps.problems.push(format!("ffprobe: {e}")),
        }
        caps.nice = match &paths.nice {
            Some(p) => Some(p.clone()),
            None => find_in_path("nice"),
        };
        caps
    }

    /// One line per tool and per problem, for the startup log.
    pub fn summary(&self) -> Vec<String> {
        let mut lines = Vec::new();
        match &self.vips {
            Some(v) => lines.push(format!(
                "libvips {} (HEIC {}, WebP {}, RAW {})",
                v.version,
                yes_no(v.heic_decodes == Some(true)),
                yes_no(v.has("webpsave")),
                v.raw_loader().unwrap_or("no"),
            )),
            None => lines.push("libvips: not available".into()),
        }
        match &self.ffmpeg {
            Some(f) => lines.push(format!(
                "ffmpeg {} ({}; libx264 {}, HEVC decoding {}, tone mapping {})",
                f.version,
                f.licence(),
                yes_no(f.encoders.contains("libx264")),
                yes_no(f.decoders.contains("hevc")),
                yes_no(f.can_tonemap()),
            )),
            None => lines.push("ffmpeg: not available".into()),
        }
        lines.push(format!("ffprobe: {}", yes_no(self.ffprobe.is_some())));
        lines.extend(self.problems.iter().map(|p| format!("problem: {p}")));
        lines
    }

    /// libvips, or why there is none.
    pub fn require_vips(&self) -> Result<&VipsCaps> {
        self.vips.as_ref().ok_or_else(|| {
            Error::unsupported("image processing", "libvips (vips) is not available")
        })
    }

    /// ffmpeg, or why there is none.
    pub fn require_ffmpeg(&self) -> Result<&FfmpegCaps> {
        self.ffmpeg
            .as_ref()
            .ok_or_else(|| Error::unsupported("video processing", "ffmpeg is not available"))
    }

    /// ffprobe's program, or why there is none.
    pub fn require_ffprobe(&self) -> Result<&Path> {
        self.ffprobe
            .as_deref()
            .ok_or_else(|| Error::unsupported("video probing", "ffprobe is not available"))
    }

    /// Checks that libvips can decode a still of type `t` and write WebP.
    pub fn require_still(&self, t: FileType) -> Result<&VipsCaps> {
        let v = self.require_vips()?;
        let need = |op: &str, what: &str| -> Result<()> {
            if v.has(op) {
                Ok(())
            } else {
                Err(Error::unsupported(
                    format!("{what} decoding"),
                    format!("libvips {} has no {op}", v.version),
                ))
            }
        };
        match t {
            FileType::Jpeg => need("jpegload", "JPEG")?,
            FileType::Png => need("pngload", "PNG")?,
            FileType::Gif => need("gifload", "GIF")?,
            FileType::Webp => need("webpload", "WebP")?,
            FileType::Tiff => need("tiffload", "TIFF")?,
            FileType::Heic | FileType::Heif | FileType::Avif => {
                need("heifload", "HEIF")?;
                if t == FileType::Heic && v.heic_decodes != Some(true) {
                    return Err(Error::unsupported(
                        "HEIC decoding",
                        "libvips has a HEIF loader but it cannot decode HEVC \
                         (libheif's HEVC decoder plugin is missing)",
                    ));
                }
            }
            t if t.class() == crate::sniff::MediaClass::Raw => {
                if v.raw_loader().is_none() {
                    return Err(Error::unsupported(
                        format!("{} decoding", t.as_str().to_uppercase()),
                        format!(
                            "libvips {} has no RAW loader (dcrawload or magickload)",
                            v.version
                        ),
                    ));
                }
            }
            other => {
                return Err(Error::UnsupportedFile(format!(
                    "{} is not a still image",
                    other.as_str()
                )));
            }
        }
        if !v.has("webpsave") {
            return Err(Error::unsupported(
                "WebP encoding",
                format!("libvips {} has no webpsave", v.version),
            ));
        }
        Ok(v)
    }

    /// Checks that ffmpeg can decode video coded with `codec` (an ffprobe
    /// codec name; `None` when unknown, then only ffmpeg is required).
    pub fn require_video_decoder(&self, codec: Option<&str>) -> Result<&FfmpegCaps> {
        let f = self.require_ffmpeg()?;
        if let Some(c) = codec
            && !f.decoders.contains(c)
        {
            return Err(Error::unsupported(
                format!("{c} decoding"),
                format!("ffmpeg {} has no {c} decoder", f.version),
            ));
        }
        Ok(f)
    }

    /// Checks that ffmpeg can make the web video (H.264 and AAC).
    pub fn require_web_video_encoders(&self) -> Result<&FfmpegCaps> {
        let f = self.require_ffmpeg()?;
        for (enc, what) in [("libx264", "H.264 encoding"), ("aac", "AAC encoding")] {
            if !f.encoders.contains(enc) {
                return Err(Error::unsupported(
                    what,
                    format!("ffmpeg {} has no {enc} encoder", f.version),
                ));
            }
        }
        Ok(f)
    }
}

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

fn detect_vips(program: &Path) -> Result<VipsCaps> {
    let out = Invocation::new("vips", program)
        .arg("--version")
        .timeout(DETECT_TIMEOUT)
        .run_ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let version = Version::find_in(&text).ok_or_else(|| Error::BadOutput {
        tool: "vips".into(),
        detail: format!("no version in {:?}", text.trim()),
    })?;
    let list = Invocation::new("vips", program)
        .arg("-l")
        .timeout(DETECT_TIMEOUT)
        .stdout_limit(4 << 20)
        .run_ok()?;
    let operations = parse_vips_operations(&String::from_utf8_lossy(&list.stdout));
    let heic_decodes = if operations.contains("heifload") {
        Some(probe_heic(program).is_ok())
    } else {
        None
    };
    Ok(VipsCaps {
        program: program.to_path_buf(),
        version,
        operations,
        heic_decodes,
    })
}

/// Decodes the probe HEIC with `vips avg` (which reads every pixel).
fn probe_heic(program: &Path) -> Result<()> {
    let dir = std::env::temp_dir();
    let path = dir.join(format!("icv-probe-{}.heic", crate::output::random_suffix()));
    std::fs::write(&path, PROBE_HEIC).map_err(|e| Error::io(&path, e))?;
    let result = Invocation::new("vips", program)
        .arg("avg")
        .arg(&path)
        .timeout(DETECT_TIMEOUT)
        .run_ok();
    let _ = std::fs::remove_file(&path);
    result.map(|_| ())
}

/// The nicknames in `vips -l`: the first parenthesised word of each line.
pub(crate) fn parse_vips_operations(list: &str) -> BTreeSet<String> {
    list.lines()
        .filter_map(|line| {
            let open = line.find('(')?;
            let close = open + line[open..].find(')')?;
            let name = &line[open + 1..close];
            (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
                .then(|| name.to_string())
        })
        .collect()
}

fn detect_ffmpeg(program: &Path) -> Result<FfmpegCaps> {
    let run = |args: &[&str]| -> Result<String> {
        let out = Invocation::new("ffmpeg", program)
            .arg("-hide_banner")
            .args(args)
            .timeout(DETECT_TIMEOUT)
            .stdout_limit(4 << 20)
            .run_ok()?;
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let version_text = run(&["-version"])?;
    let (version, configuration) =
        parse_ffmpeg_version(&version_text).ok_or_else(|| Error::BadOutput {
            tool: "ffmpeg".into(),
            detail: format!("no version in {:?}", last_lines(&version_text, 2)),
        })?;
    Ok(FfmpegCaps {
        program: program.to_path_buf(),
        version,
        configuration,
        decoders: parse_ffmpeg_codecs(&run(&["-decoders"])?),
        encoders: parse_ffmpeg_codecs(&run(&["-encoders"])?),
        filters: parse_ffmpeg_filters(&run(&["-filters"])?),
    })
}

/// The version word and the `configuration:` line of `ffmpeg -version`.
pub(crate) fn parse_ffmpeg_version(text: &str) -> Option<(String, String)> {
    let version = text
        .lines()
        .find_map(|l| l.strip_prefix("ffmpeg version "))?
        .split_whitespace()
        .next()?
        .to_string();
    let configuration = text
        .lines()
        .find_map(|l| l.strip_prefix("configuration:"))
        .unwrap_or("")
        .trim()
        .to_string();
    Some((version, configuration))
}

/// The names in `ffmpeg -decoders` or `-encoders`: the second word of each
/// line after the `------` separator.
pub(crate) fn parse_ffmpeg_codecs(text: &str) -> BTreeSet<String> {
    text.lines()
        .skip_while(|l| !l.trim_start().starts_with("------"))
        .skip(1)
        .filter_map(|l| l.split_whitespace().nth(1).map(str::to_string))
        .collect()
}

/// The names in `ffmpeg -filters`: lines whose third word is `X->Y`.
pub(crate) fn parse_ffmpeg_filters(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter_map(|l| {
            let words: Vec<&str> = l.split_whitespace().collect();
            (words.len() >= 3 && words[2].contains("->")).then(|| words[1].to_string())
        })
        .collect()
}

/// The first executable called `name` on `PATH`.
pub(crate) fn find_in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIPS_L: &str = "\
  VipsOperation (operation), operations
    VipsForeignLoadJpegFile (jpegload), load jpeg from file (.jpg, .jpeg, .jpe, .jfif), priority=50, is_a, get_flags, header, load
          VipsForeignLoadHeifFile (heifload), load a HEIF image (.heic, .heif, .avif), priority=0, is_a, get_flags, header, load
          VipsForeignSaveWebpFile (webpsave), save as WebP, nocache (.webp), priority=0, rgb alpha
    VipsThumbnailFile (thumbnail), generate thumbnail from file
";

    const FFMPEG_VERSION: &str = "\
ffmpeg version 8.1.3 Copyright (c) 2000-2026 the FFmpeg developers
built with gcc 15.2.0 (Alpine 15.2.0)
configuration: --prefix=/usr --enable-gpl --enable-libx264 --enable-version3 --enable-libzimg
libavutil      60. 26.103 / 60. 26.103
";

    const DECODERS: &str = "\
Decoders:
 V..... = Video
 .....D = Supports direct rendering method 1
 ------
 VFS..D h264                 H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10
 VFS..D hevc                 HEVC (High Efficiency Video Coding)
 A....D aac                  AAC (Advanced Audio Coding)
";

    // Two flag columns (ffmpeg 8) and three (older).
    const FILTERS: &str = "\
Filters:
  T.. = Timeline support
  A = Audio input/output
  | = Source or sink filter
  ------
 .S tonemap           V->V       Conversion to/from different dynamic ranges.
 .S zscale            V->V       Apply resizing, colorspace and bit depth conversion.
 T.C scale             V->V       Scale the input video size.
 ... buffer            |->V       Buffer video frames.
";

    #[test]
    fn parses_versions() {
        assert_eq!(Version::find_in("vips-8.18.2\n"), Some(Version(8, 18, 2)));
        assert_eq!(
            Version::find_in("vips-8.16.1-Tue Jan 1"),
            Some(Version(8, 16, 1))
        );
        assert_eq!(Version::find_in("vips-8.14"), Some(Version(8, 14, 0)));
        assert_eq!(Version::find_in("none"), None);
        assert!(Version(8, 15, 0) > Version(8, 14, 9));
    }

    #[test]
    fn parses_vips_operations() {
        let ops = parse_vips_operations(VIPS_L);
        for op in ["jpegload", "heifload", "webpsave", "thumbnail", "operation"] {
            assert!(ops.contains(op), "{op}");
        }
        assert!(!ops.contains("dcrawload"));
        let v = VipsCaps {
            program: "vips".into(),
            version: Version(8, 16, 1),
            operations: ops,
            heic_decodes: Some(true),
        };
        assert!(v.has_keep_option());
        assert_eq!(v.raw_loader(), None);
    }

    #[test]
    fn parses_ffmpeg() {
        let (v, conf) = parse_ffmpeg_version(FFMPEG_VERSION).unwrap();
        assert_eq!(v, "8.1.3");
        assert!(conf.contains("--enable-gpl"));
        let dec = parse_ffmpeg_codecs(DECODERS);
        assert_eq!(
            dec.iter().map(String::as_str).collect::<Vec<_>>(),
            ["aac", "h264", "hevc"]
        );
        let filters = parse_ffmpeg_filters(FILTERS);
        assert!(filters.contains("tonemap") && filters.contains("zscale"));
        assert!(filters.contains("scale") && filters.contains("buffer"));
        let caps = FfmpegCaps {
            program: "ffmpeg".into(),
            version: v,
            configuration: conf,
            decoders: dec,
            encoders: BTreeSet::new(),
            filters,
        };
        assert_eq!(caps.licence(), "GPL-3.0-or-later");
        assert!(caps.can_tonemap());
    }

    #[test]
    fn licence_of_builds() {
        let with = |conf: &str| FfmpegCaps {
            program: "ffmpeg".into(),
            version: "7".into(),
            configuration: conf.into(),
            decoders: BTreeSet::new(),
            encoders: BTreeSet::new(),
            filters: BTreeSet::new(),
        };
        assert_eq!(with("--enable-gpl").licence(), "GPL-2.0-or-later");
        assert_eq!(with("--enable-shared").licence(), "LGPL-2.1-or-later");
        assert_eq!(
            with("--enable-gpl --enable-nonfree").licence(),
            "GPL-2.0-or-later+nonfree"
        );
    }

    #[test]
    fn missing_tools_are_reported_not_fatal() {
        let paths = ToolPaths {
            vips: "/nonexistent/vips".into(),
            ffmpeg: "/nonexistent/ffmpeg".into(),
            ffprobe: "/nonexistent/ffprobe".into(),
            nice: None,
        };
        let caps = Capabilities::detect(&paths);
        assert!(caps.vips.is_none() && caps.ffmpeg.is_none() && caps.ffprobe.is_none());
        assert_eq!(caps.problems.len(), 3, "{:?}", caps.problems);
        let err = caps.require_still(FileType::Jpeg).unwrap_err();
        assert!(err.to_string().contains("libvips"), "{err}");
        let err = caps.require_web_video_encoders().unwrap_err();
        assert!(err.to_string().contains("ffmpeg"), "{err}");
        assert!(caps.summary().iter().any(|l| l == "libvips: not available"));
    }

    #[test]
    fn heif_without_hevc_is_a_clear_error() {
        let caps = Capabilities {
            vips: Some(VipsCaps {
                program: "vips".into(),
                version: Version(8, 16, 1),
                operations: parse_vips_operations(VIPS_L),
                heic_decodes: Some(false),
            }),
            ..Default::default()
        };
        assert!(caps.require_still(FileType::Jpeg).is_ok());
        let err = caps.require_still(FileType::Heic).unwrap_err();
        assert!(err.to_string().contains("HEVC"), "{err}");
        let err = caps.require_still(FileType::Nef).unwrap_err();
        assert!(err.to_string().starts_with("NEF decoding"), "{err}");
        let err = caps.require_still(FileType::Mov).unwrap_err();
        assert!(matches!(err, Error::UnsupportedFile(_)), "{err}");
    }
}
