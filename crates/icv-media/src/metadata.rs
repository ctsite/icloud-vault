//! Metadata read from the files themselves: EXIF in stills, QuickTime
//! metadata in videos.
//!
//! The parsing is pure Rust ([nom-exif]): EXIF of JPEG, HEIC/HEIF/AVIF,
//! PNG, WebP, TIFF and the TIFF-based RAW formats, CR3 and RAF, and the
//! QuickTime/MP4 metadata of videos (make, model, creation date with its
//! offset, location, duration, size). Pixel sizes of stills come from their
//! headers ([imagesize]). What nom-exif does not give for videos (codec,
//! frame rate, rotation, HDR, audio) comes from ffprobe:
//! [`MediaMetadata::merge_video_probe`].
//!
//! A damaged or missing metadata block is not an error: the fields stay
//! empty and `extra.metadata_error` says what happened. A panic inside the
//! parser is caught and reported the same way.
//!
//! [nom-exif]: https://crates.io/crates/nom-exif
//! [imagesize]: https://crates.io/crates/imagesize

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime};
use nom_exif::{
    EntryValue, Exif, ExifTag, GPSInfo, MediaKind, MediaParser, MediaSource, TrackInfo,
    TrackInfoTag,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::error::{Error, Result};
use crate::ffprobe::VideoInfo;
use crate::sniff::{FileType, MediaClass};

/// What a file says about itself. The first fields are the columns of the
/// catalog's `asset_exif` table with the same names, types and units
/// (instants in milliseconds since the Unix epoch, offsets in seconds);
/// [`Self::extra_json`] is its `extra` column.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MediaMetadata {
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens: Option<String>,
    /// Millimetres.
    pub focal_length: Option<f64>,
    pub focal_length_35mm: Option<f64>,
    pub f_number: Option<f64>,
    /// Seconds.
    pub exposure_time: Option<f64>,
    pub iso: Option<i64>,
    /// The capture instant. Only set when the file gives a time zone (an
    /// EXIF offset, a GPS time to compare with, or a QuickTime date with
    /// an offset); otherwise see [`Self::taken_local`].
    pub taken_at: Option<i64>,
    /// Offset of the local capture time from UTC, in seconds.
    pub tz_offset: Option<i64>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    /// Metres above sea level.
    pub altitude: Option<f64>,
    /// Pixel size as displayed: after the EXIF orientation, or for HEIF
    /// after its `irot` box (HEIF ignores the EXIF orientation).
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_ms: Option<i64>,
    pub video_codec: Option<String>,
    pub frame_rate: Option<f64>,

    /// The local wall-clock time of capture, in milliseconds since the
    /// epoch as if it were UTC (EXIF's `DateTimeOriginal`). Together with
    /// an offset from elsewhere (iCloud's record) it gives the instant.
    pub taken_local: Option<i64>,
    /// EXIF orientation, 1–8.
    pub orientation: Option<u16>,
    /// The type found from the content.
    pub file_type: Option<FileType>,
    /// Everything else (lens make, software, exposure program, rotation,
    /// audio codec, HDR transfer, …) and how the time was found.
    pub extra: Map<String, Value>,
}

impl MediaMetadata {
    /// The catalog's `extra` column: [`Self::extra`] plus the typed fields
    /// that have no column of their own. `None` when there is nothing.
    pub fn extra_json(&self) -> Option<Value> {
        let mut m = self.extra.clone();
        if let Some(o) = self.orientation {
            m.insert("orientation".into(), json!(o));
        }
        if let Some(t) = self.taken_local {
            m.insert("taken_local".into(), json!(format_local(t)));
        }
        if let Some(t) = self.file_type {
            m.insert("file_type".into(), json!(t.as_str()));
        }
        (!m.is_empty()).then_some(Value::Object(m))
    }

