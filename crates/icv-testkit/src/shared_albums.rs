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
//! Guessed: the error answers (throttling as 429 or 503 with a retry time,
//! a wrong partition as 330 naming the right host), the requests needing
//! the session's cookie, an expired URL answering 410, the field types,
//! what `contributedBy` holds and the two record names' forms.
//!
//! A `SharedCollection-<UUID>` zone (other clients have seen accounts that
//! own shared albums have one) shows in `zones/list` and
//! `changes/database` of the private database. Library queries in it fail
//! with `BAD_REQUEST` ("Index has invalid data", as another client
//! reported); its changes are an empty page. Every request that names such
//! a zone is counted ([`Counters::collection_requests`]).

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
}

/// Shared albums and `SharedCollection-` zones.
#[derive(Debug)]
pub struct SharedAlbumsState {
    pub albums: Vec<SharedAlbumState>,
    pub root_ctag: u64,
    /// Seconds a download URL works.
    pub url_ttl: i64,
    /// `SharedCollection-` zones of the private database, with the
    /// database change counter they were made at.
    pub collection_zones: Vec<(String, u64)>,
    next: u64,
}

impl SharedAlbumsState {
    pub fn new() -> Self {
        Self {
            albums: Vec::new(),
            root_ctag: 1,
            url_ttl: 3 * 3600,
            collection_zones: Vec::new(),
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

/// What `callerId` holds for the account: 64 hex digits, not its dsid.
pub const CALLER_ID: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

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

/// How the fake answers a request about a `SharedCollection-` zone.
pub(crate) fn collection_answer(
    s: &State,
    counters: &Counters,
    endpoint: Endpoint,
    zone: &str,
) -> Response<Body> {
    counters.collection_requests.fetch_add(1, Ordering::Relaxed);
    let zone_id = json!({"zoneName": zone, "ownerRecordName": crate::icloud::OWNER,
                         "zoneType": "REGULAR_CUSTOM_ZONE"});
    let known = s.shared.collection_zones.iter().any(|(z, _)| z == zone);
    match endpoint {
        Endpoint::ZoneChanges if known => json_response(
            200,
            json!({"zones": [{"zoneID": zone_id, "syncToken": "tok:collection", "moreComing": false,
                              "records": []}]}),
        ),
        Endpoint::ZoneChanges => json_response(
            200,
            json!({"zones": [{"zoneID": zone_id, "serverErrorCode": "ZONE_NOT_FOUND",
                              "reason": "Zone does not exist"}]}),
        ),
        _ => json_response(
            400,
            json!({"serverErrorCode": "BAD_REQUEST", "reason": "Index has invalid data", "uuid": "x"}),
        ),
    }
}

/// A made-up MPEG-4 file: a signature, then bytes.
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
        });
        s.shared.root_ctag += 1;
        guid
    }

    /// Makes an album public (it gets a public URL).
    pub fn shared_album_public(&self, album: &str, public: bool) {
        self.with_shared_album(album, |a| a.public = public);
    }

    /// Adds a photo (a reduced JPEG copy, 2048 px on the long edge) to a
    /// shared album; returns the asset's record name.
    pub fn shared_photo(&self, album: &str, n: u64, contributor: &str) -> String {
        self.shared_item(album, n, contributor, false)
    }

    /// Adds a video (an MPEG-4 copy, 1280×720, with a medium rendition).
    pub fn shared_video(&self, album: &str, n: u64, contributor: &str) -> String {
        self.shared_item(album, n, contributor, true)
    }

    fn shared_item(&self, album: &str, n: u64, contributor: &str, video: bool) -> String {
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
                content("public.jpeg", 40_000 + (n as usize % 7) * 1000, 600_000 + n),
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

    /// Adds a `SharedCollection-<UUID>` zone to the private database and
    /// returns its name.
    pub fn shared_collection_zone(&self) -> String {
        let mut s = self.state.lock().unwrap();
        s.shared.next += 1;
        let name = format!("SharedCollection-{}", uuid(740_000 + s.shared.next));
        let at = s.bump_db();
        s.shared.collection_zones.push((name.clone(), at));
        name
    }

    /// Requests that named a `SharedCollection-` zone.
    pub fn collection_requests(&self) -> u64 {
        self.counters.collection_requests.load(Ordering::Relaxed)
    }

    fn with_shared_album(&self, album: &str, f: impl FnOnce(&mut SharedAlbumState)) {
        let mut s = self.state.lock().unwrap();
        let a = s
            .shared
            .albums
            .iter_mut()
            .find(|a| a.guid == album)
            .expect("no such shared album");
        f(a);
        a.ctag += 1;
        s.shared.root_ctag += 1;
    }

    /// The sample of the stand-in: an album the account shares (two
    /// people's photos and a video) and one someone shares with it on
    /// another host of the service (photos only), plus a
    /// `SharedCollection-` zone.
    pub fn shared_albums_sample(&self) -> SampleSharedAlbums {
        let owned = self.shared_album("Garden party", true, false);
        let mut owned_items = Vec::new();
        for n in 1..=4 {
            let who = if n % 2 == 0 {
                "contributor-b"
            } else {
                "contributor-a"
            };
            owned_items.push(self.shared_photo(&owned, n, who));
        }
        owned_items.push(self.shared_video(&owned, 5, "contributor-a"));
        let subscribed = self.shared_album("Mountain trip", false, true);
        let subscribed_items = (11..=13)
            .map(|n| self.shared_photo(&subscribed, n, "contributor-b"))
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
