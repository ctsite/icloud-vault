//! Metadata of small synthetic files (no external tools needed).

mod common;

use common::*;
use icv_media::{FileType, MediaMetadata, read_metadata, sniff_file};

const TAKEN_UTC_MS: i64 = 1_714_528_800_000 + 250; // 2024-05-01 02:00:00.250 UTC

fn read(bytes: &[u8], name: &str) -> MediaMetadata {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(name);
    std::fs::write(&p, bytes).unwrap();
    let t = sniff_file(&p, None).unwrap();
    read_metadata(&p, t).unwrap()
}

fn assert_phone(m: &MediaMetadata) {
    assert_eq!(m.camera_make.as_deref(), Some("TestMaker"));
    assert_eq!(m.camera_model.as_deref(), Some("Test Phone 1"));
    assert_eq!(m.lens.as_deref(), Some("Back Camera 6.86mm f/1.8"));
    assert_eq!(m.f_number, Some(1.8));
    assert_eq!(m.exposure_time, Some(1.0 / 120.0));
    assert_eq!(m.iso, Some(64));
    assert_eq!(m.focal_length, Some(6.86));
    assert_eq!(m.focal_length_35mm, Some(26.0));
    let (lat, lon) = (m.latitude.unwrap(), m.longitude.unwrap());
    assert!((lat - 25.033).abs() < 1e-6, "{lat}");
    assert!((lon - 121.5654).abs() < 1e-6, "{lon}");
    assert_eq!(m.altitude, Some(12.0));
    assert_eq!(m.extra["lens_make"], "TestMaker");
    assert_eq!(m.extra["software"], "synthetic 1.0");
}

#[test]
fn jpeg_exif_with_offset() {
    let m = read(&skeleton_jpeg(4032, 3024, &ExifSpec::phone(1)), "a.jpg");
    assert_eq!(m.file_type, Some(FileType::Jpeg));
    assert_phone(&m);
    assert_eq!(m.taken_at, Some(TAKEN_UTC_MS));
    assert_eq!(m.tz_offset, Some(8 * 3600));
    assert_eq!(m.taken_local, Some(TAKEN_UTC_MS + 8 * 3_600_000));
    assert_eq!((m.width, m.height), (Some(4032), Some(3024)));
    assert_eq!(m.orientation, Some(1));
    assert_eq!(m.extra["time_source"], "exif_original");
}

#[test]
fn offset_from_gps_and_rotated_size() {
    let m = read(
        &skeleton_jpeg(4032, 3024, &ExifSpec::phone_without_offset(6)),
        "b.jpg",
    );
    assert_eq!(m.tz_offset, Some(8 * 3600));
    assert_eq!(m.taken_at, Some(TAKEN_UTC_MS));
    assert_eq!(m.extra["time_source"], "exif_original+gps");
    // Orientation 6: displayed upright, the sides swap.
    assert_eq!((m.width, m.height), (Some(3024), Some(4032)));
    let extra = m.extra_json().unwrap();
    assert_eq!(extra["orientation"], 6);
    assert_eq!(extra["taken_local"], "2024-05-01T10:00:00.250");
}

#[test]
fn naive_time_only_without_offset_or_gps() {
    let mut spec = ExifSpec::phone_without_offset(1);
    spec.gps.clear();
    let m = read(&skeleton_jpeg(100, 50, &spec), "c.jpg");
    assert_eq!(m.taken_at, None);
    assert_eq!(m.tz_offset, None);
    assert_eq!(m.taken_local, Some(TAKEN_UTC_MS + 8 * 3_600_000));
    assert_eq!(m.latitude, None);
}

#[test]
fn png_exif() {
    let m = read(&skeleton_png(1179, 2556, &ExifSpec::phone(1)), "d.png");
    assert_eq!(m.file_type, Some(FileType::Png));
    assert_phone(&m);
    assert_eq!((m.width, m.height), (Some(1179), Some(2556)));
    assert_eq!(m.taken_at, Some(TAKEN_UTC_MS));
}

#[test]
fn tiff_exif() {
    let m = read(&skeleton_tiff(640, 480, &ExifSpec::phone(8)), "e.tif");
    assert_eq!(m.file_type, Some(FileType::Tiff));
    assert_phone(&m);
    assert_eq!((m.width, m.height), (Some(480), Some(640)));
}

#[test]
fn quicktime_keys_like_a_camera_writes_them() {
    let mov = skeleton_mov(
        &[
            ("com.apple.quicktime.make", "TestMaker"),
            ("com.apple.quicktime.model", "Test Phone 1"),
            (
                "com.apple.quicktime.creationdate",
                "2024-05-01T10:00:00+0800",
            ),
            (
                "com.apple.quicktime.location.ISO6709",
                "+25.0330+121.5654+010.000/",
            ),
        ],
        3,
    );
    let m = read(&mov, "k.mov");
    assert_eq!(m.file_type, Some(FileType::Mov));
    assert_eq!(m.camera_make.as_deref(), Some("TestMaker"), "{m:?}");
    assert_eq!(m.camera_model.as_deref(), Some("Test Phone 1"));
    assert_eq!(m.taken_at, Some(1_714_528_800_000));
    assert_eq!(m.tz_offset, Some(8 * 3600));
    assert_eq!(m.duration_ms, Some(3000));
    assert!((m.latitude.unwrap() - 25.033).abs() < 1e-9);
    assert!((m.longitude.unwrap() - 121.5654).abs() < 1e-9);
    // Without the keys only the movie header is there; its zero date is
    // not a capture time.
    let m = read(&skeleton_mov(&[], 2), "l.mov");
    assert_eq!(m.taken_at, None);
    assert_eq!(m.duration_ms, Some(2000));
}