    /// Adds what ffprobe found about a video: codec, frame rate, length,
    /// displayed size, and in `extra` the rotation, audio, bit depth,
    /// colour transfer and container. Fills make, model, creation date and
    /// location from the container tags where the parser found none.
    pub fn merge_video_probe(&mut self, v: &VideoInfo) {
        if v.video_codec.is_some() {
            self.video_codec.clone_from(&v.video_codec);
        }
        if v.frame_rate.is_some() {
            self.frame_rate = v.frame_rate;
        }
        if v.duration_ms.is_some() {
            self.duration_ms = v.duration_ms;
        }
        if let Some((w, h)) = v.display_size() {
            self.width = Some(i64::from(w));
            self.height = Some(i64::from(h));
        }
        let mut put = |k: &str, val: Value| {
            if !val.is_null() {
                self.extra.insert(k.into(), val);
            }
        };
        put("rotation", json!(v.rotation));
        put("container", json!(v.container));
        put("video_profile", json!(v.profile));
        put("pix_fmt", json!(v.pix_fmt));
        put("bit_depth", json!(v.bit_depth));
        put("color_transfer", json!(v.color_transfer));
        put("color_primaries", json!(v.color_primaries));
        put("hdr", json!(v.is_hdr()));
        put("audio_codec", json!(v.audio_codec));
        put("audio_channels", json!(v.audio_channels));
        put("bit_rate", json!(v.bit_rate));
        let tag = |k: &str| {
            v.tags
                .get(k)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        if self.camera_make.is_none() {
            self.camera_make = tag("com.apple.quicktime.make").or_else(|| tag("make"));
        }
        if self.camera_model.is_none() {
            self.camera_model = tag("com.apple.quicktime.model").or_else(|| tag("model"));
        }
        if self.latitude.is_none()
            && let Some((lat, lon, alt)) = tag("com.apple.quicktime.location.iso6709")
                .or_else(|| tag("location"))
                .as_deref()
                .and_then(parse_iso6709)
        {
            self.latitude = Some(lat);
            self.longitude = Some(lon);
            self.altitude = alt;
        }
        // A date with its offset beats a bare UTC one.
        if self.tz_offset.is_none() {
            if let Some(dt) = tag("com.apple.quicktime.creationdate")
                .as_deref()
                .and_then(parse_qt_date)
                .filter(plausible)
            {
                self.set_aware_time(dt, "quicktime_creationdate");
            } else if self.taken_at.is_none()
                && let Some(dt) = tag("creation_time")
                    .as_deref()
                    .and_then(parse_qt_date)
                    .filter(plausible)
            {
                self.taken_at = Some(dt.timestamp_millis());
                self.extra
                    .insert("time_source".into(), json!("container_utc"));
            }
        }
    }

    fn set_aware_time(&mut self, dt: DateTime<FixedOffset>, source: &str) {
        let offset = i64::from(dt.offset().local_minus_utc());
        self.taken_at = Some(dt.timestamp_millis());
        self.tz_offset = Some(offset);
        self.taken_local = Some(dt.naive_local().and_utc().timestamp_millis());
        self.extra.insert("time_source".into(), json!(source));
    }
}

/// Reads what the file says about itself, without external tools.
/// `file_type` is the sniffed type ([`crate::sniff::sniff_file`]).
pub fn read_metadata(path: &Path, file_type: FileType) -> Result<MediaMetadata> {
    let mut m = MediaMetadata {
        file_type: Some(file_type),
        ..Default::default()
    };
    std::fs::metadata(path).map_err(|e| Error::io(path, e))?;
    match file_type.class() {
        MediaClass::Image | MediaClass::Raw => {
            if file_type.class() == MediaClass::Image
                && let Ok(size) = imagesize::size(path)
            {
                m.width = i64::try_from(size.width).ok();
                m.height = i64::try_from(size.height).ok();
            }
            match guarded(|| parse_exif(path)) {
                Ok(Some(exif)) => apply_exif(&mut m, &exif),
                Ok(None) => {}
                Err(e) => {
                    m.extra.insert("metadata_error".into(), json!(e));
                }
            }
            if file_type.class() == MediaClass::Raw && m.width.is_none() {
                // RAW headers describe embedded previews; the EXIF size is
                // the sensor's output, when given.
                m.extra.insert("size_source".into(), json!("unknown"));
            }
            // HEIF sizes come rotated by the `irot` box already, and HEIF
            // decoders follow that box, not the EXIF orientation.
            let heif = matches!(file_type, FileType::Heic | FileType::Heif | FileType::Avif);
            if !heif
                && matches!(m.orientation, Some(5..=8))
                && let (Some(w), Some(h)) = (m.width, m.height)
            {
                m.width = Some(h);
                m.height = Some(w);
            }
        }
        MediaClass::Video => match guarded(|| parse_track(path)) {
            Ok(Some(track)) => apply_track(&mut m, &track),
            Ok(None) => {}
            Err(e) => {
                m.extra.insert("metadata_error".into(), json!(e));
            }
        },
        MediaClass::Unknown => {
            return Err(Error::UnsupportedFile(format!(
                "{} is not a photo or video",
                path.display()
            )));
        }
    }
    Ok(m)
}

/// Runs a parser, turning a panic into an error message.
fn guarded<T>(
    f: impl FnOnce() -> std::result::Result<T, String>,
) -> std::result::Result<T, String> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(p) => Err(format!(
            "parser panicked: {}",
            p.downcast_ref::<&str>()
                .map(|s| (*s).to_string())
                .or_else(|| p.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown".into())
        )),
    }
}

