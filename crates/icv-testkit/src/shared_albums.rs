//! Shared albums in the fake: the service `sharedstreams` (the album list,
//! an album's item count and ranges of its items), the host that serves
//! their files, and the `SharedCollection-` zones that come with shared
//! albums in the photo container.
//!
//! As other clients describe the service (pyicloud, icloudpd's pending
//! shared albums work, and the notes of icloud-photos-sync):
//! * `POST <sharedstreams>/<dsid>/sharedstreams/webgetalbumslist` lists the
//!   owned and the subscribed albums, each with a base URL of its own
//!   (`albumlocation`, `<host>/<token>/sharedstreams/`) that can be on
//!   another host; flags are strings (`"0"`, `"1"`), `publicurl` is there
//!   only for a public album;
//! * `webgetassetcount` answers `{albumassetcount}`; `webgetassets` takes
//!   `offset` and `limit` as strings, `limit` being the end of the range
//!   (not included), and answers the masters of the range, then their
//!   assets, without zone ids; a range past the end is cut short, one that
//!   starts at the end is empty, one that ends before it starts is HTTP
//!   500;
//! * the originals are reduced copies (`resOriginalRes.size` is 0, the size
//!   is in `resOriginalFileSize`; no wrapping key); the download URLs carry
//!   their expiry (`e`), three hours on.
//!
//! Seen on a real account with no shared album: `webgetalbumslist` (body
//! `{}`, answered as `application/json`) gives `{albums: [], callerId,
//! rootctag}`, `callerId` being 64 lower case hex digits (not the account's
//! dsid) and `rootctag` `XX=-@XX=<uuid>@X=<n>`; the answers renew the
//! `X-APPLE-WEBAUTH-TOKEN` cookie. The photo container then has no
//! `SharedCollection-` zone.
//!
//! Seen on a real account with shared albums, besides: subscribed albums
//! served from another host than the account's; `webgetalbumview`
//! (`{albumguids}`) answering `{albums, callerId, rootctag}`, each album as
//! in the list plus `sharinginfo`, its people (`personid`, 64 hex digits;
//! `sharingtype` `owned`, `subscribed` or `unshared`; first, last and full
//! names; an e-mail address and an invitation id), the caller among them
//! with `callerId` as its `personid`; `getchanges` (`{rootctag}`)
//! answering `{albums: [{albumguid, albumlocation, personid,
//! sharingtype}], albumstatechanges: [albumguid…], rootctag,
//! sharinginfochanges}`; `contributedBy` holding the contributor's
//! `personid`; the files being reduced copies, some of them JPEGs with the
//! place and the time zone in their EXIF.
//!
//! Guessed: the error answers (throttling as 429 or 503 with a retry time,
//! a wrong partition as 330 naming the right host), the requests needing
//! the session's cookie, an expired URL answering 410, the field types,
//! the two record names' forms, which albums `albumstatechanges` names
//! (here: those changed since the given `rootctag`) and what
//! `sharinginfochanges` holds (here: always empty).
//!
//! `SharedCollection-<UUID>` zones (shared albums of the newer kind) are in
//! [`crate::collections`]. Every request that names such a zone is counted
//! ([`Counters::collection_requests`]).

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use hyper::Response;
use hyper::header::HeaderMap;
use serde_json::{Value, json};

use crate::icloud::{
    Body, Counters, Endpoint, Fake, Fault, State, ck_error, content, file_checksum, json_response,
    now_s, serve_file, take_fault, uuid,
};

/// The path of the service's own host in the fake (`{base}/ss`).
pub const SERVICE_PATH: &str = "/ss";
/// The path standing in for another host of the service (`{base}/ss2`).
pub const OTHER_HOST_PATH: &str = "/ss2";

/// One item of a shared album.
#[derive(Debug, Clone)]
pub struct SharedAlbumItem {
    /// The `CPLAsset` record's name (a UUID).
    pub asset: String,
    /// The `CPLMaster` record's name (a short id).
    pub master: String,
    pub filename: String,
    pub uti: String,
    /// File keys of the original, the thumbnail and (videos) the medium
    /// rendition.
    pub original: String,
    pub thumb: String,
    pub medium: Option<String>,
    pub size: (u64, u64),
    pub contributor: String,
    pub added_ms: i64,
    pub taken_ms: i64,
    pub batch: String,
    /// Videos: milliseconds.
    pub duration_ms: Option<i64>,
    pub likes: i64,
    /// The original's EXIF: the place and the time with its offset.
    pub exif: Option<ExifFacts>,
}

/// What a JPEG copy's EXIF says.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExifFacts {
    pub latitude: f64,
    pub longitude: f64,
    /// Local time, as `YYYY:MM:DD HH:MM:SS`.
    pub local: &'static str,
    /// As `+HH:MM`.
    pub offset: &'static str,
}

