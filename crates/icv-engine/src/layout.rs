//! Where files go in a backup folder: the account's template, file names
//! safe for the folder's file system, and names for collisions.
//!
//! A template is a relative path whose segments may hold fields in braces,
//! for example the default `{yyyy}/{mm}/{dd}/{filename}`. Each segment is
//! expanded and then made safe as one path component, so no value from a
//! record (a file name, an album name) can add a folder level, climb out of
//! the backup folder or produce a name that breaks on the SMB shares the
//! folders are usually exported as. Names are stored in Unicode NFC.
//!
//! Fields: `{yyyy}` `{yy}` `{mm}` `{dd}` `{hh}` `{mi}` `{ss}` (the local
//! capture time), `{filename}` (name and extension), `{name}`, `{ext}`,
//! `{album}` (the first album by name, or `Unsorted`), `{account}`,
//! `{media}` (`photo`, `video`, `live`), `{id}` (eight hex digits that
//! identify the item). The last segment must contain `{filename}` or
//! `{name}`.
//!
//! A file whose item has no known date (an original whose item never came
//! with it) goes to a folder named `Undated` in place of the folders made
//! only of date fields (`{yyyy}/{mm}/{dd}` becomes one `Undated`); date
//! fields elsewhere in a name are left out. Versions before 0.1.2 put such
//! files under the dates of 1970-01-01 instead ([`Template::render_epoch`]).

use icv_catalog::{FileKind, MediaKind};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

use crate::error::{EngineError, Result};

/// The default template.
pub const DEFAULT_TEMPLATE: &str = "{yyyy}/{mm}/{dd}/{filename}";

/// The folder of files whose item has no known date.
pub const UNDATED_FOLDER: &str = "Undated";

/// The longest path component written, in bytes (most file systems allow
/// 255; room is left for collision suffixes).
const MAX_COMPONENT: usize = 200;
/// The deepest template.
const MAX_SEGMENTS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Field {
    Year,
    Year2,
    Month,
    Day,
    Hour,
    Minute,
    Second,
    Filename,
    Name,
    Ext,
    Album,
    Account,
    Media,
    Id,
}

impl Field {
    /// A part of the capture time.
    fn is_date(self) -> bool {
        matches!(
            self,
            Self::Year
                | Self::Year2
                | Self::Month
                | Self::Day
                | Self::Hour
                | Self::Minute
                | Self::Second
        )
    }

    fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "yyyy" => Self::Year,
            "yy" => Self::Year2,
            "mm" => Self::Month,
            "dd" => Self::Day,
            "hh" => Self::Hour,
            "mi" => Self::Minute,
            "ss" => Self::Second,
            "filename" => Self::Filename,
            "name" => Self::Name,
            "ext" => Self::Ext,
            "album" => Self::Album,
            "account" => Self::Account,
            "media" => Self::Media,
            "id" => Self::Id,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    Field(Field),
}

/// A parsed layout template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    source: String,
    segments: Vec<Vec<Part>>,
}

/// What a file's place depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFacts<'a> {
    /// Local capture time in ms since the epoch, as if UTC.
    pub local_ms: Option<i64>,
    /// The original file name of the item.
    pub filename: Option<&'a str>,
    pub kind: FileKind,
    /// The file's type, which gives its extension.
    pub uti: Option<&'a str>,
    pub album: Option<&'a str>,
    pub account: &'a str,
    pub media: MediaKind,
    pub live: bool,
    /// The item's record name (for `{id}` and collision suffixes).
    pub item: &'a str,
}

