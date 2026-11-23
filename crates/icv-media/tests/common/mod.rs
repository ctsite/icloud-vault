//! Shared by the integration tests: a small EXIF writer for synthetic
//! files, and sample media made with the tools.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

use icv_media::{Capabilities, MediaConfig, MediaProcessor};

// ---------------------------------------------------------------- EXIF

/// A TIFF field value.
#[derive(Debug, Clone)]
pub enum Val {
    Ascii(String),
    Short(Vec<u16>),
    Long(Vec<u32>),
    Rational(Vec<(u32, u32)>),
    SRational(Vec<(i32, i32)>),
    Byte(Vec<u8>),
    Undefined(Vec<u8>),
}

impl Val {
    fn type_and_count(&self) -> (u16, u32) {
        match self {
            Val::Byte(v) => (1, v.len() as u32),
            Val::Ascii(s) => (2, s.len() as u32 + 1),
            Val::Short(v) => (3, v.len() as u32),
            Val::Long(v) => (4, v.len() as u32),
            Val::Rational(v) => (5, v.len() as u32),
            Val::Undefined(v) => (7, v.len() as u32),
            Val::SRational(v) => (10, v.len() as u32),
        }
    }

    fn bytes(&self) -> Vec<u8> {
        let mut b = Vec::new();
        match self {
            Val::Byte(v) | Val::Undefined(v) => b.extend_from_slice(v),
            Val::Ascii(s) => {
                b.extend_from_slice(s.as_bytes());
                b.push(0);
            }
            Val::Short(v) => v.iter().for_each(|x| b.extend_from_slice(&x.to_le_bytes())),
            Val::Long(v) => v.iter().for_each(|x| b.extend_from_slice(&x.to_le_bytes())),
            Val::Rational(v) => v.iter().for_each(|(n, d)| {
                b.extend_from_slice(&n.to_le_bytes());
                b.extend_from_slice(&d.to_le_bytes());
            }),
            Val::SRational(v) => v.iter().for_each(|(n, d)| {
                b.extend_from_slice(&n.to_le_bytes());
                b.extend_from_slice(&d.to_le_bytes());
            }),
        }
        b
    }
}

/// What to put into a synthetic EXIF block.
#[derive(Debug, Clone, Default)]
pub struct ExifSpec {
    pub ifd0: Vec<(u16, Val)>,
    pub exif: Vec<(u16, Val)>,
    pub gps: Vec<(u16, Val)>,
}

impl ExifSpec {
    /// A plausible phone photo: make, model, lens, exposure, time with
    /// offset, Taipei GPS, orientation.
    pub fn phone(orientation: u16) -> Self {
        Self {
            ifd0: vec![
                (0x010F, Val::Ascii("TestMaker".into())),
                (0x0110, Val::Ascii("Test Phone 1".into())),
                (0x0112, Val::Short(vec![orientation])),
                (0x0131, Val::Ascii("synthetic 1.0".into())),
            ],
            exif: vec![
                (0x829A, Val::Rational(vec![(1, 120)])),
                (0x829D, Val::Rational(vec![(18, 10)])),
                (0x8827, Val::Short(vec![64])),
                (0x9003, Val::Ascii("2024:05:01 10:00:00".into())),
                (0x9011, Val::Ascii("+08:00".into())),
                (0x9291, Val::Ascii("250".into())),
                (0x920A, Val::Rational(vec![(686, 100)])),
                (0xA405, Val::Short(vec![26])),
                (0xA433, Val::Ascii("TestMaker".into())),
                (0xA434, Val::Ascii("Back Camera 6.86mm f/1.8".into())),
            ],
            gps: vec![
                (0x0001, Val::Ascii("N".into())),
                (0x0002, Val::Rational(vec![(25, 1), (1, 1), (5880, 100)])),
                (0x0003, Val::Ascii("E".into())),
                (0x0004, Val::Rational(vec![(121, 1), (33, 1), (5544, 100)])),
                (0x0005, Val::Byte(vec![0])),
                (0x0006, Val::Rational(vec![(12, 1)])),
                (0x0007, Val::Rational(vec![(2, 1), (0, 1), (0, 1)])),
                (0x001D, Val::Ascii("2024:05:01".into())),
            ],
        }
    }