/// A person of a shared album, as `sharinginfo` lists them.
#[derive(Debug, Clone)]
pub struct StreamPerson {
    /// 64 lower case hex digits.
    pub personid: String,
    pub first: String,
    pub last: String,
    /// `owned`, `subscribed` or `unshared`.
    pub sharingtype: &'static str,
}

/// A shared album of the fake.
#[derive(Debug, Clone)]
pub struct SharedAlbumState {
    pub guid: String,
    /// The token in the album's base URL.
    pub token: String,
    /// [`SERVICE_PATH`] or [`OTHER_HOST_PATH`].
    pub host_path: &'static str,
    pub name: String,
    pub owned: bool,
    pub owner_dsid: String,
    pub created_ms: i64,
    pub allow_contributions: bool,
    pub public: bool,
    pub ctag: u64,
    pub items: Vec<SharedAlbumItem>,
    pub people: Vec<StreamPerson>,
    /// The root change tag at its last change.
    pub changed_at: u64,
}

/// Shared albums and `SharedCollection-` zones.
#[derive(Debug)]
pub struct SharedAlbumsState {
    pub albums: Vec<SharedAlbumState>,
    pub root_ctag: u64,
    /// Seconds a download URL works.
    pub url_ttl: i64,
    /// Shared albums of the newer kind (`SharedCollection-` zones).
    pub collections: Vec<crate::collections::Collection>,
    pub(crate) next: u64,
}

impl SharedAlbumsState {
    pub fn new() -> Self {
        Self {
            albums: Vec::new(),
            root_ctag: 1,
            url_ttl: 3 * 3600,
            collections: Vec::new(),
            next: 0,
        }
    }

    fn album(&self, token: &str) -> Option<&SharedAlbumState> {
        self.albums.iter().find(|a| a.token == token)
    }
}

impl Default for SharedAlbumsState {
    fn default() -> Self {
        Self::new()
    }
}

/// The account id the fake's sign-in hands out when nothing else does.
pub const OWN_DSID: &str = "1234567";

/// What `callerId` holds for the account: 64 hex digits, not its dsid. It
/// is also the account's `personid` in `sharinginfo` and `contributedBy`.
pub const CALLER_ID: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// Someone else's `personid`.
pub fn person_id(n: u64) -> String {
    format!("{:064x}", 0xfeed_0000_u64 + n)
}

/// A change tag shaped like the real ones.
fn ctag(n: u64) -> String {
    format!("FT=-@RU={}@S={n}", uuid(750_000).to_ascii_lowercase())
}

fn t(kind: &str, v: Value) -> Value {
    json!({"type": kind, "value": v})
}

/// A master record name: 28 characters, base64-like.
fn short_id(n: u64) -> String {
    let raw = format!("{:020}", n.wrapping_mul(0x2545_F491_4F6C_DD1D));
    let mut id = B64.encode(raw.as_bytes()).replace(['+', '/', '='], "A");
    id.truncate(28);
    id
}

fn album_json(a: &SharedAlbumState, base: &str) -> Value {
    let flag = |b: bool| if b { "1" } else { "0" };
    let mut v = json!({
        "albumguid": a.guid,
        "albumctag": format!("FT{}", a.ctag),
        "albumlocation": format!("{base}{}/{}/sharedstreams/", a.host_path, a.token),
        "ownerdsid": a.owner_dsid,
        "sharingtype": if a.owned { "owned" } else { "subscribed" },
        "iswebuploadsupported": flag(a.owned),
        "attributes": {
            "name": a.name,
            "allowcontributions": flag(a.allow_contributions),
            "ispublic": flag(a.public),
            "creationDate": a.created_ms,
        },
    });
    if a.public {
        v["publicurl"] = json!(format!(
            "https://www.example.invalid/sharedalbum/#{}",
            a.token
        ));
    }
    v
}

fn album_view_json(a: &SharedAlbumState, base: &str) -> Value {
    let mut v = album_json(a, base);
    v["sharinginfo"] = a
        .people
        .iter()
        .map(|p| {
            json!({
                "personid": p.personid,
                "sharingtype": p.sharingtype,
                "firstname": p.first,
                "lastname": p.last,
                "fullname": format!("{} {}", p.first, p.last),
                "email": format!("{}@example.invalid", p.first.to_lowercase()),
                "invitationguid": uuid(760_000 + p.personid.len() as u64),
            })
        })
        .collect();
    v
}

