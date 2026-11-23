//! What a file really is, from its first bytes.
//!
//! File names and iCloud's type identifiers can be wrong (a `.HEIC` that is
//! a JPEG is common after an export), so the processing decides from the
//! content. A name or type identifier is only used to tell apart the RAW
//! formats that are plain TIFF inside.

use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// How many leading bytes [`sniff_file`] reads.
pub const SNIFF_BYTES: usize = 64 * 1024;

/// A file type the media code knows about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileType {
    Jpeg,
    Png,
    Gif,
    Webp,
    /// HEIF with HEVC-coded images (what iPhones write).
    Heic,
    /// Another kind of HEIF (for example JPEG-coded images).
    Heif,
    Avif,
    Tiff,
    /// Adobe DNG (also Apple ProRAW).
    Dng,
    Cr2,
    Cr3,
    Nef,
    Arw,
    Raf,
    Orf,
    Rw2,
    Pef,
    /// Another camera RAW format, known from the name.
    OtherRaw,
    /// QuickTime movie.
    Mov,
    /// MPEG-4 (also `.m4v`).
    Mp4,
    ThreeGp,
    /// Matroska or WebM.
    Matroska,
    Unknown,
}

/// The broad kind of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaClass {
    Image,
    /// A camera RAW image.
    Raw,
    Video,
    Unknown,
}

/// Which formats beyond the universal ones (JPEG, PNG, GIF, WebP, H.264
/// with AAC in MP4) the website may hand to browsers as they are. The
/// defaults are conservative: HEIC and HEVC play only in some browsers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowserSupport {
    pub avif: bool,
    pub heic: bool,
    pub hevc: bool,
}

impl Default for BrowserSupport {
    fn default() -> Self {
        Self {
            avif: true,
            heic: false,
            hevc: false,
        }
    }
}