#[test]
fn dng_is_raw_with_exif() {
    let m = read(&synthetic_dng(64, 48, &ExifSpec::phone(1)), "m.dng");
    assert_eq!(m.file_type, Some(FileType::Dng));
    assert_phone(&m);
    assert_eq!(m.taken_at, Some(TAKEN_UTC_MS));
}

#[test]
fn files_without_metadata() {
    let m = read(&skeleton_jpeg(10, 20, &ExifSpec::default()), "f.jpg");
    assert_eq!(m.camera_make, None);
    assert_eq!((m.width, m.height), (Some(10), Some(20)));
    // A JPEG with no EXIF at all.
    let m = read(&[0xFF, 0xD8, 0xFF, 0xD9], "g.jpg");
    assert_eq!(m.file_type, Some(FileType::Jpeg));
    assert_eq!(m.taken_at, None);
}

#[test]
fn damaged_exif_is_not_fatal() {
    let good = skeleton_jpeg(10, 20, &ExifSpec::phone(1));
    // Cut the file inside the EXIF block, and point IFD0 past the end.
    for cut in [40usize, 120, 300] {
        let m = read(&good[..cut], "h.jpg");
        assert_eq!(m.file_type, Some(FileType::Jpeg));
    }
    let mut bad = good.clone();
    // The IFD0 offset sits 4 bytes into the TIFF header, after "Exif\0\0".
    let tiff = bad.windows(6).position(|w| w == b"Exif\0\0").unwrap() + 6;
    bad[tiff + 4..tiff + 8].copy_from_slice(&0xFFFF_FF00u32.to_le_bytes());
    let _ = read(&bad, "i.jpg");
}

#[test]
fn maps_onto_the_catalog() {
    let m = read(&skeleton_jpeg(4032, 3024, &ExifSpec::phone(6)), "j.jpg");
    // The engine stores this; the fields line up one to one.
    let row = icv_catalog::Exif {
        file: None,
        camera_make: m.camera_make.clone(),
        camera_model: m.camera_model.clone(),
        lens: m.lens.clone(),
        focal_length: m.focal_length,
        focal_length_35mm: m.focal_length_35mm,
        f_number: m.f_number,
        exposure_time: m.exposure_time,
        iso: m.iso,
        taken_at: m.taken_at,
        tz_offset: m.tz_offset,
        latitude: m.latitude,
        longitude: m.longitude,
        altitude: m.altitude,
        width: m.width,
        height: m.height,
        duration_ms: m.duration_ms,
        video_codec: m.video_codec.clone(),
        frame_rate: m.frame_rate,
        extra: m.extra_json(),
    };
    assert_eq!(row.tz_offset, Some(28_800));
    assert_eq!(row.extra.unwrap()["orientation"], 6);
}

#[test]
fn words_match_the_catalog() {
    for p in icv_media::Purpose::ALL {
        icv_catalog::Purpose::parse(p.as_str()).unwrap();
    }
    for r in icv_media::Rendition::ALL {
        icv_catalog::FileKind::parse(r.as_str()).unwrap();
    }
}

/// The two pure-Rust EXIF readers on the same synthetic files. kamadak-exif
/// reads these stills as well; nom-exif also reads WebP (see the container
/// tests) and QuickTime metadata laid out as cameras write it
/// (`quicktime_keys_like_a_camera_writes_them`), which is why it was
/// chosen. (ffmpeg writes its metadata elsewhere in the file; for such
/// videos ffprobe supplies it.)
#[test]
fn kamadak_exif_agrees_on_stills() {
    for (name, bytes) in [
        ("k.jpg", skeleton_jpeg(64, 48, &ExifSpec::phone(1))),
        ("k.png", skeleton_png(64, 48, &ExifSpec::phone(1))),
        ("k.tif", skeleton_tiff(64, 48, &ExifSpec::phone(1))),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(name);
        std::fs::write(&p, &bytes).unwrap();
        let file = std::fs::File::open(&p).unwrap();
        let exif = exif::Reader::new()
            .read_from_container(&mut std::io::BufReader::new(file))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let model = exif
            .get_field(exif::Tag::Model, exif::In::PRIMARY)
            .map(|f| f.display_value().to_string());
        assert_eq!(model.as_deref(), Some("\"Test Phone 1\""), "{name}");
        let offset = exif
            .get_field(exif::Tag::OffsetTimeOriginal, exif::In::PRIMARY)
            .map(|f| f.display_value().to_string());
        assert_eq!(offset.as_deref(), Some("\"+08:00\""), "{name}");
    }
}