fn res(
    prefix: &str,
    bytes: &[u8],
    uti: &str,
    size: (u64, u64),
    url: String,
) -> Vec<(String, Value)> {
    let sum = file_checksum(bytes);
    vec![
        (
            format!("{prefix}Res"),
            t(
                "ASSETID",
                json!({"size": 0, "downloadURL": url, "fileChecksum": sum,
                       "referenceChecksum": "AWZha2VyZWZlcmVuY2VjaGVja3N1bQ==", "wrappingKey": null}),
            ),
        ),
        (format!("{prefix}FileType"), t("STRING", json!(uti))),
        (
            format!("{prefix}FileSize"),
            t("NUMBER_INT64", json!(bytes.len())),
        ),
        (format!("{prefix}Width"), t("NUMBER_INT64", json!(size.0))),
        (format!("{prefix}Height"), t("NUMBER_INT64", json!(size.1))),
        (format!("{prefix}Fingerprint"), t("STRING", json!(sum))),
    ]
}

fn master_json(s: &State, it: &SharedAlbumItem, base: &str, ttl: i64) -> Value {
    let url = |key: &str| format!("{base}/ssdl/{key}/${{f}}?o=Ab&v=1&e={}", now_s() + ttl);
    let mut fields = serde_json::Map::new();
    fields.insert(
        "filenameEnc".into(),
        t("ENCRYPTED_BYTES", json!(B64.encode(it.filename.as_bytes()))),
    );
    fields.insert(
        "originalCreationDate".into(),
        t("TIMESTAMP", json!(it.taken_ms)),
    );
    fields.insert("resourceState".into(), t("NUMBER_INT64", json!(0)));
    fields.insert("dataClassType".into(), t("NUMBER_INT64", json!(1)));
    let thumb_size = if it.size.0 >= it.size.1 {
        (480, 480 * it.size.1 / it.size.0.max(1))
    } else {
        (480 * it.size.0 / it.size.1.max(1), 480)
    };
    let mut parts = vec![
        ("resOriginal", &it.original, it.uti.as_str(), it.size),
        ("resJPEGThumb", &it.thumb, "public.jpeg", thumb_size),
    ];
    if let Some(m) = &it.medium {
        parts.push(("resVidMed", m, "com.apple.quicktime-movie", it.size));
    }
    for (prefix, key, uti, size) in parts {
        for (k, v) in res(prefix, &s.files[key], uti, size, url(key)) {
            fields.insert(k, v);
        }
    }
    json!({
        "recordName": it.master,
        "recordType": "CPLMaster",
        "recordChangeTag": "1",
        "deleted": false,
        "fields": fields,
        "pluginFields": {},
    })
}

fn asset_json(it: &SharedAlbumItem, position: usize) -> Value {
    let mut fields = json!({
        "masterRef": t("REFERENCE", json!({"recordName": it.master, "action": "DELETE_SELF"})),
        "addedDate": t("TIMESTAMP", json!(it.added_ms)),
        "assetPosition": t("NUMBER_INT64", json!(position)),
        "assetServerTimestampRefSec": t("NUMBER_INT64", json!(it.added_ms / 1000)),
        "batchCreateDate": t("TIMESTAMP", json!(it.added_ms)),
        "batchGroupId": t("STRING", json!(it.batch)),
        "contributedBy": t("STRING", json!(it.contributor)),
        "filenameEnc": t("ENCRYPTED_BYTES", json!(B64.encode(it.filename.as_bytes()))),
        "adjustmentRenderType": t("NUMBER_INT64", json!(0)),
    });
    if let Some(d) = it.duration_ms {
        fields["duration"] = t("NUMBER_INT64", json!(d));
    }
    json!({
        "recordName": it.asset,
        "recordType": "CPLAsset",
        "recordChangeTag": "1",
        "deleted": false,
        "fields": fields,
        "pluginFields": {"likeCount": {"value": it.likes}, "likedByCaller": {"value": false}},
    })
}