impl FileType {
    pub const ALL: &'static [Self] = &[
        Self::Jpeg,
        Self::Png,
        Self::Gif,
        Self::Webp,
        Self::Heic,
        Self::Heif,
        Self::Avif,
        Self::Tiff,
        Self::Dng,
        Self::Cr2,
        Self::Cr3,
        Self::Nef,
        Self::Arw,
        Self::Raf,
        Self::Orf,
        Self::Rw2,
        Self::Pef,
        Self::OtherRaw,
        Self::Mov,
        Self::Mp4,
        Self::ThreeGp,
        Self::Matroska,
        Self::Unknown,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Jpeg => "jpeg",
            Self::Png => "png",
            Self::Gif => "gif",
            Self::Webp => "webp",
            Self::Heic => "heic",
            Self::Heif => "heif",
            Self::Avif => "avif",
            Self::Tiff => "tiff",
            Self::Dng => "dng",
            Self::Cr2 => "cr2",
            Self::Cr3 => "cr3",
            Self::Nef => "nef",
            Self::Arw => "arw",
            Self::Raf => "raf",
            Self::Orf => "orf",
            Self::Rw2 => "rw2",
            Self::Pef => "pef",
            Self::OtherRaw => "other_raw",
            Self::Mov => "mov",
            Self::Mp4 => "mp4",
            Self::ThreeGp => "3gp",
            Self::Matroska => "matroska",
            Self::Unknown => "unknown",
        }
    }

    pub fn class(self) -> MediaClass {
        match self {
            Self::Jpeg
            | Self::Png
            | Self::Gif
            | Self::Webp
            | Self::Heic
            | Self::Heif
            | Self::Avif
            | Self::Tiff => MediaClass::Image,
            Self::Dng
            | Self::Cr2
            | Self::Cr3
            | Self::Nef
            | Self::Arw
            | Self::Raf
            | Self::Orf
            | Self::Rw2
            | Self::Pef
            | Self::OtherRaw => MediaClass::Raw,
            Self::Mov | Self::Mp4 | Self::ThreeGp | Self::Matroska => MediaClass::Video,
            Self::Unknown => MediaClass::Unknown,
        }
    }

    pub fn is_still(self) -> bool {
        matches!(self.class(), MediaClass::Image | MediaClass::Raw)
    }

    pub fn is_video(self) -> bool {
        self.class() == MediaClass::Video
    }

    /// The MIME type to serve the file with.
    pub fn mime(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
            Self::Heic => "image/heic",
            Self::Heif => "image/heif",
            Self::Avif => "image/avif",
            Self::Tiff => "image/tiff",
            Self::Dng => "image/x-adobe-dng",
            Self::Cr2 => "image/x-canon-cr2",
            Self::Cr3 => "image/x-canon-cr3",
            Self::Nef => "image/x-nikon-nef",
            Self::Arw => "image/x-sony-arw",
            Self::Raf => "image/x-fuji-raf",
            Self::Orf => "image/x-olympus-orf",
            Self::Rw2 => "image/x-panasonic-rw2",
            Self::Pef => "image/x-pentax-pef",
            Self::Mov => "video/quicktime",
            Self::Mp4 => "video/mp4",
            Self::ThreeGp => "video/3gpp",
            Self::Matroska => "video/x-matroska",
            Self::OtherRaw | Self::Unknown => "application/octet-stream",
        }
    }

    /// Whether a browser can show this still image as it is.
    pub fn browser_displayable(self, b: &BrowserSupport) -> bool {
        match self {
            Self::Jpeg | Self::Png | Self::Gif | Self::Webp => true,
            Self::Avif => b.avif,
            Self::Heic | Self::Heif => b.heic,
            _ => false,
        }
    }

    /// From an Apple uniform type identifier, as iCloud records carry
    /// them (`itemType`, `…FileType`). `None` for identifiers not listed.
    pub fn from_uti(uti: &str) -> Option<Self> {
        Some(match uti {
            "public.jpeg" => Self::Jpeg,
            "public.png" => Self::Png,
            "com.compuserve.gif" => Self::Gif,
            "org.webmproject.webp" => Self::Webp,
            "public.heic" | "public.heics" => Self::Heic,
            "public.heif" => Self::Heif,
            "public.avif" => Self::Avif,
            "public.tiff" => Self::Tiff,
            "com.adobe.raw-image" => Self::Dng,
            "com.canon.cr2-raw-image" => Self::Cr2,
            "com.canon.cr3-raw-image" => Self::Cr3,
            "com.nikon.raw-image" | "com.nikon.nrw-raw-image" => Self::Nef,
            "com.sony.arw-raw-image" | "com.sony.raw-image" => Self::Arw,
            "com.fuji.raw-image" => Self::Raf,
            "com.olympus.raw-image" | "com.olympus.or-raw-image" => Self::Orf,
            "com.panasonic.rw2-raw-image" | "com.panasonic.raw-image" => Self::Rw2,
            "com.pentax.raw-image" => Self::Pef,
            "com.apple.quicktime-movie" => Self::Mov,
            "public.mpeg-4" | "com.apple.m4v-video" => Self::Mp4,
            "public.3gpp" | "public.3gpp2" => Self::ThreeGp,
            other if other.ends_with("raw-image") => Self::OtherRaw,
            _ => return None,
        })
    }

    /// From a file name extension (any case, without the dot): only for
    /// the RAW formats that cannot be told from plain TIFF by content.
    fn tiff_raw_from_extension(ext: &str) -> Option<Self> {
        Some(match ext.to_ascii_lowercase().as_str() {
            "dng" => Self::Dng,
            "nef" | "nrw" => Self::Nef,
            "arw" | "srf" | "sr2" => Self::Arw,
            "pef" => Self::Pef,
            "cr2" => Self::Cr2,
            "3fr" | "erf" | "kdc" | "dcr" | "mef" | "mos" | "srw" | "iiq" | "fff" => Self::OtherRaw,
            _ => return None,
        })
    }
}

/// Reads the start of `path` and tells its type. `name_hint` is a file
/// name (or just its extension) used only for TIFF-based RAW formats; the
/// path's own extension is used when it is `None`.
pub fn sniff_file(path: &Path, name_hint: Option<&str>) -> Result<FileType> {
    let file = std::fs::File::open(path).map_err(|e| Error::io(path, e))?;
    let mut head = Vec::with_capacity(SNIFF_BYTES);
    file.take(SNIFF_BYTES as u64)
        .read_to_end(&mut head)
        .map_err(|e| Error::io(path, e))?;
    let ext = name_hint
        .and_then(extension_of)
        .or_else(|| path.extension().and_then(|e| e.to_str()));
    Ok(sniff(&head, ext))
}

fn extension_of(name: &str) -> Option<&str> {
    match name.rsplit_once('.') {
        Some((_, ext)) => Some(ext),
        None => Some(name),
    }
}

