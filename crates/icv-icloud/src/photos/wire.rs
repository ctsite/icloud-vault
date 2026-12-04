//! The JSON that CloudKit's web service (`ckdatabasews`) sends and accepts.
//!
//! Every response type tolerates unknown fields, and records keep their raw
//! fields, because Apple changes the schema without notice. Typed views over
//! the photo record types are in [`super::records`].

use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

/// The zone of the user's own photo library.
pub const PRIMARY_ZONE: &str = "PrimarySync";
/// Prefix of the zone of an iCloud Shared Photo Library.
pub const SHARED_LIBRARY_ZONE_PREFIX: &str = "SharedSync-";
/// Prefix of the zones that accounts which own shared albums have (other
/// clients have seen them since late 2026). Library queries fail in them:
/// they hold no album index.
pub const SHARED_COLLECTION_ZONE_PREFIX: &str = "SharedCollection-";

/// Identifies a CloudKit zone. Requests need only `zoneName`; the web client
/// sends back the whole id it received.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneId {
    pub zone_name: String,
    /// The zone owner's user record name (`_` followed by hex). Identifies
    /// the Apple account; keep it out of logs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_record_name: Option<String>,
    /// `REGULAR_CUSTOM_ZONE` for the photo zones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone_type: Option<String>,
}

/// What a zone holds, judged by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoneKind {
    /// `PrimarySync`: the user's own library.
    PrimaryLibrary,
    /// `SharedSync-<UUID>`: an iCloud Shared Photo Library.
    SharedLibrary,
    /// `SharedCollection-<UUID>`: a zone that comes with shared albums. Not
    /// a photo library.
    SharedCollection,
    /// Anything else, for example the zones of other Apple apps.
    Other,
}

impl ZoneId {
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            zone_name: name.into(),
            owner_record_name: None,
            zone_type: None,
        }
    }

    pub fn primary() -> Self {
        Self::named(PRIMARY_ZONE)
    }

    pub fn kind(&self) -> ZoneKind {
        if self.zone_name == PRIMARY_ZONE {
            ZoneKind::PrimaryLibrary
        } else if self.zone_name.starts_with(SHARED_LIBRARY_ZONE_PREFIX) {
            ZoneKind::SharedLibrary
        } else if self.zone_name.starts_with(SHARED_COLLECTION_ZONE_PREFIX) {
            ZoneKind::SharedCollection
        } else {
            ZoneKind::Other
        }
    }

    /// Whether the zone is a photo library (primary or shared).
    pub fn is_library(&self) -> bool {
        match self.kind() {
            ZoneKind::PrimaryLibrary | ZoneKind::SharedLibrary => true,
            ZoneKind::SharedCollection | ZoneKind::Other => false,
        }
    }
}

impl fmt::Debug for ZoneId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ZoneId")
            .field("zone_name", &self.zone_name)
            .field(
                "owner_record_name",
                &self.owner_record_name.as_ref().map(|_| "<set>"),
            )
            .field("zone_type", &self.zone_type)
            .finish()
    }
}

/// A position in a zone's (or the database's) change history. Opaque; it
/// can be stored and reused across sessions. Zone tokens and database
/// tokens are different kinds and are not interchangeable.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SyncToken(String);

impl SyncToken {
    pub fn new(token: impl Into<String>) -> Self {
        Self(token.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SyncToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SyncToken(<{} bytes>)", self.0.len())
    }
}

/// An error CloudKit reports in a response body, at the top level, per
/// zone or per record.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerError {
    #[serde(default)]
    pub server_error_code: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    /// Seconds to wait, sent with `THROTTLED`.
    #[serde(default)]
    pub retry_after: Option<u64>,
}

/// One zone as `zones/list` or `changes/database` returns it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Zone {
    #[serde(rename = "zoneID")]
    pub zone_id: ZoneId,
    /// Present in `changes/database` responses.
    #[serde(default)]
    pub sync_token: Option<SyncToken>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub deleted: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ZoneList {
    #[serde(default)]
    pub zones: Vec<Zone>,
}

/// Body of `changes/database`. Without a token Apple lists every zone.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseChangesRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_token: Option<SyncToken>,
}

/// Response of `changes/database`: the zones that changed since the token.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseChanges {
    #[serde(default)]
    pub sync_token: Option<SyncToken>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub more_coming: bool,
    #[serde(default)]
    pub zones: Vec<Zone>,
}