/// Answers a request for shared albums.
pub(crate) fn handle(
    state: Arc<Mutex<State>>,
    counters: Arc<Counters>,
    path: &str,
    base: &str,
    headers: &HeaderMap,
    range: Option<String>,
    body: Value,
) -> Response<Body> {
    let endpoint = if path.starts_with("/ssdl/") {
        Endpoint::SharedDownload
    } else if path.ends_with("/sharedstreams/webgetalbumslist") {
        Endpoint::SharedAlbums
    } else if path.ends_with("/sharedstreams/webgetalbumview") {
        Endpoint::SharedAlbumView
    } else if path.ends_with("/sharedstreams/getchanges") {
        Endpoint::SharedChanges
    } else if path.ends_with("/sharedstreams/webgetassetcount") {
        Endpoint::SharedAssetCount
    } else if path.ends_with("/sharedstreams/webgetassets") {
        Endpoint::SharedAssets
    } else {
        // Anything else (writes included) does not exist here.
        return json_response(404, json!({"errorCode": "404", "errorReason": "Not Found"}));
    };
    *counters
        .by_endpoint
        .lock()
        .unwrap()
        .entry(endpoint)
        .or_default() += 1;
    let mut s = state.lock().unwrap();
    let fault = take_fault(&mut s, endpoint);
    match fault {
        Some(Fault::Status(code, err, ra)) => {
            let mut r = ck_error(code, err, ra);
            if let Some(ra) = ra {
                r.headers_mut()
                    .insert("retry-after", ra.to_string().parse().unwrap());
            }
            return r;
        }
        Some(Fault::Misdirected) => return ck_error(421, "MISDIRECTED", None),
        Some(Fault::ThrottledInBody(ra)) => return ck_error(200, "THROTTLED", Some(ra)),
        Some(Fault::WrongPartition) => {
            return json_response(
                330,
                json!({"X-Apple-MMe-Host": "other-partition.example.invalid"}),
            );
        }
        _ => {}
    }
    if endpoint == Endpoint::SharedDownload {
        let mut parts = path[6..].splitn(2, '/');
        let key = parts.next().unwrap_or_default().to_owned();
        let bytes = s.files.get(&key).cloned();
        let file_fault = s.file_faults.get(&key).cloned();
        drop(s);
        return serve_file(bytes, fault.or(file_fault), range.as_deref(), &counters);
    }
    // The service wants the session.
    let cookie = headers
        .get("cookie")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if !cookie.contains("X-APPLE-WEBAUTH-TOKEN=") {
        return json_response(
            401,
            json!({"errorCode": "401", "errorReason": "Unauthorized"}),
        );
    }
    let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match endpoint {
        Endpoint::SharedAlbums => {
            if segments.first().map(|p| format!("/{p}")).as_deref() != Some(SERVICE_PATH) {
                return json_response(404, json!({}));
            }
            let albums: Vec<Value> = s
                .shared
                .albums
                .iter()
                .map(|a| album_json(a, base))
                .collect();
            json_response(
                200,
                json!({"rootctag": ctag(s.shared.root_ctag), "callerId": CALLER_ID,
                       "albums": albums}),
            )
        }
        Endpoint::SharedAlbumView => {
            if segments.first().map(|p| format!("/{p}")).as_deref() != Some(SERVICE_PATH) {
                return json_response(404, json!({}));
            }
            let Some(guids) = body["albumguids"].as_array() else {
                return json_response(
                    400,
                    json!({"errorCode": "400", "errorReason": "Bad Request"}),
                );
            };
            let albums: Vec<Value> = s
                .shared
                .albums
                .iter()
                .filter(|a| guids.iter().any(|g| g == &json!(a.guid)))
                .map(|a| album_view_json(a, base))
                .collect();
            json_response(
                200,
                json!({"rootctag": ctag(s.shared.root_ctag), "callerId": CALLER_ID,
                       "albums": albums}),
            )
        }
        Endpoint::SharedChanges => {
            if segments.first().map(|p| format!("/{p}")).as_deref() != Some(SERVICE_PATH) {
                return json_response(404, json!({}));
            }
            let since = body["rootctag"]
                .as_str()
                .and_then(|t| t.rsplit("@S=").next())
                .and_then(|n| n.parse::<u64>().ok())
                .unwrap_or(0);
            let albums: Vec<Value> = s
                .shared
                .albums
                .iter()
                .map(|a| {
                    let owner = a.people.iter().find(|p| p.sharingtype == "owned");
                    json!({
                        "albumguid": a.guid,
                        "albumlocation": format!("{base}{}/{}/sharedstreams/", a.host_path, a.token),
                        "personid": owner.map(|p| p.personid.clone()),
                        "sharingtype": if a.owned { "owned" } else { "subscribed" },
                    })
                })
                .collect();
            let changed: Vec<Value> = s
                .shared
                .albums
                .iter()
                .filter(|a| a.changed_at > since)
                .map(|a| json!(a.guid))
                .collect();
            json_response(
                200,
                json!({"rootctag": ctag(s.shared.root_ctag), "albums": albums,
                       "albumstatechanges": changed, "sharinginfochanges": []}),
            )
        }
        Endpoint::SharedAssetCount | Endpoint::SharedAssets => {
            let host_path = format!("/{}", segments.first().copied().unwrap_or_default());
            let token = segments.get(1).copied().unwrap_or_default();
            let Some(album) = s.shared.album(token).filter(|a| a.host_path == host_path) else {
                return json_response(404, json!({"errorCode": "404", "errorReason": "Not Found"}));
            };
            if body["albumguid"] != json!(album.guid) {
                return json_response(
                    400,
                    json!({"errorCode": "400", "errorReason": "Bad Request"}),
                );
            }
            if endpoint == Endpoint::SharedAssetCount {
                return json_response(200, json!({"albumassetcount": album.items.len()}));
            }
            // Positions are strings; the end is not included.
            let pos = |k: &str| body[k].as_str().and_then(|v| v.parse::<usize>().ok());
            let (Some(start), Some(end)) = (pos("offset"), pos("limit")) else {
                return json_response(
                    400,
                    json!({"errorCode": "400", "errorReason": "Bad Request"}),
                );
            };
            if end < start {
                return json_response(
                    500,
                    json!({"errorCode": "500",
                           "errorReason": "unexpected runtime exception while handling request"}),
                );
            }
            let end = end.min(album.items.len());
            let start = start.min(end);
            let ttl = s.shared.url_ttl;
            let window = &album.items[start..end];
            let mut records: Vec<Value> = window
                .iter()
                .map(|it| master_json(&s, it, base, ttl))
                .collect();
            records.extend(
                window
                    .iter()
                    .enumerate()
                    .map(|(i, it)| asset_json(it, start + i)),
            );
            json_response(200, json!({ "records": records }))
        }
        _ => unreachable!("not a shared albums endpoint"),
    }
}

