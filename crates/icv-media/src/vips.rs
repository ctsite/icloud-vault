//! libvips command lines: thumbnails and previews.
//!
//! `vips thumbnail` decodes with shrink-on-load where the format allows
//! (JPEG, HEIF thumbnails, WebP), applies the EXIF orientation, converts
//! to sRGB from an embedded profile (Display P3 from iPhones), and writes
//! WebP without metadata.

use std::ffi::OsString;
use std::path::Path;

use crate::caps::VipsCaps;
use crate::config::StillSpec;
use crate::exec::Invocation;

/// Whether libvips would misread `path`: it takes a trailing `[...]` as
/// load options, and does not find such a file even with an empty option
/// list appended. Such inputs are passed through a link
/// ([`crate::output::TempLink`]).
pub fn needs_link(path: &Path) -> bool {
    path.as_os_str().as_encoded_bytes().ends_with(b"]")
}

/// An input file argument (an absolute path, so never taken for an
/// option).
pub fn input_arg(path: &Path) -> OsString {
    path.as_os_str().to_os_string()
}

/// The save options for WebP: quality, and no metadata (`keep=none` from
/// libvips 8.15, `strip` before).
pub fn webp_options(v: &VipsCaps, quality: u8) -> String {
    let q = quality.clamp(1, 100);
    if v.has_keep_option() {
        format!("[Q={q},keep=none]")
    } else {
        format!("[Q={q},strip]")
    }
}

/// A WebP of `input` fitted into `spec.size` (never enlarged), upright and
/// in sRGB. `threads` is libvips' concurrency.
pub fn thumbnail_invocation(
    v: &VipsCaps,
    threads: u32,
    input: &Path,
    output: &Path,
    spec: &StillSpec,
) -> Invocation {
    let mut out = output.as_os_str().to_os_string();
    out.push(webp_options(v, spec.quality));
    Invocation::new("vips", &v.program)
        .env("VIPS_CONCURRENCY", threads.max(1).to_string())
        .arg("thumbnail")
        .arg(input_arg(input))
        .arg(out)
        .arg(spec.size.width.to_string())
        .args(["--height", &spec.size.height.to_string()])
        .args(["--size", "down"])
        .args(["--export-profile", "srgb"])
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::caps::Version;
    use crate::config::BoxSize;

    fn vips(version: Version) -> VipsCaps {
        VipsCaps {
            program: "/usr/bin/vips".into(),
            version,
            operations: BTreeSet::new(),
            heic_decodes: Some(true),
        }
    }

    #[test]
    fn thumbnail_command() {
        let inv = thumbnail_invocation(
            &vips(Version(8, 18, 2)),
            2,
            Path::new("/photos/2024/IMG [1].HEIC"),
            Path::new("/cache/d/.thumb-ab.tmp.webp"),
            &StillSpec {
                size: BoxSize::square(480),
                quality: 75,
            },
        );
        let argv: Vec<String> = inv
            .argv()
            .into_iter()
            .map(|a| a.into_string().unwrap())
            .collect();
        assert_eq!(
            argv,
            [
                "/usr/bin/vips",
                "thumbnail",
                "/photos/2024/IMG [1].HEIC",
                "/cache/d/.thumb-ab.tmp.webp[Q=75,keep=none]",
                "480",
                "--height",
                "480",
                "--size",
                "down",
                "--export-profile",
                "srgb",
            ]
        );
        assert!(
            inv.env
                .iter()
                .any(|(k, v)| k == "VIPS_CONCURRENCY" && v == "2")
        );
    }

    #[test]
    fn names_ending_in_a_bracket() {
        assert!(needs_link(Path::new("/a/b [x]")));
        assert!(!needs_link(Path::new("/a/b [x].jpg")));
    }

    #[test]
    fn old_libvips_strips() {
        assert_eq!(webp_options(&vips(Version(8, 14, 1)), 80), "[Q=80,strip]");
        assert_eq!(webp_options(&vips(Version(8, 15, 0)), 0), "[Q=1,keep=none]");
    }
}