    /// The same without the offset tag: the time zone must come from GPS.
    pub fn phone_without_offset(orientation: u16) -> Self {
        let mut s = Self::phone(orientation);
        s.exif.retain(|(t, _)| *t != 0x9011);
        s
    }
}

fn write_ifd(out: &mut Vec<u8>, entries: &[(u16, Val)], next: u32) {
    // Entries must be sorted; values longer than 4 bytes follow the IFD.
    let mut entries: Vec<&(u16, Val)> = entries.iter().collect();
    entries.sort_by_key(|(t, _)| *t);
    let start = out.len() as u32;
    let data_start = start + 2 + 12 * entries.len() as u32 + 4;
    let mut data = Vec::new();
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (tag, val) in entries {
        let (ty, count) = val.type_and_count();
        let bytes = val.bytes();
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&ty.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        if bytes.len() <= 4 {
            let mut b = bytes.clone();
            b.resize(4, 0);
            out.extend_from_slice(&b);
        } else {
            let off = data_start + data.len() as u32;
            out.extend_from_slice(&off.to_le_bytes());
            data.extend_from_slice(&bytes);
            if data.len() % 2 == 1 {
                data.push(0);
            }
        }
    }
    out.extend_from_slice(&next.to_le_bytes());
    out.extend_from_slice(&data);
}

fn ifd_size(entries: &[(u16, Val)]) -> u32 {
    let data: usize = entries
        .iter()
        .map(|(_, v)| {
            let n = v.bytes().len();
            if n <= 4 { 0 } else { n + n % 2 }
        })
        .sum();
    (2 + 12 * entries.len() + 4 + data) as u32
}

/// A little-endian TIFF block holding IFD0 (plus `extra_ifd0`), the Exif
/// IFD and the GPS IFD.
pub fn tiff_block(spec: &ExifSpec, extra_ifd0: &[(u16, Val)]) -> Vec<u8> {
    let mut ifd0: Vec<(u16, Val)> = spec.ifd0.clone();
    ifd0.extend_from_slice(extra_ifd0);
    // Placeholders to size IFD0 with its two pointers.
    let has_gps = !spec.gps.is_empty();
    ifd0.push((0x8769, Val::Long(vec![0])));
    if has_gps {
        ifd0.push((0x8825, Val::Long(vec![0])));
    }
    let ifd0_size = ifd_size(&ifd0);
    let exif_off = 8 + ifd0_size;
    let gps_off = exif_off + ifd_size(&spec.exif);
    for (t, v) in ifd0.iter_mut() {
        if *t == 0x8769 {
            *v = Val::Long(vec![exif_off]);
        }
        if *t == 0x8825 {
            *v = Val::Long(vec![gps_off]);
        }
    }
    let mut out = b"II*\0\x08\0\0\0".to_vec();
    write_ifd(&mut out, &ifd0, 0);
    assert_eq!(out.len() as u32, exif_off);
    write_ifd(&mut out, &spec.exif, 0);
    if has_gps {
        assert_eq!(out.len() as u32, gps_off);
        write_ifd(&mut out, &spec.gps, 0);
    }
    out
}

/// Inserts an EXIF APP1 segment into a JPEG (after SOI and any APP0).
pub fn jpeg_with_exif(jpeg: &[u8], spec: &ExifSpec) -> Vec<u8> {
    assert!(jpeg.starts_with(&[0xFF, 0xD8]), "not a JPEG");
    let mut pos = 2;
    if jpeg.get(2..4) == Some(&[0xFF, 0xE0]) {
        let len = u16::from_be_bytes([jpeg[4], jpeg[5]]) as usize;
        pos = 4 + len;
    }
    let mut payload = b"Exif\0\0".to_vec();
    payload.extend_from_slice(&tiff_block(spec, &[]));
    let mut out = jpeg[..pos].to_vec();
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(&payload);
    out.extend_from_slice(&jpeg[pos..]);
    out
}