/// Whether a request names a `SharedCollection-` zone (counted, and
/// answered by [`collection_answer`]).
pub(crate) fn names_collection(body: &Value) -> Option<String> {
    let name = body
        .pointer("/zones/0/zoneID/zoneName")
        .or_else(|| body.pointer("/zoneID/zoneName"))
        .and_then(Value::as_str)?;
    name.starts_with("SharedCollection-")
        .then(|| name.to_owned())
}

/// How the fake answers a request about a `SharedCollection-` zone: its
/// changes and lookups of its records in the database that has it (the
/// owner's private one, a member's shared one); library queries fail.
pub(crate) fn collection_answer(
    s: &State,
    counters: &Counters,
    endpoint: Endpoint,
    zone: &str,
    shared_db: bool,
    base: &str,
    body: &Value,
) -> Response<Body> {
    counters.collection_requests.fetch_add(1, Ordering::Relaxed);
    let c = s
        .shared
        .collections
        .iter()
        .find(|c| c.zone == zone && c.listed && c.owned != shared_db);
    let not_found = |zone_id: Value| {
        json_response(
            200,
            json!({"zones": [{"zoneID": zone_id, "serverErrorCode": "ZONE_NOT_FOUND",
                              "reason": "Zone does not exist"}]}),
        )
    };
    match (endpoint, c) {
        (Endpoint::ZoneChanges, Some(c)) => {
            let q = &body["zones"][0];
            let since = match q.get("syncToken").and_then(Value::as_str) {
                None => 0,
                Some(tk) => match tk.strip_prefix("col:").and_then(|n| n.parse::<u64>().ok()) {
                    Some(n) => n,
                    None => {
                        return json_response(
                            200,
                            json!({"zones": [{"zoneID": c.zone_id(),
                                "serverErrorCode": "BAD_REQUEST",
                                "reason": "Unknown sync continuation type"}]}),
                        );
                    }
                },
            };
            let limit = q["resultsLimit"]
                .as_u64()
                .unwrap_or(200)
                .min(s.page_limit as u64) as usize;
            let mut changed: Vec<_> = c
                .records
                .iter()
                .filter(|(_, (seq, _))| *seq > since)
                .collect();
            changed.sort_by_key(|(_, (seq, _))| *seq);
            let page: Vec<_> = changed.iter().take(limit).copied().collect();
            let more = changed.len() > page.len();
            let next = if more {
                page.last().map_or(since, |(_, (seq, _))| *seq)
            } else {
                c.seq
            };
            let records: Vec<Value> = page
                .iter()
                .map(|(name, (_, rec))| c.record_json(s, name, rec, base))
                .collect();
            json_response(
                200,
                json!({"zones": [{"zoneID": c.zone_id(), "syncToken": format!("col:{next}"),
                                  "moreComing": more, "records": records}]}),
            )
        }
        (Endpoint::ZoneChanges, None) => not_found(json!({"zoneName": zone})),
        (Endpoint::Lookup, Some(c)) => {
            let records: Vec<Value> = body["records"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|r| r["recordName"].as_str())
                        .map(|n| match c.records.get(n) {
                            Some((_, rec))
                                if !matches!(rec, crate::collections::CollectionRec::Gone) =>
                            {
                                let mut v = c.record_json(s, n, rec, base);
                                v["zoneID"] = c.zone_id();
                                v
                            }
                            _ => json!({"recordName": n, "serverErrorCode": "NOT_FOUND",
                                        "reason": "Record not found"}),
                        })
                        .collect()
                })
                .unwrap_or_default();
            json_response(200, json!({ "records": records }))
        }
        (Endpoint::Lookup, None) => json_response(
            200,
            json!({"serverErrorCode": "ZONE_NOT_FOUND", "reason": "Zone does not exist"}),
        ),
        _ => json_response(
            400,
            json!({"serverErrorCode": "BAD_REQUEST", "reason": "Index has invalid data", "uuid": "x"}),
        ),
    }
}