fn parse_exif(path: &Path) -> std::result::Result<Option<Exif>, String> {
    let ms = MediaSource::open(path).map_err(|e| e.to_string())?;
    if ms.kind() != MediaKind::Image {
        return Ok(None);
    }
    match MediaParser::new().parse_exif(ms) {
        Ok(iter) => Ok(Some(iter.into())),
        Err(nom_exif::Error::ExifNotFound | nom_exif::Error::UnsupportedFormat) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn parse_track(path: &Path) -> std::result::Result<Option<TrackInfo>, String> {
    let ms = MediaSource::open(path).map_err(|e| e.to_string())?;
    if ms.kind() != MediaKind::Track {
        return Ok(None);
    }
    match MediaParser::new().parse_track(ms) {
        Ok(t) => Ok(Some(t)),
        Err(nom_exif::Error::TrackNotFound | nom_exif::Error::UnsupportedFormat) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn text(v: Option<&EntryValue>) -> Option<String> {
    let s = v?
        .as_str()?
        .trim_matches(|c: char| c == '\0' || c.is_whitespace());
    (!s.is_empty()).then(|| s.to_string())
}

fn float(v: Option<&EntryValue>) -> Option<f64> {
    let v = v?;
    let f = v
        .try_as_float()
        .or_else(|| v.as_urational_slice()?.first()?.to_f64())
        .or_else(|| v.as_u16_slice()?.first().map(|x| f64::from(*x)))?;
    f.is_finite().then_some(f)
}

fn integer(v: Option<&EntryValue>) -> Option<i64> {
    let v = v?;
    v.try_as_integer()
        .or_else(|| v.as_u16_slice()?.first().map(|x| i64::from(*x)))
        .or_else(|| v.as_u32_slice()?.first().map(|x| i64::from(*x)))
}

fn apply_exif(m: &mut MediaMetadata, exif: &Exif) {
    m.camera_make = text(exif.get(ExifTag::Make));
    m.camera_model = text(exif.get(ExifTag::Model));
    m.lens = text(exif.get(ExifTag::LensModel));
    m.focal_length = float(exif.get(ExifTag::FocalLength)).filter(|f| *f > 0.0);
    m.focal_length_35mm = float(exif.get(ExifTag::FocalLengthIn35mmFilm)).filter(|f| *f > 0.0);
    m.f_number = float(exif.get(ExifTag::FNumber)).filter(|f| *f > 0.0);
    m.exposure_time = float(exif.get(ExifTag::ExposureTime)).filter(|f| *f > 0.0);
    m.iso = integer(exif.get(ExifTag::ISOSpeedRatings)).filter(|i| *i > 0);
    m.orientation = integer(exif.get(ExifTag::Orientation))
        .and_then(|o| u16::try_from(o).ok())
        .filter(|o| (1..=8).contains(o));
    if m.width.is_none() {
        m.width = integer(exif.get(ExifTag::ExifImageWidth)).filter(|w| *w > 0);
        m.height = integer(exif.get(ExifTag::ExifImageHeight)).filter(|h| *h > 0);
    }

    let mut put = |k: &str, v: Option<Value>| {
        if let Some(v) = v {
            m.extra.insert(k.into(), v);
        }
    };
    put(
        "lens_make",
        text(exif.get(ExifTag::LensMake)).map(Value::from),
    );
    put(
        "software",
        text(exif.get(ExifTag::Software)).map(Value::from),
    );
    put(
        "exposure_program",
        integer(exif.get(ExifTag::ExposureProgram)).map(Value::from),
    );
    put(
        "exposure_bias",
        float(exif.get(ExifTag::ExposureBiasValue)).map(Value::from),
    );
    put(
        "metering_mode",
        integer(exif.get(ExifTag::MeteringMode)).map(Value::from),
    );
    put("flash", integer(exif.get(ExifTag::Flash)).map(Value::from));
    put(
        "color_space",
        integer(exif.get(ExifTag::ColorSpace)).map(Value::from),
    );

    if let Some(gps) = exif.gps_info() {
        apply_gps(m, gps);
    }
    let gps_utc = gps_time(exif);

    let original = exif
        .get(ExifTag::DateTimeOriginal)
        .and_then(EntryValue::as_datetime)
        .map(|d| (d, "exif_original"))
        .or_else(|| {
            exif.get(ExifTag::CreateDate)
                .and_then(EntryValue::as_datetime)
                .map(|d| (d, "exif_digitized"))
        });
    let subsec_ms = text(exif.get(ExifTag::SubSecTimeOriginal))
        .and_then(|s| subsec_millis(&s))
        .unwrap_or(0);
    match original {
        Some((nom_exif::ExifDateTime::Aware(dt), source)) => {
            let dt = dt + chrono::Duration::milliseconds(subsec_ms);
            m.set_aware_time(dt, source);
        }
        Some((nom_exif::ExifDateTime::Naive(ndt), source)) => {
            let local = ndt.and_utc().timestamp_millis() + subsec_ms;
            m.taken_local = Some(local);
            m.extra.insert("time_source".into(), json!(source));
            if let Some(utc) = gps_utc
                && let Some(offset) = offset_from_gps(local, utc)
            {
                m.tz_offset = Some(offset);
                m.taken_at = Some(local - offset * 1000);
                m.extra
                    .insert("time_source".into(), json!(format!("{source}+gps")));
            }
        }
        None => {}
    }
}

fn apply_gps(m: &mut MediaMetadata, gps: &GPSInfo) {
    let (Some(lat), Some(lon)) = (gps.latitude_decimal(), gps.longitude_decimal()) else {
        return;
    };
    // (0, 0) is what writers leave when there was no fix.
    let valid = lat.is_finite()
        && lon.is_finite()
        && lat.abs() <= 90.0
        && lon.abs() <= 180.0
        && !(lat == 0.0 && lon == 0.0);
    if valid {
        m.latitude = Some(lat);
        m.longitude = Some(lon);
        m.altitude = gps.altitude_meters().filter(|a| a.is_finite());
    }
}

/// The GPS time of the fix, in milliseconds since the epoch.
fn gps_time(exif: &Exif) -> Option<i64> {
    let date = text(exif.get(ExifTag::GPSDateStamp))?;
    let date = NaiveDate::parse_from_str(date.trim(), "%Y:%m:%d").ok()?;
    let hms = exif.get(ExifTag::GPSTimeStamp)?.as_urational_slice()?;
    if hms.len() < 3 {
        return None;
    }
    let secs = hms[0].to_f64()? * 3600.0 + hms[1].to_f64()? * 60.0 + hms[2].to_f64()?;
    if !(0.0..86_400.0).contains(&secs) {
        return None;
    }
    let day = date.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis();
    Some(day + (secs * 1000.0).round() as i64)
}

/// The time zone offset (seconds, a multiple of 15 minutes) that makes a
/// local time agree with a UTC time, if they are close enough to be the
/// same moment (GPS fixes can be some minutes older than the photo).
fn offset_from_gps(local_ms: i64, utc_ms: i64) -> Option<i64> {
    let diff = local_ms - utc_ms;
    let quarter = 15 * 60 * 1000;
    let rounded = (diff as f64 / quarter as f64).round() as i64 * quarter;
    let ok = (diff - rounded).abs() <= 5 * 60 * 1000 && rounded.abs() <= 14 * 3600 * 1000;
    ok.then_some(rounded / 1000)
}

/// `"123"` → 123 ms, `"5"` → 500 ms.
fn subsec_millis(s: &str) -> Option<i64> {
    let digits: String = s.chars().take_while(char::is_ascii_digit).take(3).collect();
    if digits.is_empty() {
        return None;
    }
    let n: i64 = digits.parse().ok()?;
    Some(n * 10_i64.pow(3 - digits.len() as u32))
}

fn apply_track(m: &mut MediaMetadata, t: &TrackInfo) {
    m.camera_make = text(t.get(TrackInfoTag::Make));
    m.camera_model = text(t.get(TrackInfoTag::Model));
    m.duration_ms = integer(t.get(TrackInfoTag::DurationMs)).filter(|d| *d >= 0);
    m.width = integer(t.get(TrackInfoTag::Width)).filter(|w| *w > 0);
    m.height = integer(t.get(TrackInfoTag::Height)).filter(|h| *h > 0);
    if let Some(s) = text(t.get(TrackInfoTag::Software)) {
        m.extra.insert("software".into(), json!(s));
    }
    if let Some(gps) = t.gps_info() {
        apply_gps(m, gps);
    }
    if let Some(dt) = t
        .get(TrackInfoTag::CreateDate)
        .and_then(EntryValue::as_datetime)
        .and_then(|d| d.aware())
        .filter(plausible)
    {
        if dt.offset().local_minus_utc() == 0 {
            // The movie header's UTC time, or a QuickTime date in UTC:
            // the instant is right, the local offset is unknown.
            m.taken_at = Some(dt.timestamp_millis());
            m.extra.insert("time_source".into(), json!("container_utc"));
        } else {
            m.set_aware_time(dt, "quicktime_creationdate");
        }
    }
}

/// Whether a container date can be a capture time: writers that do not
/// know it leave zero, which reads as 1904-01-01 (the QuickTime epoch) or
/// 1970-01-01.
fn plausible(dt: &DateTime<FixedOffset>) -> bool {
    dt.timestamp() > 86_400
}

/// `+25.0330+121.5654+010.000/` (decimal degrees) → latitude, longitude
/// and altitude.
pub(crate) fn parse_iso6709(s: &str) -> Option<(f64, f64, Option<f64>)> {
    let s = s.trim().trim_end_matches('/');
    let mut parts = Vec::new();
    let mut start = None;
    for (i, c) in s.char_indices() {
        if c == '+' || c == '-' {
            if let Some(st) = start {
                parts.push(&s[st..i]);
            }
            start = Some(i);
        }
    }
    parts.push(&s[start?..]);
    let num = |p: &str| p.parse::<f64>().ok().filter(|f| f.is_finite());
    let lat = num(parts.first()?)?;
    let lon = num(parts.get(1)?)?;
    let alt = parts.get(2).and_then(|p| num(p));
    (lat.abs() <= 90.0 && lon.abs() <= 180.0 && !(lat == 0.0 && lon == 0.0))
        .then_some((lat, lon, alt))
}

/// A QuickTime or container date: RFC 3339 or `2024-05-01T10:00:00+0800`.
pub(crate) fn parse_qt_date(s: &str) -> Option<DateTime<FixedOffset>> {
    let s = s.trim();
    DateTime::parse_from_rfc3339(s)
        .ok()
        .or_else(|| DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%z").ok())
        .or_else(|| DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f%z").ok())
}

fn format_local(ms: i64) -> String {
    DateTime::from_timestamp_millis(ms)
        .map(|d| d.naive_utc())
        .map(|n: NaiveDateTime| n.format("%Y-%m-%dT%H:%M:%S%.3f").to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso6709() {
        assert_eq!(
            parse_iso6709("+25.0330+121.5654+010.000/"),
            Some((25.033, 121.5654, Some(10.0)))
        );
        assert_eq!(
            parse_iso6709("-33.8688+151.2093/"),
            Some((-33.8688, 151.2093, None))
        );
        assert_eq!(parse_iso6709("+00.0000+000.0000/"), None);
        assert_eq!(parse_iso6709("garbage"), None);
        assert_eq!(parse_iso6709("+95.0+10.0/"), None);
    }

    #[test]
    fn quicktime_dates() {
        let d = parse_qt_date("2024-05-01T10:00:00+0800").unwrap();
        assert_eq!(d.offset().local_minus_utc(), 8 * 3600);
        assert_eq!(d.timestamp(), 1_714_528_800);
        assert!(parse_qt_date("2024-05-01T02:00:00.000000Z").is_some());
        assert!(parse_qt_date("yesterday").is_none());
    }

    #[test]
    fn gps_offsets() {
        let h = 3_600_000;
        assert_eq!(offset_from_gps(10 * h, 2 * h), Some(8 * 3600));
        // The fix is three minutes old.
        assert_eq!(offset_from_gps(10 * h, 2 * h - 180_000), Some(8 * 3600));
        assert_eq!(
            offset_from_gps(10 * h + 30 * 60_000, 5 * h),
            Some(5 * 3600 + 1800)
        );
        assert_eq!(offset_from_gps(10 * h, 10 * h + 7 * 60_000), None);
        assert_eq!(offset_from_gps(30 * h, 0), None);
    }

    #[test]
    fn zero_container_dates_are_ignored() {
        assert!(!plausible(&parse_qt_date("1904-01-01T00:00:00Z").unwrap()));
        assert!(!plausible(&parse_qt_date("1970-01-01T00:00:00Z").unwrap()));
        assert!(plausible(&parse_qt_date("2024-05-01T02:00:00Z").unwrap()));
        let mut v = VideoInfo::default();
        v.tags
            .insert("creation_time".into(), "1904-01-01T00:00:00.000000Z".into());
        let mut m = MediaMetadata::default();
        m.merge_video_probe(&v);
        assert_eq!(m.taken_at, None);
        // A UTC time from the parser is replaced by a date with an offset.
        v.tags.insert(
            "com.apple.quicktime.creationdate".into(),
            "2024-05-01T10:00:00+0800".into(),
        );
        let mut m = MediaMetadata {
            taken_at: Some(1_714_528_800_000),
            ..Default::default()
        };
        m.merge_video_probe(&v);
        assert_eq!(m.tz_offset, Some(28_800));
    }

    #[test]
    fn subseconds() {
        assert_eq!(subsec_millis("123"), Some(123));
        assert_eq!(subsec_millis("5"), Some(500));
        assert_eq!(subsec_millis("04567"), Some(45));
        assert_eq!(subsec_millis(" "), None);
    }

    #[test]
    fn merges_a_video_probe() {
        let mut v = VideoInfo {
            container: "mov,mp4,m4a,3gp,3g2,mj2".into(),
            duration_ms: Some(3000),
            width: Some(1920),
            height: Some(1080),
            rotation: 90,
            video_codec: Some("hevc".into()),
            frame_rate: Some(30.0),
            color_transfer: Some("arib-std-b67".into()),
            ..Default::default()
        };
        v.tags
            .insert("com.apple.quicktime.make".into(), "Apple".into());
        v.tags.insert(
            "com.apple.quicktime.location.iso6709".into(),
            "+25.0330+121.5654+010.000/".into(),
        );
        v.tags.insert(
            "com.apple.quicktime.creationdate".into(),
            "2024-05-01T10:00:00+0800".into(),
        );
        let mut m = MediaMetadata::default();
        m.merge_video_probe(&v);
        assert_eq!((m.width, m.height), (Some(1080), Some(1920)));
        assert_eq!(m.video_codec.as_deref(), Some("hevc"));
        assert_eq!(m.camera_make.as_deref(), Some("Apple"));
        assert_eq!(m.latitude, Some(25.033));
        assert_eq!(m.tz_offset, Some(8 * 3600));
        assert_eq!(m.taken_at, Some(1_714_528_800_000));
        assert_eq!(m.taken_local, Some(1_714_528_800_000 + 8 * 3_600_000));
        let extra = m.extra_json().unwrap();
        assert_eq!(extra["hdr"], json!(true));
        assert_eq!(extra["rotation"], json!(90));
        assert_eq!(extra["taken_local"], json!("2024-05-01T10:00:00.000"));
    }

    #[test]
    fn unknown_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x");
        std::fs::write(&p, b"hello").unwrap();
        assert!(read_metadata(&p, FileType::Unknown).is_err());
        assert!(read_metadata(&dir.path().join("missing"), FileType::Jpeg).is_err());
    }

    #[test]
    fn panics_become_errors() {
        let r: std::result::Result<(), String> = guarded(|| panic!("boom"));
        assert_eq!(r.unwrap_err(), "parser panicked: boom");
    }
}