/// Tells a type from the first bytes of a file (at least a few hundred
/// bytes; TIFF-based RAW needs the first IFD, see [`SNIFF_BYTES`]).
pub fn sniff(head: &[u8], extension: Option<&str>) -> FileType {
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return FileType::Jpeg;
    }
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        return FileType::Png;
    }
    if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        return FileType::Gif;
    }
    if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return FileType::Webp;
    }
    if head.starts_with(b"FUJIFILMCCD-RAW") {
        return FileType::Raf;
    }
    if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return FileType::Matroska;
    }
    if head.len() >= 12 && &head[4..8] == b"ftyp" {
        return sniff_ftyp(head);
    }
    if head.len() >= 8 && matches!(&head[4..8], b"moov" | b"mdat" | b"wide" | b"free" | b"pnot") {
        // QuickTime files from before the ftyp box.
        return FileType::Mov;
    }
    if head.starts_with(b"IIRO") || head.starts_with(b"IIRS") || head.starts_with(b"MMOR") {
        return FileType::Orf;
    }
    if head.starts_with(b"IIU\0") {
        return FileType::Rw2;
    }
    if head.starts_with(b"II*\0") || head.starts_with(b"MM\0*") {
        if head.len() >= 10 && &head[8..10] == b"CR" {
            return FileType::Cr2;
        }
        if tiff_has_dng_version(head) {
            return FileType::Dng;
        }
        if let Some(raw) = extension.and_then(FileType::tiff_raw_from_extension) {
            return raw;
        }
        return FileType::Tiff;
    }
    FileType::Unknown
}

fn sniff_ftyp(head: &[u8]) -> FileType {
    let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
    let end = size.clamp(12, head.len());
    let major = &head[8..12];
    let compat: Vec<&[u8]> = if end > 16 {
        head[16..end]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| c.as_slice())
            .collect()
    } else {
        Vec::new()
    };
    let has = |b: &[u8]| major == b || compat.contains(&b);
    if has(b"crx ") {
        return FileType::Cr3;
    }
    let heic_brands: [&[u8]; 6] = [b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx"];
    if heic_brands.contains(&major) {
        return FileType::Heic;
    }
    if major == b"avif" || major == b"avis" {
        return FileType::Avif;
    }
    if major == b"mif1" || major == b"msf1" || major == b"miaf" {
        if heic_brands.iter().any(|b| compat.contains(b)) {
            return FileType::Heic;
        }
        if has(b"avif") || has(b"avis") {
            return FileType::Avif;
        }
        return FileType::Heif;
    }
    if major == b"qt  " {
        return FileType::Mov;
    }
    if major.starts_with(b"3g") {
        return FileType::ThreeGp;
    }
    if matches!(major, b"M4A " | b"M4B " | b"M4P ") {
        return FileType::Unknown;
    }
    if matches!(
        major,
        b"isom"
            | b"iso2"
            | b"iso3"
            | b"iso4"
            | b"iso5"
            | b"iso6"
            | b"mp41"
            | b"mp42"
            | b"avc1"
            | b"dash"
            | b"M4V "
            | b"M4VH"
            | b"M4VP"
            | b"MSNV"
            | b"f4v "
    ) {
        return FileType::Mp4;
    }
    if compat.contains(&&b"qt  "[..]) {
        return FileType::Mov;
    }
    if compat
        .iter()
        .any(|b| matches!(*b, b"isom" | b"mp41" | b"mp42"))
    {
        return FileType::Mp4;
    }
    FileType::Unknown
}