/// A made-up MPEG-4 file: a signature, then bytes.
/// A small JPEG whose EXIF holds the time (`DateTimeOriginal` with
/// `OffsetTimeOriginal`) and the place (GPS), then made-up image data.
pub fn jpeg_with_exif(e: &ExifFacts, seed: u64) -> Vec<u8> {
    // A little-endian TIFF: IFD0 points to the Exif and the GPS IFDs.
    fn rational(v: f64) -> [u32; 6] {
        let v = v.abs();
        let d = v.trunc();
        let m = ((v - d) * 60.0).trunc();
        let s = ((v - d) * 60.0 - m) * 60.0;
        [d as u32, 1, m as u32, 1, (s * 1000.0).round() as u32, 1000]
    }
    let ascii = |text: &str| {
        let mut b = text.as_bytes().to_vec();
        b.push(0);
        b
    };
    let dto = ascii(e.local);
    let off = ascii(e.offset);
    let lat_ref = ascii(if e.latitude >= 0.0 { "N" } else { "S" });
    let lon_ref = ascii(if e.longitude >= 0.0 { "E" } else { "W" });
    // Offsets: header 8, IFD0 at 8 (2 entries), Exif IFD, GPS IFD, data.
    let ifd = |n: usize| 2 + n * 12 + 4;
    let ifd0_at = 8;
    let exif_at = ifd0_at + ifd(2);
    let gps_at = exif_at + ifd(2);
    let mut data_at = gps_at + ifd(4);
    let mut data: Vec<u8> = Vec::new();
    let mut place = |bytes: &[u8], data: &mut Vec<u8>| {
        let at = data_at;
        data.extend_from_slice(bytes);
        data_at += bytes.len();
        at as u32
    };
    let entry = |tag: u16, kind: u16, count: u32, value: u32| {
        let mut b = Vec::with_capacity(12);
        b.extend_from_slice(&tag.to_le_bytes());
        b.extend_from_slice(&kind.to_le_bytes());
        b.extend_from_slice(&count.to_le_bytes());
        b.extend_from_slice(&value.to_le_bytes());
        b
    };
    let inline = |bytes: &[u8]| {
        let mut v = [0u8; 4];
        v[..bytes.len()].copy_from_slice(bytes);
        u32::from_le_bytes(v)
    };
    let dto_at = place(&dto, &mut data);
    let off_at = place(&off, &mut data);
    let to_bytes = |r: [u32; 6]| r.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let lat_at = place(&to_bytes(rational(e.latitude)), &mut data);
    let lon_at = place(&to_bytes(rational(e.longitude)), &mut data);
    let mut tiff = b"II*\0".to_vec();
    tiff.extend_from_slice(&(ifd0_at as u32).to_le_bytes());
    let dir = |entries: Vec<Vec<u8>>, tiff: &mut Vec<u8>| {
        tiff.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        for e in entries {
            tiff.extend_from_slice(&e);
        }
        tiff.extend_from_slice(&0u32.to_le_bytes());
    };
    dir(
        vec![
            entry(0x8769, 4, 1, exif_at as u32),
            entry(0x8825, 4, 1, gps_at as u32),
        ],
        &mut tiff,
    );
    dir(
        vec![
            entry(0x9003, 2, dto.len() as u32, dto_at),
            entry(0x9011, 2, off.len() as u32, off_at),
        ],
        &mut tiff,
    );
    dir(
        vec![
            entry(0x0001, 2, 2, inline(&lat_ref)),
            entry(0x0002, 5, 3, lat_at),
            entry(0x0003, 2, 2, inline(&lon_ref)),
            entry(0x0004, 5, 3, lon_at),
        ],
        &mut tiff,
    );
    tiff.extend_from_slice(&data);
    let mut payload = b"Exif\0\0".to_vec();
    payload.extend_from_slice(&tiff);
    let mut v = vec![0xff, 0xd8, 0xff, 0xe1];
    v.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    v.extend_from_slice(&payload);
    v.extend(content("public.data", 20_000, seed));
    v.extend_from_slice(&[0xff, 0xd9]);
    v
}

fn mp4(size: usize, seed: u64) -> Vec<u8> {
    let mut v = b"\x00\x00\x00\x18ftypmp42\x00\x00\x00\x00mp42isom".to_vec();
    v.extend(content("public.data", size.saturating_sub(v.len()), seed));
    v
}

