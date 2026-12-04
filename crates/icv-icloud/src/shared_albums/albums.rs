//! The list of shared albums (`webgetalbumslist`) as typed values. Every
//! album keeps the raw JSON it was read from.
//!
//! As other clients describe it (pyicloud's
//! `pyicloud/services/photos/shared_streams.py`, and the notes of
//! icloud-photos-sync): the list holds the albums the account owns and the
//! ones it subscribed to, each with its own base URL (`albumlocation`,
//! possibly on another host) for the requests about it; flags are strings
//! (`"0"`, `"1"`); `creationDate` is in milliseconds; `publicurl` is there
//! only for a public album.

use serde_json::{Map, Value};

/// Whether the account owns an album or subscribed to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sharing {
    /// The account shares it with others (`owned`).
    Owned,
    /// Someone else shares it with the account (`subscribed`).
    Subscribed,
    /// Another word.
    Other(String),
}

impl Sharing {
    fn from_word(word: &str) -> Self {
        match word {
            "owned" => Self::Owned,
            "subscribed" => Self::Subscribed,
            other => Self::Other(other.to_owned()),
        }
    }
}

/// One shared album.
#[derive(Clone, PartialEq)]
pub struct SharedAlbum {
    /// `albumguid`: the album's id (a UUID).
    pub guid: String,
    /// `albumctag`: a change tag of the album.
    pub ctag: Option<String>,
    /// `albumlocation`: the base URL of the requests about this album,
    /// ending in `/`. It carries a token of the album in its path.
    pub location: String,
    /// `ownerdsid`: the owner's account id.
    pub owner_dsid: Option<String>,
    /// `sharingtype`.
    pub sharing: Sharing,
    /// `attributes.name`.
    pub name: Option<String>,
    /// `attributes.allowcontributions`: whether subscribers may add items.
    pub allow_contributions: Option<bool>,
    /// `attributes.ispublic` (or `ispublic`): whether it is also on a
    /// public website.
    pub public: Option<bool>,
    /// `publicurl`: the public website, for a public album.
    pub public_url: Option<String>,
    /// `iswebuploadsupported`.
    pub web_upload_supported: Option<bool>,
    /// `attributes.creationDate`, in milliseconds since the Unix epoch.
    pub created_ms: Option<i64>,
    pub raw: Value,
}

impl std::fmt::Debug for SharedAlbum {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Names, account ids and album URLs stay out of logs.
        f.debug_struct("SharedAlbum")
            .field("guid", &format_args!("<{} bytes>", self.guid.len()))
            .field("sharing", &self.sharing)
            .field("named", &self.name.is_some())
            .field("allow_contributions", &self.allow_contributions)
            .field("public", &self.public)
            .field("created_ms", &self.created_ms)
            .finish_non_exhaustive()
    }
}

impl SharedAlbum {
    /// Reads one entry of the list; `None` without an id or a base URL.
    pub fn from_value(raw: Value) -> Option<Self> {
        let attrs = raw.get("attributes");
        let s = |v: Option<&Value>| v.and_then(text);
        let guid = s(raw.get("albumguid"))?;
        let mut location = s(raw.get("albumlocation"))?;
        if !location.ends_with('/') {
            location.push('/');
        }
        Some(Self {
            ctag: s(raw.get("albumctag")),
            owner_dsid: s(raw.get("ownerdsid")),
            sharing: Sharing::from_word(
                raw.get("sharingtype")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ),
            name: s(attrs.and_then(|a| a.get("name"))),
            allow_contributions: attrs
                .and_then(|a| a.get("allowcontributions"))
                .and_then(flag),
            public: attrs
                .and_then(|a| a.get("ispublic"))
                .or_else(|| raw.get("ispublic"))
                .and_then(flag),
            public_url: s(raw.get("publicurl")),
            web_upload_supported: raw.get("iswebuploadsupported").and_then(flag),
            created_ms: attrs.and_then(|a| a.get("creationDate")).and_then(int),
            guid,
            location,
            raw,
        })
    }

    pub fn is_owned(&self) -> bool {
        self.sharing == Sharing::Owned
    }
}

/// What `webgetalbumslist` answers.
#[derive(Clone)]
pub struct AlbumList {
    /// `rootctag`: a change tag of the whole list.
    pub root_ctag: Option<String>,
    /// `callerId`: an id of the account (64 hex digits on the accounts
    /// seen; not the dsid).
    pub caller_id: Option<String>,
    pub albums: Vec<SharedAlbum>,
    /// Entries left out because they had no id or base URL.
    pub skipped: usize,
    /// Top-level keys besides `albums`, as Apple sent them.
    pub extra: Map<String, Value>,
}