/// Body of `changes/zone`.
#[derive(Debug, Clone, Serialize)]
pub struct ZoneChangesRequest {
    pub zones: Vec<ZoneChangesQuery>,
}

/// One zone of a `changes/zone` request. A missing token asks for the
/// zone's whole history; an empty string is not the same thing (Apple
/// treats it as already caught up), so "no token" must be `None`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneChangesQuery {
    #[serde(rename = "zoneID")]
    pub zone_id: ZoneId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_token: Option<SyncToken>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub results_limit: Option<u32>,
    /// Restricts the fields returned. Leave unset to get every field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desired_keys: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ZoneChangesResponse {
    #[serde(default)]
    pub zones: Vec<ZoneChanges>,
}

/// One page of a zone's changes.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneChanges {
    #[serde(rename = "zoneID")]
    pub zone_id: ZoneId,
    /// The position after this page. Store it once the page is processed.
    #[serde(default)]
    pub sync_token: Option<SyncToken>,
    /// More changes follow. A page can be empty and still have this set.
    #[serde(default, deserialize_with = "null_as_default")]
    pub more_coming: bool,
    #[serde(default)]
    pub records: Vec<Record>,
    #[serde(flatten)]
    pub error: ServerError,
}

/// A typed value, as used in query filters.
#[derive(Debug, Clone, Serialize)]
pub struct TypedValue {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub value: Value,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    pub field_name: String,
    pub comparator: &'static str,
    pub field_value: TypedValue,
}

impl Filter {
    pub fn equals_int(field: &str, value: i64) -> Self {
        Self {
            field_name: field.into(),
            comparator: "EQUALS",
            field_value: TypedValue {
                kind: "INT64",
                value: value.into(),
            },
        }
    }

    pub fn equals_string(field: &str, value: &str) -> Self {
        Self {
            field_name: field.into(),
            comparator: "EQUALS",
            field_value: TypedValue {
                kind: "STRING",
                value: value.into(),
            },
        }
    }

    pub fn in_strings(field: &str, values: &[&str]) -> Self {
        Self {
            field_name: field.into(),
            comparator: "IN",
            field_value: TypedValue {
                kind: "STRING_LIST",
                value: values.iter().map(|v| Value::from(*v)).collect(),
            },
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Query {
    /// For the photo library this names a server-side index such as
    /// `CPLAssetAndMasterByAssetDateWithoutHiddenOrDeleted`, not a record type.
    pub record_type: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub filter_by: Vec<Filter>,
}

/// Body of `records/query`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryRequest {
    pub query: Query,
    #[serde(rename = "zoneID", skip_serializing_if = "Option::is_none")]
    pub zone_id: Option<ZoneId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desired_keys: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub results_limit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continuation_marker: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone_wide: Option<bool>,
}

impl QueryRequest {
    pub fn new(zone: ZoneId, record_type: impl Into<String>) -> Self {
        Self {
            query: Query {
                record_type: record_type.into(),
                filter_by: Vec::new(),
            },
            zone_id: Some(zone),
            desired_keys: None,
            results_limit: None,
            continuation_marker: None,
            zone_wide: None,
        }
    }

    pub fn filter(mut self, filter: Filter) -> Self {
        self.query.filter_by.push(filter);
        self
    }
}

/// Response of `records/query` and of each entry of a batch query.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryResponse {
    #[serde(default)]
    pub records: Vec<Record>,
    /// Present while more results follow; valid only with the same query.
    #[serde(default)]
    pub continuation_marker: Option<String>,
    /// The zone's current change token (sent when the request asks for it
    /// with `getCurrentSyncToken=true`).
    #[serde(default)]
    pub sync_token: Option<SyncToken>,
    #[serde(flatten)]
    pub error: ServerError,
}

#[derive(Debug, Clone, Serialize)]
pub struct BatchQueryRequest {
    pub batch: Vec<QueryRequest>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BatchQueryResponse {
    #[serde(default)]
    pub batch: Vec<QueryResponse>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LookupName {
    pub record_name: String,
}

/// Body of `records/lookup`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LookupRequest {
    pub records: Vec<LookupName>,
    #[serde(rename = "zoneID")]
    pub zone_id: ZoneId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desired_keys: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LookupResponse {
    #[serde(default)]
    pub records: Vec<Record>,
}

/// `created` / `modified` of a record.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordStamp {
    /// Milliseconds since the Unix epoch.
    #[serde(default)]
    pub timestamp: Option<i64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One CloudKit record. `fields` keeps Apple's raw JSON (`{"value": …,
/// "type": …}` per field) so nothing is lost; use the accessors or the
/// views in [`super::records`] to read it.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    #[serde(default)]
    pub record_name: String,
    /// `None` for a record that was deleted for good.
    #[serde(default)]
    pub record_type: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub fields: Map<String, Value>,
    #[serde(default)]
    pub record_change_tag: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<RecordStamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<RecordStamp>,
    #[serde(rename = "zoneID", default, skip_serializing_if = "Option::is_none")]
    pub zone_id: Option<ZoneId>,
    /// Set on a record-level error, for example in a lookup of a name that
    /// does not exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl fmt::Debug for Record {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Field values carry download URLs and personal data.
        f.debug_struct("Record")
            .field(
                "record_name",
                &format_args!("<{} bytes>", self.record_name.len()),
            )
            .field("record_type", &self.record_type)
            .field("deleted", &self.deleted)
            .field("fields", &self.fields.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

/// One field of a record.
#[derive(Debug, Clone, Copy)]
pub struct FieldRef<'a> {
    pub value: &'a Value,
    /// `STRING`, `INT64`, `DOUBLE`, `TIMESTAMP`, `BYTES`, `ENCRYPTED_BYTES`,
    /// `REFERENCE`, `REFERENCE_LIST`, `ASSETID`, …
    pub kind: Option<&'a str>,
}

impl Record {
    /// The field `name`, unless it is absent or `null`.
    pub fn field(&self, name: &str) -> Option<FieldRef<'_>> {
        let raw = self.fields.get(name)?;
        let value = raw.get("value")?;
        if value.is_null() {
            return None;
        }
        Some(FieldRef {
            value,
            kind: raw.get("type").and_then(Value::as_str),
        })
    }

    pub fn has_field(&self, name: &str) -> bool {
        self.field(name).is_some()
    }

    pub fn int(&self, name: &str) -> Option<i64> {
        let v = self.field(name)?.value;
        v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))
    }