/// What a test puts into the fake's shared albums.
impl Fake {
    /// Adds a shared album and returns its id. `owned`: the account shares
    /// it; else someone else shares it with the account. `other_host`: its
    /// requests go to another host of the service.
    pub fn shared_album(&self, name: &str, owned: bool, other_host: bool) -> String {
        let mut s = self.state.lock().unwrap();
        s.shared.next += 1;
        let n = s.shared.next;
        let guid = uuid(700_000 + n);
        let token = format!("B{}", short_id(800_000 + n)).replace('A', "x");
        let person = |id: String, first: &str, last: &str, kind: &'static str| StreamPerson {
            personid: id,
            first: first.to_owned(),
            last: last.to_owned(),
            sharingtype: kind,
        };
        let people = if owned {
            vec![
                person(CALLER_ID.to_owned(), "Alex", "Doe", "owned"),
                person(person_id(n), "Kim", "Lee", "subscribed"),
            ]
        } else {
            vec![
                person(person_id(n), "Kim", "Lee", "owned"),
                person(CALLER_ID.to_owned(), "Alex", "Doe", "subscribed"),
                person(person_id(n + 100), "Sam", "Roe", "subscribed"),
                person(person_id(n + 200), "Jo", "Poe", "unshared"),
            ]
        };
        s.shared.root_ctag += 1;
        let changed_at = s.shared.root_ctag;
        s.shared.albums.push(SharedAlbumState {
            guid: guid.clone(),
            token,
            host_path: if other_host {
                OTHER_HOST_PATH
            } else {
                SERVICE_PATH
            },
            name: name.to_owned(),
            owned,
            owner_dsid: if owned {
                OWN_DSID.to_owned()
            } else {
                format!("{}", 9_000_000 + n)
            },
            created_ms: 1_717_200_000_000 + n as i64 * 86_400_000,
            allow_contributions: owned,
            public: false,
            ctag: 1,
            items: Vec::new(),
            people,
            changed_at,
        });
        guid
    }

    /// Someone else's `personid` among an album's people (the owner of a
    /// subscribed album, the first subscriber of an owned one).
    pub fn shared_album_other(&self, album: &str) -> String {
        let s = self.state.lock().unwrap();
        let a = s
            .shared
            .albums
            .iter()
            .find(|a| a.guid == album)
            .expect("no such shared album");
        a.people
            .iter()
            .find(|p| p.personid != CALLER_ID)
            .map(|p| p.personid.clone())
            .expect("someone else")
    }

    /// Renames a shared album (its ctag changes).
    pub fn shared_album_rename(&self, album: &str, name: &str) {
        self.with_shared_album(album, |a| a.name = name.to_owned());
    }

    /// Makes an album public (it gets a public URL).
    pub fn shared_album_public(&self, album: &str, public: bool) {
        self.with_shared_album(album, |a| a.public = public);
    }

    /// Adds a photo (a reduced JPEG copy, 2048 px on the long edge) to a
    /// shared album; returns the asset's record name.
    pub fn shared_photo(&self, album: &str, n: u64, contributor: &str) -> String {
        self.shared_item(album, n, contributor, false, None)
    }

    /// Adds a photo whose JPEG copy carries `exif` (the record itself has
    /// no place; the time it has is the file's, without its offset).
    pub fn shared_photo_with_exif(
        &self,
        album: &str,
        n: u64,
        contributor: &str,
        exif: ExifFacts,
    ) -> String {
        self.shared_item(album, n, contributor, false, Some(exif))
    }

    /// Adds a video (an MPEG-4 copy, 1280×720, with a medium rendition).
    pub fn shared_video(&self, album: &str, n: u64, contributor: &str) -> String {
        self.shared_item(album, n, contributor, true, None)
    }

    fn shared_item(
        &self,
        album: &str,
        n: u64,
        contributor: &str,
        video: bool,
        exif: Option<ExifFacts>,
    ) -> String {
        let mut s = self.state.lock().unwrap();
        let (uti, filename, bytes, size) = if video {
            (
                "public.mpeg-4",
                format!("IMG_{n:04}.MP4"),
                mp4(60_000 + (n as usize % 5) * 1000, n),
                (1280, 720),
            )
        } else {
            (
                "public.jpeg",
                format!("IMG_{n:04}.JPG"),
                match &exif {
                    Some(e) => jpeg_with_exif(e, 600_000 + n),
                    None => content("public.jpeg", 40_000 + (n as usize % 7) * 1000, 600_000 + n),
                },
                (2048, 1536),
            )
        };
        let original = s.put_file(uti, bytes);
        let thumb = s.put_file("public.jpeg", content("public.jpeg", 6000, 650_000 + n));
        let medium =
            video.then(|| s.put_file("com.apple.quicktime-movie", mp4(20_000, 660_000 + n)));
        let added = now_s() * 1000 - 3_600_000 + n as i64 * 1000;
        let item = SharedAlbumItem {
            asset: uuid(710_000 + n),
            master: short_id(720_000 + n),
            filename,
            uti: uti.to_owned(),
            original,
            thumb,
            medium,
            size,
            contributor: contributor.to_owned(),
            added_ms: added,
            taken_ms: 1_700_000_000_000 + n as i64 * 3_600_000,
            batch: uuid(730_000 + n / 3),
            duration_ms: video.then_some(4_000),
            likes: (n % 3) as i64,
            exif,
        };
        let asset = item.asset.clone();
        let a = s
            .shared
            .albums
            .iter_mut()
            .find(|a| a.guid == album)
            .expect("no such shared album");
        a.items.push(item);
        a.ctag += 1;
        s.shared.root_ctag += 1;
        let at = s.shared.root_ctag;
        if let Some(a) = s.shared.albums.iter_mut().find(|a| a.guid == album) {
            a.changed_at = at;
        }
        asset
    }

    /// Removes an item from a shared album (its owner deleted it).
    pub fn shared_remove(&self, album: &str, asset: &str) {
        self.with_shared_album(album, |a| a.items.retain(|i| i.asset != asset));
    }

    /// Moves an item to the front of its album (positions shift).
    pub fn shared_move_to_front(&self, album: &str, asset: &str) {
        self.with_shared_album(album, |a| {
            if let Some(i) = a.items.iter().position(|i| i.asset == asset) {
                let it = a.items.remove(i);
                a.items.insert(0, it);
            }
        });
    }

    /// Deletes a shared album (its owner deleted it, or the account left).
    pub fn shared_delete_album(&self, album: &str) {
        let mut s = self.state.lock().unwrap();
        s.shared.albums.retain(|a| a.guid != album);
        s.shared.root_ctag += 1;
    }

    /// An item of a shared album, to compare with what a client got.
    pub fn shared_album_item(&self, album: &str, asset: &str) -> SharedAlbumItem {
        let s = self.state.lock().unwrap();
        s.shared
            .albums
            .iter()
            .find(|a| a.guid == album)
            .and_then(|a| a.items.iter().find(|i| i.asset == asset))
            .cloned()
            .expect("no such shared album item")
    }

    /// How long download URLs of shared albums work from now on.
    pub fn set_shared_url_ttl(&self, seconds: i64) {
        self.state.lock().unwrap().shared.url_ttl = seconds;
    }

    /// Adds an empty shared album of the newer kind that the account owns
    /// (a `SharedCollection-<UUID>` zone of its private database) and
    /// returns the zone's name.
    pub fn shared_collection_zone(&self) -> String {
        self.shared_collection("Collection", true)
    }

    /// Requests that named a `SharedCollection-` zone.
    pub fn collection_requests(&self) -> u64 {
        self.counters.collection_requests.load(Ordering::Relaxed)
    }

    fn with_shared_album(&self, album: &str, f: impl FnOnce(&mut SharedAlbumState)) {
        let mut s = self.state.lock().unwrap();
        let shared = &mut s.shared;
        shared.root_ctag += 1;
        let at = shared.root_ctag;
        let a = shared
            .albums
            .iter_mut()
            .find(|a| a.guid == album)
            .expect("no such shared album");
        f(a);
        a.ctag += 1;
        a.changed_at = at;
    }

    /// The sample of the stand-in: an album the account shares (two
    /// people's photos and a video) and one someone shares with it on
    /// another host of the service (photos only), plus a
    /// `SharedCollection-` zone.
    pub fn shared_albums_sample(&self) -> SampleSharedAlbums {
        let owned = self.shared_album("Garden party", true, false);
        let guest = self.shared_album_other(&owned);
        let mut owned_items = Vec::new();
        for n in 1..=4 {
            let who = if n % 2 == 0 {
                guest.as_str()
            } else {
                CALLER_ID
            };
            owned_items.push(self.shared_photo(&owned, n, who));
        }
        owned_items.push(self.shared_video(&owned, 5, CALLER_ID));
        let subscribed = self.shared_album("Mountain trip", false, true);
        let owner = self.shared_album_other(&subscribed);
        let subscribed_items = (11..=13)
            .map(|n| self.shared_photo(&subscribed, n, &owner))
            .collect();
        let zone = self.shared_collection_zone();
        SampleSharedAlbums {
            owned,
            owned_items,
            subscribed,
            subscribed_items,
            zone,
        }
    }
}

/// What [`Fake::shared_albums_sample`] made.
#[derive(Debug, Clone)]
pub struct SampleSharedAlbums {
    pub owned: String,
    pub owned_items: Vec<String>,
    pub subscribed: String,
    pub subscribed_items: Vec<String>,
    pub zone: String,
}