impl Template {
    pub fn parse(source: &str) -> Result<Self> {
        let bad = |why: &str| EngineError::Config(format!("layout template {source:?}: {why}"));
        let trimmed = source.trim();
        if trimmed.is_empty() {
            return Err(bad("empty"));
        }
        if trimmed.starts_with('/') || trimmed.contains('\\') {
            return Err(bad("must be a relative path with / between folders"));
        }
        let mut segments = Vec::new();
        for raw in trimmed.split('/') {
            if raw.is_empty() {
                return Err(bad("has an empty folder name"));
            }
            let mut parts = Vec::new();
            let mut rest = raw;
            while !rest.is_empty() {
                match rest.find('{') {
                    Some(0) => {
                        let end = rest.find('}').ok_or_else(|| bad("has an unclosed {"))?;
                        let word = &rest[1..end];
                        let field = Field::parse(word)
                            .ok_or_else(|| bad(&format!("has an unknown field {{{word}}}")))?;
                        parts.push(Part::Field(field));
                        rest = &rest[end + 1..];
                    }
                    Some(i) => {
                        let text = &rest[..i];
                        if text.contains('}') {
                            return Err(bad("has a } without {"));
                        }
                        parts.push(Part::Text(text.to_owned()));
                        rest = &rest[i..];
                    }
                    None => {
                        if rest.contains('}') {
                            return Err(bad("has a } without {"));
                        }
                        parts.push(Part::Text(rest.to_owned()));
                        rest = "";
                    }
                }
            }
            if parts
                .iter()
                .all(|p| matches!(p, Part::Text(t) if t.trim_matches(['.', ' ']).is_empty()))
            {
                return Err(bad("has a folder named only with dots"));
            }
            segments.push(parts);
        }
        if segments.len() > MAX_SEGMENTS {
            return Err(bad("is too deep"));
        }
        let last = segments.last().ok_or_else(|| bad("empty"))?;
        if !last
            .iter()
            .any(|p| matches!(p, Part::Field(Field::Filename | Field::Name)))
        {
            return Err(bad("the last part must contain {filename} or {name}"));
        }
        Ok(Self {
            source: trimmed.to_owned(),
            segments,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.source
    }

    /// The relative path of a file, `/`-separated, every component safe.
    /// Without a date, the folders of date fields become one
    /// [`UNDATED_FOLDER`].
    pub fn render(&self, f: &FileFacts<'_>) -> String {
        let date = f.local_ms.map(civil);
        let (stem, ext) = file_name_parts(f);
        let mut out = Vec::with_capacity(self.segments.len());
        let count = self.segments.len();
        let mut undated_run = false;
        for (i, seg) in self.segments.iter().enumerate() {
            if date.is_none() && i + 1 < count && is_date_folder(seg) {
                if !undated_run {
                    out.push(UNDATED_FOLDER.to_owned());
                    undated_run = true;
                }
                continue;
            }
            undated_run = false;
            let (y, mo, d, h, mi, s) = date.unwrap_or_default();
            let mut text = String::new();
            for part in seg {
                match part {
                    Part::Text(t) => text.push_str(t),
                    Part::Field(field) if field.is_date() && date.is_none() => {}
                    Part::Field(field) => {
                        let v = match field {
                            Field::Year => format!("{y:04}"),
                            Field::Year2 => format!("{:02}", y.rem_euclid(100)),
                            Field::Month => format!("{mo:02}"),
                            Field::Day => format!("{d:02}"),
                            Field::Hour => format!("{h:02}"),
                            Field::Minute => format!("{mi:02}"),
                            Field::Second => format!("{s:02}"),
                            Field::Filename if ext.is_empty() => stem.clone(),
                            Field::Filename => format!("{stem}.{ext}"),
                            Field::Name => stem.clone(),
                            Field::Ext => ext.clone(),
                            Field::Album => f.album.unwrap_or("Unsorted").to_owned(),
                            Field::Account => f.account.to_owned(),
                            Field::Media => match (f.media, f.live) {
                                (MediaKind::Video, _) => "video".into(),
                                (_, true) => "live".into(),
                                _ => "photo".into(),
                            },
                            Field::Id => short_id(f.item),
                        };
                        // A value is never more than text in its segment.
                        text.push_str(&v.replace(['/', '\\'], "_"));
                    }
                }
            }
            let component = if i + 1 == count {
                sanitize_file_name(&text)
            } else {
                sanitize_component(&text)
            };
            out.push(component);
        }
        out.join("/")
    }

    /// Where versions before 0.1.2 put a file whose item had no known date:
    /// under the dates of 1970-01-01 00:00:00.
    pub fn render_epoch(&self, f: &FileFacts<'_>) -> String {
        self.render(&FileFacts {
            local_ms: Some(0),
            ..f.clone()
        })
    }

    /// Whether where a file goes depends on its date.
    pub fn has_date_fields(&self) -> bool {
        self.segments
            .iter()
            .flatten()
            .any(|p| matches!(p, Part::Field(f) if f.is_date()))
    }

    /// Text that every path of an undated file contains, as this and
    /// earlier versions placed them, to find such files cheaply; empty when
    /// the template has no date fields.
    pub fn undated_marks(&self) -> Vec<String> {
        let fields: Vec<Field> = self
            .segments
            .iter()
            .flatten()
            .filter_map(|p| match p {
                Part::Field(f) if f.is_date() => Some(*f),
                _ => None,
            })
            .collect();
        let mut marks = Vec::new();
        // The dates of 1970-01-01 00:00:00 (the most telling field).
        let epoch = if fields.contains(&Field::Year) {
            Some("1970")
        } else if fields.contains(&Field::Year2) {
            Some("70")
        } else if fields
            .iter()
            .any(|f| matches!(f, Field::Month | Field::Day))
        {
            Some("01")
        } else if fields.is_empty() {
            None
        } else {
            Some("00")
        };
        marks.extend(epoch.map(str::to_owned));
        let count = self.segments.len();
        if self.segments[..count.saturating_sub(1)]
            .iter()
            .any(|s| is_date_folder(s))
        {
            marks.push(UNDATED_FOLDER.to_owned());
        }
        marks
    }
}

/// A folder made only of date fields and text, such as `{yyyy}` or
/// `{yyyy}-{mm}`.
fn is_date_folder(seg: &[Part]) -> bool {
    seg.iter()
        .any(|p| matches!(p, Part::Field(f) if f.is_date()))
        && seg.iter().all(|p| match p {
            Part::Text(_) => true,
            Part::Field(f) => f.is_date(),
        })
}

impl Default for Template {
    fn default() -> Self {
        Self::parse(DEFAULT_TEMPLATE).unwrap_or_else(|_| Self {
            source: DEFAULT_TEMPLATE.into(),
            segments: Vec::new(),
        })
    }
}

/// Eight hex digits that identify an item, from its record name.
pub fn short_id(item: &str) -> String {
    let digest = Sha256::digest(item.as_bytes());
    digest[..4].iter().map(|b| format!("{b:02x}")).collect()
}

/// `(year, month, day, hour, minute, second)` of a local time in ms.
fn civil(ms: i64) -> (i32, u32, u32, u32, u32, u32) {
    let days = ms.div_euclid(86_400_000);
    let (y, m, d) = icv_catalog::time::civil_from_days(days);
    let secs = ms.rem_euclid(86_400_000) / 1000;
    let h = u32::try_from(secs / 3600).unwrap_or(0);
    let mi = u32::try_from((secs % 3600) / 60).unwrap_or(0);
    let s = u32::try_from(secs % 60).unwrap_or(0);
    (y, m, d, h, mi, s)
}

/// The extension for a file type, in Apple's spelling.
fn extension_of_uti(uti: &str) -> Option<&'static str> {
    Some(match uti {
        "public.jpeg" => "JPG",
        "public.heic" | "public.heics" => "HEIC",
        "public.heif" => "HEIF",
        "public.png" => "PNG",
        "com.compuserve.gif" => "GIF",
        "org.webmproject.webp" => "WEBP",
        "public.avif" => "AVIF",
        "public.tiff" => "TIF",
        "com.apple.quicktime-movie" => "MOV",
        "public.mpeg-4" => "MP4",
        "com.apple.m4v-video" => "M4V",
        "public.3gpp" => "3GP",
        "com.adobe.raw-image" => "DNG",
        "com.canon.cr2-raw-image" => "CR2",
        "com.canon.cr3-raw-image" => "CR3",
        "com.nikon.raw-image" => "NEF",
        "com.sony.arw-raw-image" => "ARW",
        "com.fuji.raw-image" => "RAF",
        "com.olympus.raw-image" => "ORF",
        "com.panasonic.rw2-raw-image" => "RW2",
        "com.apple.photos.apple-adjustment-envelope" => "AAE",
        _ => return None,
    })
}

/// The stem and extension a file of this kind gets: the item's original
/// name, with the extension of the file's own type and a suffix for
/// versions other than the original.
fn file_name_parts(f: &FileFacts<'_>) -> (String, String) {
    let original = f.filename.map(str::trim).filter(|n| !n.is_empty());
    let (orig_stem, orig_ext) = match original {
        Some(n) => match n.rsplit_once('.') {
            Some((s, e)) if !s.is_empty() && !e.is_empty() && e.len() <= 16 => {
                (s.to_owned(), e.to_owned())
            }
            _ => (n.to_owned(), String::new()),
        },
        None => (short_id(f.item), String::new()),
    };
    let typed = f.uti.and_then(extension_of_uti).map(str::to_owned);
    let ext = |fallback: &str| {
        typed
            .clone()
            .unwrap_or_else(|| fallback.to_owned())
            .trim()
            .to_owned()
    };
    match f.kind {
        FileKind::Original => {
            let e = if orig_ext.is_empty() {
                ext("")
            } else {
                orig_ext
            };
            (orig_stem, e)
        }
        FileKind::OriginalAlt => {
            let e = ext("RAW");
            if e.eq_ignore_ascii_case(&orig_ext) {
                (format!("{orig_stem}_alt"), e)
            } else {
                (orig_stem, e)
            }
        }
        FileKind::LiveVideo => (orig_stem, ext("MOV")),
        FileKind::Full | FileKind::VideoFull => (format!("{orig_stem}_edited"), ext("JPG")),
        FileKind::LiveVideoEdited => (format!("{orig_stem}_edited"), ext("MOV")),
        FileKind::Sidecar => (orig_stem, ext("AAE")),
        other => (format!("{orig_stem}_{}", other.as_str()), ext("JPG")),
    }
}

/// Makes `text` one path component that every common file system and SMB
/// accepts: NFC, no control characters, none of `/ \ : * ? " < > |`, no
/// leading dot or space, no trailing dot or space, not a reserved device
/// name, at most [`MAX_COMPONENT`] bytes. Never empty.
pub fn sanitize_component(text: &str) -> String {
    let nfc: String = text.nfc().collect();
    let mut s: String = nfc
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    s = s.trim_matches(|c: char| c.is_whitespace()).to_owned();
    while s.ends_with(['.', ' ']) {
        s.pop();
    }
    if s.starts_with('.') {
        s.replace_range(0..1, "_");
    }
    if s.is_empty() {
        s.push('_');
    }
    if is_reserved(&s) {
        s.insert(0, '_');
    }
    truncate_bytes(&s, MAX_COMPONENT).to_owned()
}

/// As [`sanitize_component`], keeping the extension when the name is
/// shortened.
pub fn sanitize_file_name(text: &str) -> String {
    let nfc: String = text.nfc().collect();
    if let Some((stem, ext)) = nfc.rsplit_once('.')
        && !stem.trim().is_empty()
        && !ext.is_empty()
        && ext.len() <= 16
    {
        let ext = sanitize_component(ext);
        let stem = sanitize_component(stem);
        let stem = truncate_bytes(&stem, MAX_COMPONENT - ext.len() - 1);
        return sanitize_component(&format!("{stem}.{ext}"));
    }
    sanitize_component(&nfc)
}

fn truncate_bytes(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Windows device names, which SMB clients cannot open, with or without
/// an extension.
fn is_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.len() == 4
            && upper.as_bytes()[3].is_ascii_digit()
            && upper.as_bytes()[3] != b'0')
}