    pub fn float(&self, name: &str) -> Option<f64> {
        self.field(name)?.value.as_f64()
    }

    /// An `INT64` used as a flag: `Some(true)` for non-zero.
    pub fn flag(&self, name: &str) -> Option<bool> {
        self.int(name).map(|v| v != 0)
    }

    pub fn string(&self, name: &str) -> Option<&str> {
        self.field(name)?.value.as_str()
    }

    /// The record name a `REFERENCE` field points to.
    pub fn reference(&self, name: &str) -> Option<&str> {
        self.field(name)?.value.get("recordName")?.as_str()
    }

    /// The record names of a `REFERENCE_LIST` field.
    pub fn references(&self, name: &str) -> Vec<&str> {
        self.field(name)
            .and_then(|f| f.value.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|r| r.get("recordName").and_then(Value::as_str))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The bytes of a `BYTES` or `ENCRYPTED_BYTES` field (base64 in the
    /// JSON). A `STRING` field is returned as its UTF-8 bytes.
    pub fn bytes(&self, name: &str) -> Option<Vec<u8>> {
        let field = self.field(name)?;
        let text = field.value.as_str()?;
        match field.kind {
            Some("STRING") => Some(text.as_bytes().to_vec()),
            _ => BASE64.decode(text).ok(),
        }
    }
}

fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_zones_apart_by_name() {
        let kind = |name: &str| ZoneId::named(name).kind();
        assert_eq!(kind("PrimarySync"), ZoneKind::PrimaryLibrary);
        assert_eq!(
            kind("SharedSync-0A1B2C3D-0000-4000-8000-000000000001"),
            ZoneKind::SharedLibrary
        );
        assert_eq!(
            kind("SharedCollection-0A1B2C3D-0000-4000-8000-000000000002"),
            ZoneKind::SharedCollection
        );
        assert_eq!(kind("AppLibrarySync-com.example.app-0000"), ZoneKind::Other);
        assert_eq!(
            kind("CMM-0A1B2C3D-0000-4000-8000-000000000003"),
            ZoneKind::Other
        );
        // Only the two kinds of photo library are libraries.
        assert!(ZoneId::primary().is_library());
        assert!(ZoneId::named("SharedSync-x").is_library());
        assert!(!ZoneId::named("SharedCollection-x").is_library());
        assert!(!ZoneId::named("CMM-x").is_library());
    }
}