impl std::fmt::Debug for AlbumList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlbumList")
            .field("root_ctag", &self.root_ctag.as_ref().map(|_| "<set>"))
            .field("albums", &self.albums)
            .field("skipped", &self.skipped)
            .finish_non_exhaustive()
    }
}

impl AlbumList {
    pub fn from_value(v: Value) -> Self {
        let mut extra = match v {
            Value::Object(o) => o,
            _ => Map::new(),
        };
        let entries = match extra.remove("albums") {
            Some(Value::Array(a)) => a,
            _ => Vec::new(),
        };
        let total = entries.len();
        let albums: Vec<SharedAlbum> = entries
            .into_iter()
            .filter_map(SharedAlbum::from_value)
            .collect();
        Self {
            root_ctag: extra.get("rootctag").and_then(text),
            caller_id: extra.get("callerId").and_then(text),
            skipped: total - albums.len(),
            albums,
            extra,
        }
    }
}

/// A string, or a number written as one. Empty strings count as absent.
pub(crate) fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// A flag sent as `"1"` / `"0"`, a number or a boolean.
pub(crate) fn flag(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_i64().map(|n| n != 0),
        Value::String(s) => match s.trim() {
            "1" | "true" => Some(true),
            "0" | "false" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// An integer sent as a number or as a string of digits.
pub(crate) fn int(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_owned_and_subscribed_albums() {
        let list = AlbumList::from_value(json!({
            "rootctag": "FTx2",
            "callerId": "1234567",
            "albums": [
                {
                    "albumguid": "8D7C1B2A-0000-4000-8000-00000000000A",
                    "albumctag": "FTx1",
                    "albumlocation": "https://p01-sharedstreams.example.invalid:443/AbCdEf/sharedstreams/",
                    "ownerdsid": "1234567",
                    "sharingtype": "owned",
                    "iswebuploadsupported": "1",
                    "publicurl": "https://www.example.invalid/sharedalbum/#Tok",
                    "attributes": {"name": "Garden", "allowcontributions": "1", "ispublic": "1",
                                   "creationDate": 1_700_000_000_000_i64}
                },
                {
                    "albumguid": "8D7C1B2A-0000-4000-8000-00000000000B",
                    "albumctag": "FTx9",
                    "albumlocation": "https://p02-sharedstreams.example.invalid:443/GhIjKl/sharedstreams",
                    "ownerdsid": "7654321",
                    "sharingtype": "subscribed",
                    "iswebuploadsupported": "0",
                    "futureKey": {"x": 1},
                    "attributes": {"name": "Hike", "allowcontributions": "0", "ispublic": "0",
                                   "creationDate": "1700000001000"}
                },
                {"albumguid": "no location"}
            ]
        }));
        assert_eq!(list.root_ctag.as_deref(), Some("FTx2"));
        assert_eq!(list.caller_id.as_deref(), Some("1234567"));
        assert_eq!(list.albums.len(), 2);
        assert_eq!(list.skipped, 1);
        let a = &list.albums[0];
        assert!(a.is_owned());
        assert_eq!(a.name.as_deref(), Some("Garden"));
        assert_eq!(a.allow_contributions, Some(true));
        assert_eq!(a.public, Some(true));
        assert!(a.public_url.is_some());
        assert_eq!(a.web_upload_supported, Some(true));
        assert_eq!(a.created_ms, Some(1_700_000_000_000));
        let b = &list.albums[1];
        assert_eq!(b.sharing, Sharing::Subscribed);
        assert_eq!(b.public, Some(false));
        assert_eq!(b.public_url, None);
        assert_eq!(b.created_ms, Some(1_700_000_001_000));
        // The base URL always ends in a slash; unknown keys stay in the raw value.
        assert!(b.location.ends_with("/sharedstreams/"));
        assert_eq!(b.raw["futureKey"]["x"], 1);
        // Names and ids stay out of the debug form.
        let shown = format!("{list:?}");
        assert!(!shown.contains("Garden") && !shown.contains("7654321"));
    }

    #[test]
    fn an_empty_answer_is_an_empty_list() {
        let list = AlbumList::from_value(json!({"albums": []}));
        assert!(list.albums.is_empty());
        let list = AlbumList::from_value(json!({}));
        assert!(list.albums.is_empty() && list.root_ctag.is_none());
    }

    #[test]
    fn reads_flags_and_numbers_in_any_form() {
        assert_eq!(flag(&json!("1")), Some(true));
        assert_eq!(flag(&json!("0")), Some(false));
        assert_eq!(flag(&json!(1)), Some(true));
        assert_eq!(flag(&json!(false)), Some(false));
        assert_eq!(flag(&json!("yes")), None);
        assert_eq!(int(&json!("12")), Some(12));
        assert_eq!(int(&json!(12)), Some(12));
        assert_eq!(text(&json!("")), None);
        assert_eq!(text(&json!(7)).as_deref(), Some("7"));
    }
}
