//! Decoding of the `…Enc` fields of photo records.
//!
//! Despite the name, on an account without Advanced Data Protection these
//! fields arrive in clear: the JSON holds base64 (type `ENCRYPTED_BYTES`) of
//! either UTF-8 text (names, captions) or a binary property list (keywords,
//! location, small numbers). With Advanced Data Protection they would be
//! encrypted with keys the web service does not have.

use std::io::Cursor;

use super::wire::Record;

/// A field decoded as UTF-8 text. Empty text counts as absent.
pub fn text(record: &Record, field: &str) -> Option<String> {
    let bytes = record.bytes(field)?;
    let text = String::from_utf8(bytes).ok()?;
    (!text.is_empty()).then_some(text)
}

/// A field decoded as a binary (or XML) property list.
pub fn plist(record: &Record, field: &str) -> Option<plist::Value> {
    let bytes = record.bytes(field)?;
    plist::Value::from_reader(Cursor::new(bytes)).ok()
}

/// A property-list integer field (for example `CPLPerson.detectionTypeEnc`).
pub fn plist_int(record: &Record, field: &str) -> Option<i64> {
    match plist(record, field)? {
        plist::Value::Integer(i) => i.as_signed(),
        plist::Value::Boolean(b) => Some(i64::from(b)),
        _ => None,
    }
}

/// `keywordsEnc`: a property-list array of strings.
pub fn keywords(record: &Record) -> Vec<String> {
    match plist(record, "keywordsEnc") {
        Some(plist::Value::Array(items)) => items
            .into_iter()
            .filter_map(plist::Value::into_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// Where a photo was taken.
#[derive(Debug, Clone, PartialEq)]
pub struct Location {
    pub latitude: f64,
    pub longitude: f64,
    /// Metres above sea level.
    pub altitude: Option<f64>,
    /// Metres per second.
    pub speed: Option<f64>,
    /// When the position was taken, in seconds since the Unix epoch.
    pub timestamp: Option<f64>,
}

/// The location of an asset: `locationV2Enc`, then `locationEnc` (property
/// lists with `lat`, `lon`, `alt`, …), then the plain `locationLatitude` and
/// `locationLongitude` fields.
pub fn location(record: &Record) -> Option<Location> {
    ["locationV2Enc", "locationEnc"]
        .into_iter()
        .find_map(|field| location_plist(record, field))
        .or_else(|| {
            valid(Location {
                latitude: record.float("locationLatitude")?,
                longitude: record.float("locationLongitude")?,
                altitude: None,
                speed: None,
                timestamp: None,
            })
        })
}

fn location_plist(record: &Record, field: &str) -> Option<Location> {
    let plist::Value::Dictionary(dict) = plist(record, field)? else {
        return None;
    };
    let number = |key: &str| match dict.get(key)? {
        plist::Value::Real(r) => Some(*r),
        plist::Value::Integer(i) => i.as_signed().map(|v| v as f64),
        _ => None,
    };
    let timestamp = match dict.get("timestamp") {
        Some(plist::Value::Date(d)) => std::time::SystemTime::from(*d)
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs_f64()),
        _ => None,
    };
    valid(Location {
        latitude: number("lat")?,
        longitude: number("lon")?,
        altitude: number("alt").filter(|a| a.is_finite()),
        speed: number("speed").filter(|s| s.is_finite() && *s >= 0.0),
        timestamp,
    })
}

fn valid(location: Location) -> Option<Location> {
    let ok = location.latitude.is_finite()
        && location.longitude.is_finite()
        && (-90.0..=90.0).contains(&location.latitude)
        && (-180.0..=180.0).contains(&location.longitude);
    ok.then_some(location)
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as BASE64;
    use serde_json::json;

    use super::*;

    fn record(fields: serde_json::Value) -> Record {
        serde_json::from_value(
            json!({"recordName": "x", "recordType": "CPLAsset", "fields": fields}),
        )
        .unwrap()
    }

    fn bplist(value: plist::Value) -> String {
        let mut out = Vec::new();
        value.to_writer_binary(&mut out).unwrap();
        BASE64.encode(out)
    }

    #[test]
    fn decodes_text() {
        let r = record(json!({
            "captionEnc": {"type": "ENCRYPTED_BYTES", "value": BASE64.encode("Café au lait".as_bytes())},
            "plain": {"type": "STRING", "value": "as is"},
            "empty": {"type": "ENCRYPTED_BYTES", "value": ""},
            "bad": {"type": "ENCRYPTED_BYTES", "value": "%%%"},
        }));
        assert_eq!(text(&r, "captionEnc").as_deref(), Some("Café au lait"));
        assert_eq!(text(&r, "plain").as_deref(), Some("as is"));
        assert_eq!(text(&r, "empty"), None);
        assert_eq!(text(&r, "bad"), None);
        assert_eq!(text(&r, "missing"), None);
    }

    #[test]
    fn decodes_keywords_and_numbers() {
        let r = record(json!({
            "keywordsEnc": {"type": "ENCRYPTED_BYTES", "value": bplist(plist::Value::Array(vec![
                "harbour".into(), "Zürich".into()]))},
            "detectionTypeEnc": {"type": "ENCRYPTED_BYTES", "value": bplist(1.into())},
        }));
        assert_eq!(keywords(&r), vec!["harbour", "Zürich"]);
        assert_eq!(plist_int(&r, "detectionTypeEnc"), Some(1));
        assert!(keywords(&record(json!({}))).is_empty());
    }

    #[test]
    fn decodes_locations_in_order_of_preference() {
        let mut dict = plist::Dictionary::new();
        dict.insert("lat".into(), plist::Value::Real(12.5));
        dict.insert("lon".into(), plist::Value::Real(-45.25));
        dict.insert("alt".into(), plist::Value::Real(8.0));
        dict.insert("speed".into(), plist::Value::Real(-1.0));
        let r = record(json!({
            "locationV2Enc": {"type": "ENCRYPTED_BYTES", "value": bplist(plist::Value::Dictionary(dict))},
            "locationLatitude": {"type": "DOUBLE", "value": 1.0},
            "locationLongitude": {"type": "DOUBLE", "value": 2.0},
        }));
        let loc = location(&r).unwrap();
        assert_eq!(
            (loc.latitude, loc.longitude, loc.altitude),
            (12.5, -45.25, Some(8.0))
        );
        assert_eq!(loc.speed, None, "a negative speed means unknown");

        let plain = record(json!({
            "locationLatitude": {"type": "DOUBLE", "value": 1.0},
            "locationLongitude": {"type": "DOUBLE", "value": 2.0},
        }));
        assert_eq!(location(&plain).unwrap().longitude, 2.0);

        let out_of_range = record(json!({
            "locationLatitude": {"type": "DOUBLE", "value": 91.0},
            "locationLongitude": {"type": "DOUBLE", "value": 2.0},
        }));
        assert_eq!(location(&out_of_range), None);
    }
}