/// The name for a collision: `<stem>_<id>.<ext>`, then `<stem>_<id>-<n>.<ext>`.
pub fn collision_name(path: &str, item: &str, n: u32) -> String {
    let (dir, name) = match path.rsplit_once('/') {
        Some((d, n)) => (Some(d), n),
        None => (None, path),
    };
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, Some(e)),
        _ => (name, None),
    };
    let id = short_id(item);
    let suffix = if n == 0 { id } else { format!("{id}-{n}") };
    let stem = truncate_bytes(stem, MAX_COMPONENT.saturating_sub(suffix.len() + 18));
    let new = match ext {
        Some(e) => format!("{stem}_{suffix}.{e}"),
        None => format!("{stem}_{suffix}"),
    };
    match dir {
        Some(d) => format!("{d}/{new}"),
        None => new,
    }
}

/// A key to compare paths the way case-insensitive file systems do.
pub fn fold(path: &str) -> String {
    path.nfc().collect::<String>().to_lowercase()
}

/// Where Apple's renditions of an account go in the cache, relative to the
/// cache root.
pub fn cache_rendition_path(account: i64, file: i64, kind: FileKind, uti: Option<&str>) -> String {
    let ext = uti
        .and_then(extension_of_uti)
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| "bin".into());
    format!(
        "icloud/{account}/{:03}/{file}-{}.{ext}",
        file.rem_euclid(1000),
        kind.as_str()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts<'a>(filename: Option<&'a str>, kind: FileKind, uti: Option<&'a str>) -> FileFacts<'a> {
        FileFacts {
            // 2021-03-04 05:06:07 local
            local_ms: Some(1_614_834_367_000),
            filename,
            kind,
            uti,
            album: Some("Trips/2021"),
            account: "Family",
            media: MediaKind::Photo,
            live: false,
            item: "0F0F0F0F-1E1E-4D2D-8C3C-4B4B4B4B4B4B",
        }
    }

    #[test]
    fn renders_the_default_and_every_field() {
        let t = Template::default();
        let f = facts(
            Some("IMG_0001.HEIC"),
            FileKind::Original,
            Some("public.heic"),
        );
        assert_eq!(t.render(&f), "2021/03/04/IMG_0001.HEIC");
        let t = Template::parse(
            "{account}/{album}/{yy}-{mm}-{dd} {hh}{mi}{ss}/{media}-{id}-{name}.{ext}",
        )
        .unwrap();
        let r = t.render(&f);
        assert_eq!(
            r,
            format!(
                "Family/Trips_2021/21-03-04 050607/photo-{}-IMG_0001.HEIC",
                short_id(f.item)
            )
        );
    }

    #[test]
    fn files_without_a_date_go_to_one_undated_folder() {
        let mut f = facts(
            Some("IMG_0001.HEIC"),
            FileKind::Original,
            Some("public.heic"),
        );
        f.local_ms = None;
        let t = Template::default();
        assert_eq!(t.render(&f), "Undated/IMG_0001.HEIC");
        // Where earlier versions put it.
        assert_eq!(t.render_epoch(&f), "1970/01/01/IMG_0001.HEIC");
        assert_eq!(t.undated_marks(), vec!["1970", "Undated"]);
        let t = Template::parse("{account}/{yyyy}-{mm}/{dd}/{album}/{hh}{mi}_{filename}").unwrap();
        assert_eq!(t.render(&f), "Family/Undated/Trips_2021/_IMG_0001.HEIC");
        assert_eq!(
            t.render_epoch(&f),
            "Family/1970-01/01/Trips_2021/0000_IMG_0001.HEIC"
        );
        // A layout without dates puts it where it puts any other.
        let t = Template::parse("{album}/{filename}").unwrap();
        assert_eq!(t.render(&f), "Trips_2021/IMG_0001.HEIC");
        assert!(t.undated_marks().is_empty() && !t.has_date_fields());
        let t = Template::parse("{yy}/{name}-{dd}.{ext}").unwrap();
        assert_eq!(t.render(&f), "Undated/IMG_0001-.HEIC");
        assert_eq!(t.undated_marks(), vec!["70", "Undated"]);
    }

    #[test]
    fn names_each_version() {
        let t = Template::default();
        let name = |kind, uti| {
            t.render(&facts(Some("IMG_0001.HEIC"), kind, uti))
                .rsplit('/')
                .next()
                .unwrap()
                .to_owned()
        };
        assert_eq!(
            name(FileKind::LiveVideo, Some("com.apple.quicktime-movie")),
            "IMG_0001.MOV"
        );
        assert_eq!(
            name(FileKind::Full, Some("public.jpeg")),
            "IMG_0001_edited.JPG"
        );
        assert_eq!(name(FileKind::LiveVideoEdited, None), "IMG_0001_edited.MOV");
        assert_eq!(
            name(FileKind::OriginalAlt, Some("com.adobe.raw-image")),
            "IMG_0001.DNG"
        );
        assert_eq!(name(FileKind::Sidecar, None), "IMG_0001.AAE");
        // No file name: the item's id and the type's extension.
        let r = t.render(&facts(None, FileKind::Original, Some("public.png")));
        assert!(r.ends_with(".PNG") && r.len() > 11, "{r}");
    }

    #[test]
    fn rejects_bad_templates() {
        for bad in [
            "",
            "/abs/{filename}",
            "{yyyy}//{filename}",
            "{yyyy}/{nope}/{filename}",
            "{yyyy}/{mm",
            "{yyyy}/mm}/{filename}",
            "{yyyy}/{mm}",
            "../{filename}",
            "{yyyy}/./{filename}",
            "a\\b/{filename}",
        ] {
            assert!(Template::parse(bad).is_err(), "{bad:?}");
        }
        assert!(Template::parse("photos/{yyyy}/{name}.{ext}").is_ok());
    }

    #[test]
    fn record_supplied_names_cannot_escape() {
        let t = Template::parse("{album}/{filename}").unwrap();
        for evil in [
            "../../etc/passwd",
            "/etc/passwd",
            "..",
            ".",
            "a/../../b",
            "..\\..\\x",
            "C:\\Windows\\x",
            "nul\0byte",
        ] {
            let mut f = facts(Some(evil), FileKind::Original, None);
            f.album = Some(evil);
            let r = t.render(&f);
            let parts: Vec<_> = r.split('/').collect();
            assert_eq!(parts.len(), 2, "{evil:?} -> {r:?}");
            for p in parts {
                assert!(!p.is_empty() && p != "." && p != "..", "{evil:?} -> {r:?}");
                assert!(!p.starts_with('.'), "{evil:?} -> {r:?}");
                assert!(!p.contains(['\\', '\0', ':']), "{evil:?} -> {r:?}");
            }
        }
    }

    #[test]
    fn sanitizes_for_smb() {
        assert_eq!(sanitize_component("a:b*c?d\"e<f>g|h"), "a_b_c_d_e_f_g_h");
        assert_eq!(sanitize_component("trailing. . "), "trailing");
        assert_eq!(sanitize_component("  spaced  "), "spaced");
        assert_eq!(sanitize_component(".hidden"), "_hidden");
        assert_eq!(sanitize_component("..."), "_");
        assert_eq!(sanitize_component(""), "_");
        assert_eq!(sanitize_component("CON"), "_CON");
        assert_eq!(sanitize_component("com1.txt"), "_com1.txt");
        assert_eq!(sanitize_component("COM0"), "COM0");
        assert_eq!(sanitize_component("console"), "console");
        assert_eq!(sanitize_component("tab\there"), "tab_here");
        // NFD in, NFC out.
        assert_eq!(sanitize_component("Cafe\u{301}"), "Caf\u{e9}");
        // Long names keep their extension and stay within the limit.
        let long = format!("{}.HEIC", "\u{5199}".repeat(120));
        let s = sanitize_file_name(&long);
        assert!(
            s.len() <= MAX_COMPONENT && s.ends_with(".HEIC"),
            "{}",
            s.len()
        );
    }

    #[test]
    fn collision_names_and_folding() {
        let item = "ABC";
        let id = short_id(item);
        assert_eq!(
            collision_name("2021/03/IMG_1.HEIC", item, 0),
            format!("2021/03/IMG_1_{id}.HEIC")
        );
        assert_eq!(collision_name("IMG_1", item, 2), format!("IMG_1_{id}-2"));
        assert_eq!(fold("A/Caf\u{e9}.JPG"), fold("a/Cafe\u{301}.jpg"));
        assert_eq!(
            cache_rendition_path(3, 1234, FileKind::Thumb, Some("public.jpeg")),
            "icloud/3/234/1234-thumb.jpg"
        );
    }
}