/// Whether the first IFD of a TIFF holds `DNGVersion` (tag 50706).
fn tiff_has_dng_version(head: &[u8]) -> bool {
    let le = head.starts_with(b"II");
    let u16_at = |o: usize| -> Option<u16> {
        let b = head.get(o..o + 2)?;
        Some(if le {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        })
    };
    let u32_at = |o: usize| -> Option<u32> {
        let b = head.get(o..o + 4)?;
        Some(if le {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        })
    };
    let Some(ifd) = u32_at(4).map(|o| o as usize) else {
        return false;
    };
    let Some(count) = u16_at(ifd) else {
        return false;
    };
    (0..usize::from(count.min(512))).any(|i| u16_at(ifd + 2 + i * 12) == Some(0xC612))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ftyp(major: &[u8; 4], compat: &[&[u8; 4]]) -> Vec<u8> {
        let size = 16 + 4 * compat.len();
        let mut v = (size as u32).to_be_bytes().to_vec();
        v.extend_from_slice(b"ftyp");
        v.extend_from_slice(major);
        v.extend_from_slice(&[0, 0, 0, 0]);
        for c in compat {
            v.extend_from_slice(*c);
        }
        v.extend_from_slice(b"\0\0\0\x08free");
        v
    }

    #[test]
    fn stills() {
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE1, 0, 0], None), FileType::Jpeg);
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", None), FileType::Png);
        assert_eq!(sniff(b"GIF89a....", None), FileType::Gif);
        assert_eq!(sniff(b"RIFF\x10\0\0\0WEBPVP8 ", None), FileType::Webp);
        assert_eq!(sniff(b"FUJIFILMCCD-RAW 0201", None), FileType::Raf);
    }

    #[test]
    fn iso_media() {
        assert_eq!(
            sniff(&ftyp(b"heic", &[b"mif1", b"heic"]), None),
            FileType::Heic
        );
        assert_eq!(
            sniff(&ftyp(b"mif1", &[b"mif1", b"heic"]), None),
            FileType::Heic
        );
        assert_eq!(
            sniff(&ftyp(b"mif1", &[b"mif1", b"miaf"]), None),
            FileType::Heif
        );
        assert_eq!(sniff(&ftyp(b"avif", &[b"mif1"]), None), FileType::Avif);
        assert_eq!(
            sniff(&ftyp(b"crx ", &[b"crx ", b"isom"]), None),
            FileType::Cr3
        );
        assert_eq!(sniff(&ftyp(b"qt  ", &[b"qt  "]), None), FileType::Mov);
        assert_eq!(
            sniff(&ftyp(b"isom", &[b"isom", b"iso2", b"avc1", b"mp41"]), None),
            FileType::Mp4
        );
        assert_eq!(
            sniff(&ftyp(b"M4V ", &[b"M4V ", b"M4A "]), None),
            FileType::Mp4
        );
        assert_eq!(sniff(&ftyp(b"3gp5", &[b"3gp5"]), None), FileType::ThreeGp);
        assert_eq!(sniff(&ftyp(b"M4A ", &[b"isom"]), None), FileType::Unknown);
        assert_eq!(sniff(b"\0\0\0\x08wide\0\0\0\x10mdat", None), FileType::Mov);
        // A truncated header must not panic.
        assert_eq!(sniff(b"\0\0\0\x40ftypheic", None), FileType::Heic);
    }

    #[test]
    fn tiff_family() {
        // Little-endian TIFF, IFD0 at 8 with one entry.
        let mut t = b"II*\0\x08\0\0\0".to_vec();
        t.extend_from_slice(&1u16.to_le_bytes());
        t.extend_from_slice(&0x0100u16.to_le_bytes());
        t.extend_from_slice(&[3, 0, 1, 0, 0, 0, 16, 0, 0, 0]);
        assert_eq!(sniff(&t, None), FileType::Tiff);
        assert_eq!(sniff(&t, Some("NEF")), FileType::Nef);
        assert_eq!(sniff(&t, Some("arw")), FileType::Arw);
        let mut d = t.clone();
        d[10..12].copy_from_slice(&0xC612u16.to_le_bytes());
        assert_eq!(sniff(&d, None), FileType::Dng);
        let mut cr2 = b"II*\0\x10\0\0\0CR\x02\0".to_vec();
        cr2.resize(32, 0);
        assert_eq!(sniff(&cr2, None), FileType::Cr2);
        assert_eq!(sniff(b"IIRO\x08\0\0\0", None), FileType::Orf);
        assert_eq!(sniff(b"IIU\0\x08\0\0\0", None), FileType::Rw2);
        // Big-endian with a bad IFD offset.
        assert_eq!(sniff(b"MM\0*\xff\xff\xff\xff", None), FileType::Tiff);
    }

    #[test]
    fn utis_and_classes() {
        assert_eq!(FileType::from_uti("public.heic"), Some(FileType::Heic));
        assert_eq!(
            FileType::from_uti("com.apple.quicktime-movie"),
            Some(FileType::Mov)
        );
        assert_eq!(
            FileType::from_uti("com.leica.raw-image"),
            Some(FileType::OtherRaw)
        );
        assert_eq!(FileType::from_uti("public.text"), None);
        assert_eq!(FileType::Dng.class(), MediaClass::Raw);
        assert!(FileType::Mov.is_video());
        let b = BrowserSupport::default();
        assert!(FileType::Jpeg.browser_displayable(&b));
        assert!(!FileType::Heic.browser_displayable(&b));
        assert!(!FileType::Tiff.browser_displayable(&b));
        for t in FileType::ALL {
            assert!(!t.as_str().is_empty());
        }
    }

    #[test]
    fn sniffs_files_with_name_hints() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.bin");
        let mut t = b"II*\0\x08\0\0\0".to_vec();
        t.extend_from_slice(&0u16.to_le_bytes());
        std::fs::write(&p, &t).unwrap();
        assert_eq!(sniff_file(&p, None).unwrap(), FileType::Tiff);
        assert_eq!(sniff_file(&p, Some("IMG_0001.NEF")).unwrap(), FileType::Nef);
        assert!(sniff_file(&dir.path().join("missing"), None).is_err());
    }
}