/// A JPEG skeleton without image data (SOI, APP1, SOF0, EOI): enough for
/// metadata and size readers, not for decoders.
pub fn skeleton_jpeg(width: u16, height: u16, spec: &ExifSpec) -> Vec<u8> {
    let mut sof = vec![0xFF, 0xC0, 0, 17, 8];
    sof.extend_from_slice(&height.to_be_bytes());
    sof.extend_from_slice(&width.to_be_bytes());
    sof.extend_from_slice(&[3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
    let mut j = vec![0xFF, 0xD8];
    j.extend_from_slice(&sof);
    j.extend_from_slice(&[0xFF, 0xD9]);
    jpeg_with_exif(&j, spec)
}

/// A minimal DNG: `width`×`height` LinearRaw RGB at 16 bits, uncompressed,
/// with a gradient, an identity colour matrix and the EXIF of `spec`.
/// A linear (already demosaiced) DNG is also a plain RGB TIFF, so this
/// tests the RAW code path, not the decoding of a camera's mosaic data.
pub fn synthetic_dng(width: u32, height: u32, spec: &ExifSpec) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((width * height * 6) as usize);
    for y in 0..height {
        for x in 0..width {
            let r = (x * 65535 / width.max(1)) as u16;
            let g = (y * 65535 / height.max(1)) as u16;
            let b = 20000u16;
            for v in [r, g, b] {
                pixels.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    let identity: Vec<(i32, i32)> = (0..9)
        .map(|i| if i % 4 == 0 { (1, 1) } else { (0, 1) })
        .collect();
    let tags = |offset: u32| {
        vec![
            (0x00FE, Val::Long(vec![0])),
            (0x0100, Val::Long(vec![width])),
            (0x0101, Val::Long(vec![height])),
            (0x0102, Val::Short(vec![16, 16, 16])),
            (0x0103, Val::Short(vec![1])),
            (0x0106, Val::Short(vec![34892])),
            (0x0111, Val::Long(vec![offset])),
            (0x0115, Val::Short(vec![3])),
            (0x0116, Val::Long(vec![height])),
            (0x0117, Val::Long(vec![pixels.len() as u32])),
            (0x011C, Val::Short(vec![1])),
            (0xC612, Val::Byte(vec![1, 4, 0, 0])),
            (0xC613, Val::Byte(vec![1, 1, 0, 0])),
            (0xC614, Val::Ascii("Synthetic DNG".into())),
            (0xC61D, Val::Long(vec![65535])),
            (0xC621, Val::SRational(identity.clone())),
            (0xC65A, Val::Short(vec![21])),
        ]
    };
    let len = tiff_block(spec, &tags(0)).len() as u32;
    let offset = len + len % 2;
    let mut t = tiff_block(spec, &tags(offset));
    t.resize(offset as usize, 0);
    t.extend_from_slice(&pixels);
    t
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for b in data {
        crc ^= u32::from(*b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut c = kind.to_vec();
    c.extend_from_slice(data);
    out.extend_from_slice(&c);
    out.extend_from_slice(&crc32(&c).to_be_bytes());
}

/// A PNG skeleton (IHDR, eXIf, IEND).
pub fn skeleton_png(width: u32, height: u32, spec: &ExifSpec) -> Vec<u8> {
    let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = width.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    png_chunk(&mut p, b"IHDR", &ihdr);
    png_chunk(&mut p, b"eXIf", &tiff_block(spec, &[]));
    png_chunk(&mut p, b"IEND", &[]);
    p
}

/// A TIFF whose IFD0 also describes a `width`×`height` image (no
/// pixels).
pub fn skeleton_tiff(width: u32, height: u32, spec: &ExifSpec) -> Vec<u8> {
    tiff_block(
        spec,
        &[
            (0x0100, Val::Long(vec![width])),
            (0x0101, Val::Long(vec![height])),
            (0x0102, Val::Short(vec![8, 8, 8])),
            (0x0106, Val::Short(vec![2])),
            (0x0115, Val::Short(vec![3])),
        ],
    )
}

fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    b.extend_from_slice(kind);
    b.extend_from_slice(body);
    b
}

/// A QuickTime movie without tracks, laid out like a camera's: a movie
/// header of `secs` seconds and `moov/meta` with `keys` and `ilst` holding
/// the given `mdta` keys as text.
pub fn skeleton_mov(keys: &[(&str, &str)], secs: u32) -> Vec<u8> {
    let ftyp = mp4_box(b"ftyp", b"qt  \x20\x05\x03\x00qt  ");
    let mut mvhd = vec![0u8; 12];
    mvhd.extend_from_slice(&600u32.to_be_bytes());
    mvhd.extend_from_slice(&(600 * secs).to_be_bytes());
    mvhd.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    mvhd.extend_from_slice(&0x0100u16.to_be_bytes());
    mvhd.extend_from_slice(&[0u8; 10]);
    for m in [0x0001_0000u32, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000] {
        mvhd.extend_from_slice(&m.to_be_bytes());
    }
    mvhd.extend_from_slice(&[0u8; 24]);
    mvhd.extend_from_slice(&2u32.to_be_bytes());
    let mut hdlr = vec![0u8; 8];
    hdlr.extend_from_slice(b"mdta");
    hdlr.extend_from_slice(&[0u8; 13]);
    let mut keys_body = vec![0u8; 4];
    keys_body.extend_from_slice(&(keys.len() as u32).to_be_bytes());
    let mut ilst_body = Vec::new();
    for (i, (k, v)) in keys.iter().enumerate() {
        keys_body.extend_from_slice(&((k.len() + 8) as u32).to_be_bytes());
        keys_body.extend_from_slice(b"mdta");
        keys_body.extend_from_slice(k.as_bytes());
        let mut data = 1u32.to_be_bytes().to_vec();
        data.extend_from_slice(&0u32.to_be_bytes());
        data.extend_from_slice(v.as_bytes());
        let data = mp4_box(b"data", &data);
        ilst_body.extend_from_slice(&((data.len() + 8) as u32).to_be_bytes());
        ilst_body.extend_from_slice(&(i as u32 + 1).to_be_bytes());
        ilst_body.extend_from_slice(&data);
    }
    let mut meta = mp4_box(b"hdlr", &hdlr);
    meta.extend_from_slice(&mp4_box(b"keys", &keys_body));
    meta.extend_from_slice(&mp4_box(b"ilst", &ilst_body));
    let mut moov = mp4_box(b"mvhd", &mvhd);
    moov.extend_from_slice(&mp4_box(b"meta", &meta));
    let mut out = ftyp;
    out.extend_from_slice(&mp4_box(b"moov", &moov));
    out
}

// --------------------------------------------------------------- tools

/// Whether the tests must not skip for lack of tools (set in the
/// development container).
pub fn tools_required() -> bool {
    std::env::var("ICV_MEDIA_REQUIRE_TOOLS").is_ok_and(|v| v == "1")
}

/// A processor if libvips, ffmpeg and ffprobe are there. Otherwise the test
/// is skipped (`None`) — or fails when `ICV_MEDIA_REQUIRE_TOOLS=1`.
pub fn processor(test: &str) -> Option<MediaProcessor> {
    processor_with(test, MediaConfig::default())
}

pub fn processor_with(test: &str, config: MediaConfig) -> Option<MediaProcessor> {
    let caps = Capabilities::detect(&config.tools);
    let complete = caps.vips.is_some() && caps.ffmpeg.is_some() && caps.ffprobe.is_some();
    if !complete {
        assert!(
            !tools_required(),
            "{test}: ICV_MEDIA_REQUIRE_TOOLS=1 but tools are missing: {:?}",
            caps.problems
        );
        eprintln!(
            "{test}: SKIPPED (no libvips/ffmpeg here; set ICV_MEDIA_REQUIRE_TOOLS=1 to require them)"
        );
        return None;
    }
    Some(MediaProcessor::new(config, caps))
}

/// Runs a tool for test setup and panics with its stderr on failure.
pub fn tool(program: &str, args: &[&str]) {
    let out = Command::new(program)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("{program}: {e}"));
    assert!(
        out.status.success(),
        "{program} {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

pub fn tool_stdout(program: &str, args: &[&str]) -> String {
    let out = Command::new(program).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "{program} {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

pub fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

/// A test-pattern JPEG (ffmpeg's testsrc2), `w`×`h`.
pub fn make_jpeg(dir: &Path, name: &str, w: u32, h: u32) -> PathBuf {
    let p = dir.join(name);
    tool(
        "ffmpeg",
        &[
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc2=size={w}x{h}"),
            "-frames:v",
            "1",
            "-q:v",
            "3",
            "-f",
            "image2",
            "-update",
            "1",
            &format!("file:{}", s(&p)),
        ],
    );
    p
}

/// A test-pattern JPEG with the synthetic EXIF block.
pub fn make_jpeg_with_exif(dir: &Path, name: &str, w: u32, h: u32, spec: &ExifSpec) -> PathBuf {
    let plain = make_jpeg(dir, &format!("plain-{name}"), w, h);
    let p = dir.join(name);
    std::fs::write(&p, jpeg_with_exif(&std::fs::read(&plain).unwrap(), spec)).unwrap();
    std::fs::remove_file(plain).unwrap();
    p
}

/// Converts with libvips, keeping metadata (`vips copy in out[opts]`).
pub fn vips_copy(input: &Path, output: &Path, opts: &str) {
    tool("vips", &["copy", s(input), &format!("{}{opts}", s(output))]);
}

/// A clip from ffmpeg's test sources.
pub struct Clip<'a> {
    pub w: u32,
    pub h: u32,
    pub secs: u32,
    /// A sine tone in AAC.
    pub audio: bool,
    /// Video encoder arguments.
    pub video: &'a [&'a str],
    /// More output arguments.
    pub extra: &'a [&'a str],
}

/// Writes `clip` to `dir/name`.
pub fn make_clip(dir: &Path, name: &str, clip: &Clip<'_>) -> PathBuf {
    let Clip {
        w,
        h,
        secs,
        audio,
        video: vcodec_args,
        extra,
    } = *clip;
    let p = dir.join(name);
    let size = format!("testsrc2=size={w}x{h}:rate=30:duration={secs}");
    let mut args: Vec<String> = [
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    args.push(size);
    if audio {
        for a in ["-f", "lavfi", "-i"] {
            args.push(a.into());
        }
        args.push(format!("sine=frequency=440:duration={secs}"));
        args.extend(["-c:a", "aac", "-b:a", "96k"].iter().map(|a| a.to_string()));
    }
    args.extend(vcodec_args.iter().map(|a| a.to_string()));
    args.extend(extra.iter().map(|a| a.to_string()));
    args.push(format!("file:{}", s(&p)));
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    tool("ffmpeg", &refs);
    p
}

/// The first box types at the top level of an MP4 (to check faststart:
/// `moov` before `mdat`).
pub fn top_level_boxes(path: &Path) -> Vec<String> {
    let data = std::fs::read(path).unwrap();
    let mut pos = 0usize;
    let mut out = Vec::new();
    while pos + 8 <= data.len() {
        let mut size = u32::from_be_bytes(data[pos..pos + 4].try_into().unwrap()) as u64;
        let kind = String::from_utf8_lossy(&data[pos + 4..pos + 8]).into_owned();
        if size == 1 {
            size = u64::from_be_bytes(data[pos + 8..pos + 16].try_into().unwrap());
        }
        out.push(kind);
        if size < 8 {
            break;
        }
        pos += size as usize;
    }
    out
}

/// The files in a directory, hidden ones included.
pub fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|r| {
            r.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// One pixel's values (`vips getpoint`).
pub fn pixel(path: &Path, x: u32, y: u32) -> Vec<f64> {
    tool_stdout(
        "vips",
        &["getpoint", s(path), &x.to_string(), &y.to_string()],
    )
    .split_whitespace()
    .filter_map(|v| v.parse().ok())
    .collect()
}
