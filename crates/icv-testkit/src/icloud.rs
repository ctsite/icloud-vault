//! A fake of the iCloud web services the engine uses: `/validate`,
//! Apple's sign-in service and the account login ([`crate::apple`]),
//! CloudKit's `zones/list`, `changes/database`, `changes/zone`,
//! `records/lookup`, `records/modify` and two `records/query` indexes (the
//! library and Recently Deleted, one page) for the photo container, and a
//! download host. iCloud Drive's services are in [`crate::drive`], shared
//! albums in [`crate::shared_albums`].
//!
//! Seen on a real account and copied here:
//! * records are `{"type", "value"}` field maps; masters are named after
//!   their original's `fileChecksum` (0x01 + SHA-1 of a salt and the
//!   content); items in Recently Deleted are full records with
//!   `isDeleted`, and items deleted for good full records with
//!   `isExpunged` and a top-level `expirationTime`; records deleted for
//!   good may also come as `{recordName, deleted: true}` only;
//! * a walk without a token returns every live record (and, for a while,
//!   deletions); a walk from a token returns what changed after it; every
//!   response carries a new token string, also for the same position;
//! * a refused zone token is HTTP 200 with `BAD_REQUEST` in the zone; a
//!   refused database token is HTTP 400; an empty token is HTTP 500;
//! * download URLs carry their expiry (`e`, 900 s after the response) and
//!   accept `Range` (`bytes=0-` answers 200 with `Content-Range`, others
//!   206).
//!
//! `records/modify` takes only what freeing iCloud space sends: `update`s
//! of `CPLAsset` records that set `isDeleted` to 1 with the record's
//! current change tag. Anything else is refused with HTTP 400 and counted
//! in [`Counters::forbidden_writes`], so a test can prove nothing else was
//! written. Guessed (no answer to it seen on a real account yet): the
//! answer listing each record with only the field asked back, several
//! records in one request, a stale tag refused as `CONFLICT` in the list,
//! `atomic` failing the others with `ATOMIC_ERROR`, a busy zone as
//! `TRY_AGAIN_LATER` (icloudpd reports "Sync zone CAS Op-Lock failed"). The
//! master following its asset into Recently Deleted matches a deletion
//! made on an Apple device (2026-11-27).
//!
//! Guessed (not seen): an expired URL answering 410; the page limit of
//! 200 and empty pages with `moreComing` in the middle of a walk (other
//! clients report them); a walk from a token leaving out the deletions of
//! records created after it (seen once, cause unknown); records sent once
//! each in change order; the shapes of edited items, Live Photos, videos
//! and album memberships; a restore as the deletion fields gone again;
//! throttling answers (other clients report 429/503 and `THROTTLED` in a
//! 200 body).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::convert::Infallible;
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use hyper::body::{Bytes, Frame, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

const SALT: &[u8] = b"com.apple.XattrObjectSalt\0com.apple.DataObjectSalt\0";
pub(crate) const OWNER: &str = "_0123456789abcdef0123456789abcdef";

/// iCloud's `fileChecksum` of some content.
pub fn file_checksum(content: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(SALT);
    h.update(content);
    let mut out = vec![0x01u8];
    out.extend_from_slice(&h.finalize());
    B64.encode(out)
}

/// Content with the right signature for its type, deterministic per seed.
pub fn content(uti: &str, size: usize, seed: u64) -> Vec<u8> {
    let head: &[u8] = match uti {
        "public.jpeg" => b"\xFF\xD8\xFF\xE0\x00\x10JFIF\x00",
        "public.png" => b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR",
        "public.heic" => b"\x00\x00\x00\x18ftypheic\x00\x00\x00\x00mif1heic",
        "com.apple.quicktime-movie" => b"\x00\x00\x00\x14ftypqt  \x00\x00\x00\x00qt  ",
        _ => b"",
    };
    let mut v = Vec::with_capacity(size.max(head.len()));
    v.extend_from_slice(head);
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    while v.len() < size {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.truncate(size.max(head.len()));
    v
}

/// The state of an item in iCloud.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemState {
    Live,
    Trashed,
    Expunged,
    /// Deleted for good; only a bare deletion record is left.
    Purged,
}

/// A photo or video in the fake library.
#[derive(Debug, Clone)]
pub struct Item {
    pub asset: String,
    pub master: String,
    pub filename: String,
    pub uti: String,
    pub taken_ms: i64,
    pub tz: i64,
    pub favorite: bool,
    pub hidden: bool,
    pub state: ItemState,
    pub original: String,
    pub thumb: Option<String>,
    pub live: Option<String>,
    pub edited: Option<String>,
    pub video: bool,
    pub asset_tag: u64,
    pub master_tag: u64,
    /// The title (`captionEnc`).
    pub title: Option<String>,
    pub keywords: Vec<String>,
    /// Latitude and longitude.
    pub location: Option<(f64, f64)>,
    pub screenshot: bool,
    /// The original's size in pixels.
    pub original_size: (i64, i64),
    /// Apple's thumbnail's size in pixels.
    pub thumb_size: (i64, i64),
    /// Apple's playable rendition of a video or a Live Photo
    /// (`resVidMed`).
    pub video_rendition: Option<String>,
    /// Who is in it: the `faces` field ([`faces_field`]) and the version of
    /// the picture they were found on.
    pub faces: Option<(Vec<u8>, String)>,
}

/// A face in a made-up `faces` field: the person's record name (or none),
/// the centre from the bottom-left and the size, fractions of the picture.
pub type MadeUpFace<'a> = (Option<&'a str>, f64, f64, f64);

/// The bytes of a `CPLAsset.faces` field (a face analysis, protocol
/// buffers) holding these faces.
pub fn faces_field(faces: &[MadeUpFace<'_>]) -> Vec<u8> {
    fn varint(out: &mut Vec<u8>, mut v: u64) {
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                return;
            }
            out.push(b | 0x80);
        }
    }
    fn bytes(out: &mut Vec<u8>, field: u64, b: &[u8]) {
        varint(out, (field << 3) | 2);
        varint(out, b.len() as u64);
        out.extend_from_slice(b);
    }
    fn double(out: &mut Vec<u8>, field: u64, v: f64) {
        varint(out, (field << 3) | 1);
        out.extend_from_slice(&v.to_bits().to_le_bytes());
    }
    let mut out = vec![0x08, 0x01];
    for (person, cx, cy, size) in faces {
        let mut f = Vec::new();
        if let Some(p) = person {
            bytes(&mut f, 1, p.as_bytes());
        }
        double(&mut f, 2, *cx);
        double(&mut f, 3, *cy);
        double(&mut f, 4, *size);
        varint(&mut f, 5 << 3);
        varint(&mut f, 0);
        bytes(&mut out, 2, &f);
    }
    out
}

#[derive(Debug, Clone)]
struct Rec {
    seq: u64,
    created: u64,
    /// `None`: deleted for good.
    kind: RecKind,
}

#[derive(Debug, Clone)]
enum RecKind {
    Asset(String),
    Master(String),
    Album {
        name: String,
        tag: u64,
    },
    Membership {
        asset: String,
        album: String,
        tag: u64,
    },
    Info,
    JobStatus,
    Person,
    /// A person with a name, maybe merged into another.
    NamedPerson {
        full_name: Option<String>,
        merged_into: Option<String>,
        tag: u64,
    },
    /// The face crop of a person: its image is a file.
    FaceCrop {
        person: String,
        file: String,
        tag: u64,
    },
    Gone,
}

#[derive(Default)]
struct Zone {
    records: BTreeMap<String, Rec>,
}

/// A fault for the next request to an endpoint.
#[derive(Debug, Clone)]
pub enum Fault {
    /// An HTTP status with a CloudKit error body.
    Status(u16, &'static str, Option<u64>),
    /// HTTP 200 whose body (or the zone in it) says THROTTLED.
    ThrottledInBody(u64),
    /// HTTP 421.
    Misdirected,
    /// Downloads: send this many bytes, then break the connection.
    Truncate(usize),
    /// Downloads: answer 410 (the URL expired).
    Gone,
    /// Shared albums: HTTP 330, naming another partition's host.
    WrongPartition,
    /// Downloads: flip bytes (the checksum will not match).
    Corrupt,
    /// `records/modify`: HTTP 200 naming every record with this code.
    RefuseRecords(&'static str),
    /// `records/modify`: take the change, then break the connection
    /// before answering (the client cannot know it went through).
    DropAfterWrite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Endpoint {
    Validate,
    Zones,
    DbChanges,
    ZoneChanges,
    Lookup,
    Modify,
    Query,
    Download,
    /// `drivews` `retrieveItemDetailsInFolders`.
    DriveFolders,
    /// `drivews` `retrieveItemDetails`.
    DriveDetails,
    /// `drivews` `retrieveAppLibraries`.
    DriveAppLibraries,
    /// `docws` `download/by_id`.
    DriveToken,
    /// The download host, for iCloud Drive's files.
    DriveDownload,
    /// CloudKit of `com.apple.clouddocs`.
    DriveZones,
    DriveDbChanges,
    DriveZoneChanges,
    DriveLookup,
    /// `sharedstreams` `webgetalbumslist`.
    SharedAlbums,
    /// `sharedstreams` `webgetassetcount`.
    SharedAssetCount,
    /// `sharedstreams` `webgetassets`.
    SharedAssets,
    /// `sharedstreams` `webgetalbumview`.
    SharedAlbumView,
    /// `sharedstreams` `getchanges`.
    SharedChanges,
    /// The download host, for shared albums' files.
    SharedDownload,
}

#[derive(Default)]
pub struct Counters {
    pub by_endpoint: Mutex<HashMap<Endpoint, u64>>,
    pub ranges: AtomicU64,
    pub empty_tokens: AtomicU64,
    pub bytes: AtomicU64,
    pub empty_pages: AtomicU64,
    /// Records `records/modify` moved to Recently Deleted.
    pub moved: AtomicU64,
    /// `records/modify` requests that asked for anything else (refused).
    pub forbidden_writes: AtomicU64,
    /// Requests that named a `SharedCollection-` zone.
    pub collection_requests: AtomicU64,
}

impl Counters {
    pub fn get(&self, e: Endpoint) -> u64 {
        *self.by_endpoint.lock().unwrap().get(&e).unwrap_or(&0)
    }
}

pub struct State {
    pub items: BTreeMap<String, Item>,
    zones: BTreeMap<String, Zone>,
    seq: u64,
    db_seq: u64,
    pub files: HashMap<String, Arc<Vec<u8>>>,
    pub file_uti: HashMap<String, String>,
    faults: VecDeque<(Endpoint, Fault)>,
    /// Faults for every download of a file.
    pub(crate) file_faults: HashMap<String, Fault>,
    token_generation: u64,
    pub session_valid: bool,
    /// Insert an empty page every N pages of a walk.
    pub empty_page_every: Option<u64>,
    pub page_limit: usize,
    next_file: u64,
    pub url_ttl: i64,
    /// The type byte of the `fileChecksum`s handed out (0x01 is the only
    /// known one).
    pub checksum_type: u8,
    /// Each download waits this long before it answers (a slow line).
    pub download_delay_ms: u64,
    /// Downloads of files of these types wait until the type is let go
    /// ([`Fake::hold_downloads`]).
    pub held_types: HashSet<String>,
    /// The sign-in service and the account login.
    pub identity: crate::apple::Identity,
    /// `records/modify` refuses these assets with this code (as if they
    /// had changed meanwhile, say).
    pub refuse_records: HashMap<String, &'static str>,
    /// Bodies of the `records/modify` requests, as received.
    pub modify_requests: Vec<Value>,
    /// iCloud Drive.
    pub drive: crate::drive::DriveState,
    /// Shared albums.
    pub shared: crate::shared_albums::SharedAlbumsState,
}

#[derive(Clone)]
pub struct Fake {
    pub state: Arc<Mutex<State>>,
    pub counters: Arc<Counters>,
    pub addr: SocketAddr,
}

pub(crate) fn now_s() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn t(kind: &str, v: Value) -> Value {
    json!({"type": kind, "value": v})
}

fn b64(s: &str) -> Value {
    t("ENCRYPTED_BYTES", json!(B64.encode(s.as_bytes())))
}

pub(crate) fn uuid(n: u64) -> String {
    let h = format!(
        "{:032X}",
        (n as u128).wrapping_mul(0x9E37_79B9_7F4A_7C15_F39C_C060_5CED_C835)
    );
    format!(
        "{}-{}-4{}-8{}-{}",
        &h[0..8],
        &h[8..12],
        &h[13..16],
        &h[17..20],
        &h[20..32]
    )
}

impl State {
    fn bump(&mut self) -> u64 {
        self.seq += 1;
        self.db_seq += 1;
        self.seq
    }

    /// A change of the private database that is not a record of the
    /// library (a new zone, say).
    pub(crate) fn bump_db(&mut self) -> u64 {
        self.db_seq += 1;
        self.db_seq
    }

    fn zone(&mut self) -> &mut Zone {
        self.zones.entry("PrimarySync".into()).or_default()
    }

    fn touch(&mut self, name: &str, kind: RecKind) {
        let seq = self.bump();
        let z = self.zone();
        let created = z.records.get(name).map_or(seq, |r| r.created);
        z.records
            .insert(name.to_owned(), Rec { seq, created, kind });
        // The library's counters change with every change.
        let seq = self.bump();
        let z = self.zone();
        let created = z
            .records
            .get("PrimarySync-0000-LI")
            .map_or(seq, |r| r.created);
        z.records.insert(
            "PrimarySync-0000-LI".into(),
            Rec {
                seq,
                created,
                kind: RecKind::Info,
            },
        );
    }

    fn add_file(&mut self, uti: &str, size: usize) -> String {
        self.next_file += 1;
        let key = format!("f{}", self.next_file);
        let bytes = content(uti, size, self.next_file);
        self.files.insert(key.clone(), Arc::new(bytes));
        self.file_uti.insert(key.clone(), uti.to_owned());
        key
    }

    /// Stores given bytes as a file.
    pub(crate) fn put_file(&mut self, uti: &str, bytes: Vec<u8>) -> String {
        self.next_file += 1;
        let key = format!("f{}", self.next_file);
        self.files.insert(key.clone(), Arc::new(bytes));
        self.file_uti.insert(key.clone(), uti.to_owned());
        key
    }

    fn checksum_of(&self, key: &str) -> String {
        file_checksum(&self.files[key])
    }

    pub(crate) fn asset_json(&self, it: &Item, base: &str) -> Value {
        let mut f = json!({
            "masterRef": t("REFERENCE", json!({"recordName": it.master, "action": "DELETE_SELF",
                "zoneID": {"zoneName": "PrimarySync", "ownerRecordName": OWNER, "zoneType": "REGULAR_CUSTOM_ZONE"}})),
            "assetDate": t("TIMESTAMP", json!(it.taken_ms)),
            "addedDate": t("TIMESTAMP", json!(it.taken_ms + 60_000)),
            "timeZoneOffset": t("INT64", json!(it.tz)),
            "timeZoneNameEnc": b64("Europe/Lisbon"),
            "isFavorite": t("INT64", json!(i64::from(it.favorite))),
            "isHidden": t("INT64", json!(i64::from(it.hidden))),
            "trashReason": t("INT64", json!(0)),
            "assetSubtypeV2": t("INT64", json!(if it.uti == "public.png" || it.screenshot { 3 } else { 0 })),
            "orientation": t("INT64", json!(1)),
            // Milliseconds, as iCloud sends them: two seconds.
            "duration": t("INT64", json!(if it.video { 2000 } else { 0 })),
            "adjustmentRenderType": t("INT64", json!(0)),
            "people": t("UNKNOWN_LIST", json!([])),
            "facesVersion": t("INT64", json!(0)),
        });
        if let Some(e) = &it.edited {
            f["adjustmentType"] = t("STRING", json!("com.apple.photo"));
            self.resource(
                &mut f,
                "resJPEGFull",
                e,
                it.original_size.0,
                it.original_size.1,
                base,
            );
        }
        if let Some(title) = &it.title {
            f["captionEnc"] = b64(title);
        }
        if !it.keywords.is_empty() {
            // An XML property list (as readable as Apple's binary one).
            let items: String = it
                .keywords
                .iter()
                .map(|k| format!("<string>{}</string>", xml_escape(k)))
                .collect();
            f["keywordsEnc"] = b64(&format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><array>{items}</array></plist>"
            ));
        }
        if let Some((lat, lon)) = it.location {
            f["locationLatitude"] = t("DOUBLE", json!(lat));
            f["locationLongitude"] = t("DOUBLE", json!(lon));
        }
        if let Some((faces, found_on)) = &it.faces {
            f["faces"] = t("ENCRYPTED_BYTES", json!(B64.encode(faces)));
            f["facesVersion"] = t("INT64", json!(15));
            f["facesAdjustmentsFingerprint"] = t("STRING", json!(found_on));
        }
        let mut rec = json!({
            "recordName": it.asset,
            "recordType": "CPLAsset",
            "recordChangeTag": format!("a{}", it.asset_tag),
            "deleted": false,
            "created": {"timestamp": it.taken_ms, "userRecordName": OWNER, "deviceID": "1"},
            "modified": {"timestamp": it.taken_ms, "userRecordName": OWNER, "deviceID": "1"},
            "pluginFields": {},
        });
        match it.state {
            ItemState::Trashed => {
                f["isDeleted"] = t("INT64", json!(1));
                f["isExpunged"] = t("INT64", json!(0));
                f["trashReason"] = t("INT64", json!(1));
                f["dateExpunged"] = t("TIMESTAMP", json!(now_s() * 1000 + 30 * 86_400_000));
            }
            ItemState::Expunged => {
                f["isDeleted"] = t("INT64", json!(1));
                f["isExpunged"] = t("INT64", json!(1));
                f["trashReason"] = t("INT64", json!(1));
                rec["expirationTime"] = json!(now_s() + 10 * 86_400);
            }
            _ => {}
        }
        rec["fields"] = f;
        rec
    }

    fn resource(&self, f: &mut Value, prefix: &str, key: &str, w: i64, h: i64, base: &str) {
        let bytes = &self.files[key];
        let mut raw = B64.decode(self.checksum_of(key)).unwrap();
        raw[0] = self.checksum_type;
        let sum = B64.encode(raw);
        let uti = &self.file_uti[key];
        f[format!("{prefix}Res")] = t(
            "ASSETID",
            json!({
                "size": bytes.len(),
                "downloadURL": format!("{base}/dl/{key}/${{f}}?o=AbC&v=1&e={}", now_s() + self.url_ttl),
                "fileChecksum": sum,
                "referenceChecksum": "AWZha2VyZWZlcmVuY2VjaGVja3N1bQ==",
                "wrappingKey": "AAAAAAAAAAAAAAAAAAAAAA==",
            }),
        );
        f[format!("{prefix}FileType")] = t("STRING", json!(uti));
        f[format!("{prefix}Width")] = t("INT64", json!(w));
        f[format!("{prefix}Height")] = t("INT64", json!(h));
        f[format!("{prefix}Fingerprint")] = t("STRING", json!(sum));
        f[format!("{prefix}FileSize")] = t("INT64", json!(bytes.len()));
    }

    pub(crate) fn master_json(&self, it: &Item, base: &str) -> Value {
        let mut f = json!({
            "filenameEnc": b64(&it.filename),
            "itemType": t("STRING", json!(it.uti)),
            "originalOrientation": t("INT64", json!(1)),
            "dataClassType": t("INT64", json!(1)),
            "importedByBundleIdentifierEnc": b64("com.apple.Photos"),
        });
        let (w, h) = it.original_size;
        self.resource(&mut f, "resOriginal", &it.original, w, h, base);
        if let Some(th) = &it.thumb {
            let (tw, th_) = it.thumb_size;
            self.resource(&mut f, "resJPEGThumb", th, tw, th_, base);
        }
        if let Some(l) = &it.live {
            self.resource(&mut f, "resOriginalVidCompl", l, w, h, base);
        }
        if let Some(v) = &it.video_rendition {
            self.resource(&mut f, "resVidMed", v, 320, 240, base);
        }
        match it.state {
            ItemState::Trashed => {
                f["isDeleted"] = t("INT64", json!(1));
                f["dateExpunged"] = t("TIMESTAMP", json!(now_s() * 1000 + 30 * 86_400_000));
            }
            ItemState::Expunged => {
                f["isDeleted"] = t("INT64", json!(1));
                f["isExpunged"] = t("INT64", json!(1));
            }
            _ => {}
        }
        json!({
            "recordName": it.master,
            "recordType": "CPLMaster",
            "recordChangeTag": format!("m{}", it.master_tag),
            "deleted": false,
            "fields": f,
        })
    }

    fn record_json(&self, name: &str, rec: &Rec, base: &str) -> Value {
        match &rec.kind {
            RecKind::Asset(id) => self.asset_json(&self.items[id], base),
            RecKind::Master(id) => self.master_json(&self.items[id], base),
            RecKind::Album { name: n, tag } => json!({
                "recordName": name, "recordType": "CPLAlbum", "recordChangeTag": format!("al{tag}"),
                "fields": {"albumNameEnc": b64(n), "albumType": t("INT64", json!(0)),
                           "position": t("INT64", json!(1024)), "isDeleted": t("INT64", json!(0))},
            }),
            RecKind::Membership { asset, album, tag } => json!({
                "recordName": name, "recordType": "CPLContainerRelation", "recordChangeTag": format!("r{tag}"),
                "fields": {"containerId": t("STRING", json!(album)), "itemId": t("STRING", json!(asset)),
                           "position": t("INT64", json!(1)), "isKeyAsset": t("INT64", json!(0))},
            }),
            RecKind::Info => json!({
                "recordName": name, "recordType": "CPLLibraryInfo", "recordChangeTag": format!("li{}", rec.seq),
                "fields": {"photosCount": t("INT64", json!(self.items.values().filter(|i| i.state == ItemState::Live).count())),
                           "featureVersion": t("INT64", json!(21))},
            }),
            RecKind::JobStatus => json!({
                "recordName": name, "recordType": "CPLJobStatus", "recordChangeTag": "js1",
                "fields": {"result": t("BYTES", json!("CgA="))},
            }),
            RecKind::Person => json!({
                "recordName": name, "recordType": "CPLPerson", "recordChangeTag": "p1",
                "fields": {"displayName": t("ENCRYPTED_BYTES", json!("")), "personType": t("INT64", json!(0))},
            }),
            RecKind::NamedPerson {
                full_name,
                merged_into,
                tag,
            } => {
                let mut f = json!({
                    "displayName": t("ENCRYPTED_BYTES", json!("")),
                    "personType": t("INT64", json!(0)),
                    "verifiedType": t("INT64", json!(if merged_into.is_some() { -2 } else { 1 })),
                    // Contact details, which a copy must not keep.
                    "contactDescriptor": t("BYTES", json!(B64.encode("made-up contact card"))),
                });
                if let Some(n) = full_name {
                    f["personFullNameEnc"] = b64(n);
                }
                if let Some(m) = merged_into {
                    f["mergeTargetRef"] = t(
                        "REFERENCE",
                        json!({"recordName": m, "action": "NONE",
                        "zoneID": {"zoneName": "PrimarySync"}}),
                    );
                }
                json!({"recordName": name, "recordType": "CPLPerson",
                       "recordChangeTag": format!("pn{tag}"), "fields": f})
            }
            RecKind::FaceCrop { person, file, tag } => {
                let mut f = json!({
                    "personRef": t("REFERENCE", json!({"recordName": person, "action": "NONE",
                        "zoneID": {"zoneName": "PrimarySync"}})),
                    "type": t("INT64", json!(5)),
                });
                self.resource(&mut f, "resFaceCrop", file, 256, 256, base);
                json!({"recordName": name, "recordType": "CPLFaceCrop",
                       "recordChangeTag": format!("fc{tag}"), "fields": f})
            }
            RecKind::Gone => json!({"recordName": name, "deleted": true}),
        }
    }
}

/// Text safe inside an XML element.
fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// What to put in a new item.
#[derive(Debug, Clone)]
pub struct NewItem {
    pub filename: String,
    pub uti: &'static str,
    pub size: usize,
    pub taken_ms: i64,
    pub thumb: bool,
    pub live: bool,
    pub video: bool,
    /// The original's bytes (generated from `uti` and `size` when unset).
    pub content: Option<Vec<u8>>,
    /// Apple's thumbnail's bytes, and its size in pixels.
    pub thumb_content: Option<(Vec<u8>, (i64, i64))>,
    /// The Live Photo video's bytes.
    pub live_content: Option<Vec<u8>>,
    /// The original's size in pixels.
    pub original_size: (i64, i64),
    pub title: Option<String>,
    pub keywords: Vec<String>,
    pub location: Option<(f64, f64)>,
    pub favorite: bool,
    pub hidden: bool,
    pub screenshot: bool,
    /// Bytes of Apple's playable rendition (`resVidMed`, H.264).
    pub video_rendition: Option<Vec<u8>>,
}

impl NewItem {
    pub fn photo(n: u64) -> Self {
        Self {
            filename: format!("IMG_{n:04}.HEIC"),
            uti: "public.heic",
            size: 2048 + (n as usize % 7) * 512,
            // About one photo an hour from 2020 on.
            taken_ms: 1_577_836_800_000 + n as i64 * 3_600_000,
            thumb: true,
            live: false,
            video: false,
            content: None,
            thumb_content: None,
            live_content: None,
            original_size: (4032, 3024),
            title: None,
            keywords: Vec::new(),
            location: None,
            favorite: false,
            hidden: false,
            screenshot: false,
            video_rendition: None,
        }
    }
}

impl State {
    /// A new item (its files stored), in no zone yet.
    pub(crate) fn make_item(&mut self, n: u64, new: NewItem) -> Item {
        let original = match new.content {
            Some(bytes) => self.put_file(new.uti, bytes),
            None => self.add_file(new.uti, new.size),
        };
        let thumb_size = new.thumb_content.as_ref().map_or((480, 360), |(_, wh)| *wh);
        let thumb = match new.thumb_content {
            Some((bytes, _)) => Some(self.put_file("public.jpeg", bytes)),
            None => new.thumb.then(|| self.add_file("public.jpeg", 600)),
        };
        let video_rendition = new
            .video_rendition
            .map(|bytes| self.put_file("com.apple.quicktime-movie", bytes));
        let live = match new.live_content {
            Some(bytes) => Some(self.put_file("com.apple.quicktime-movie", bytes)),
            None => new
                .live
                .then(|| self.add_file("com.apple.quicktime-movie", 1500)),
        };
        let master = self.checksum_of(&original);
        let asset = uuid(n + 1);
        Item {
            asset: asset.clone(),
            master: master.clone(),
            filename: new.filename,
            uti: new.uti.to_owned(),
            taken_ms: new.taken_ms,
            tz: 3600,
            favorite: new.favorite,
            hidden: new.hidden,
            state: ItemState::Live,
            original,
            thumb,
            live,
            edited: None,
            video: new.video,
            asset_tag: 1,
            master_tag: 1,
            title: new.title,
            keywords: new.keywords,
            location: new.location,
            screenshot: new.screenshot,
            original_size: new.original_size,
            thumb_size,
            video_rendition,
            faces: None,
        }
    }
}

impl Fake {
    pub fn start() -> Self {
        let state = Arc::new(Mutex::new(State {
            items: BTreeMap::new(),
            zones: BTreeMap::new(),
            seq: 0,
            db_seq: 0,
            files: HashMap::new(),
            file_uti: HashMap::new(),
            faults: VecDeque::new(),
            file_faults: HashMap::new(),
            token_generation: 1,
            session_valid: true,
            empty_page_every: None,
            page_limit: 200,
            next_file: 0,
            url_ttl: 900,
            checksum_type: 1,
            download_delay_ms: 0,
            held_types: HashSet::new(),
            identity: crate::apple::Identity::default(),
            refuse_records: HashMap::new(),
            modify_requests: Vec::new(),
            drive: crate::drive::DriveState::new(),
            shared: crate::shared_albums::SharedAlbumsState::new(),
        }));
        {
            let mut s = state.lock().unwrap();
            // Records a real zone has besides photos.
            s.touch(
                "----Root-Folder----",
                RecKind::Album {
                    name: String::new(),
                    tag: 1,
                },
            );
            s.touch("PrimarySync-0000-JS", RecKind::JobStatus);
            s.touch(&uuid(999_999), RecKind::Person);
            // Deletions remembered from before (never seen by the engine).
            for n in 0..3 {
                s.touch(&format!("GONE-{n}"), RecKind::Gone);
            }
        }
        let counters = Arc::new(Counters::default());
        let (tx, rx) = std::sync::mpsc::channel();
        let st = state.clone();
        let co = counters.clone();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                tx.send(listener.local_addr().unwrap()).unwrap();
                loop {
                    let (stream, _) = match listener.accept().await {
                        Ok(s) => s,
                        Err(_) => continue,
                    };
                    let st = st.clone();
                    let co = co.clone();
                    let addr = stream.local_addr().unwrap();
                    tokio::spawn(async move {
                        let svc = service_fn(move |req| {
                            let st = st.clone();
                            let co = co.clone();
                            async move { Ok::<_, Infallible>(handle(st, co, addr, req).await) }
                        });
                        let _ = http1::Builder::new()
                            .serve_connection(TokioIo::new(stream), svc)
                            .await;
                    });
                }
            });
        });
        let addr = rx.recv().unwrap();
        Self {
            state,
            counters,
            addr,
        }
    }

    pub fn base(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn realm(&self) -> icv_icloud::Realm {
        icv_icloud::Realm {
            auth: format!("{}/appleauth/auth", self.base()),
            home: self.base(),
            setup: format!("{}/setup/ws/1", self.base()),
        }
    }

    pub fn add(&self, n: u64, new: NewItem) -> String {
        let mut s = self.state.lock().unwrap();
        let item = s.make_item(n, new);
        let (asset, master) = (item.asset.clone(), item.master.clone());
        s.items.insert(asset.clone(), item);
        s.touch(&master, RecKind::Master(asset.clone()));
        s.touch(&asset, RecKind::Asset(asset.clone()));
        asset
    }

    /// Adds an item whose original is the given content.
    pub fn add_content(
        &self,
        n: u64,
        filename: &str,
        uti: &str,
        bytes: Vec<u8>,
        video: bool,
    ) -> String {
        let mut s = self.state.lock().unwrap();
        s.next_file += 1;
        let original = format!("f{}", s.next_file);
        s.files.insert(original.clone(), Arc::new(bytes));
        s.file_uti.insert(original.clone(), uti.to_owned());
        let master = s.checksum_of(&original);
        let asset = uuid(n + 1);
        let item = Item {
            asset: asset.clone(),
            master: master.clone(),
            filename: filename.to_owned(),
            uti: uti.to_owned(),
            taken_ms: 1_600_000_000_000 + n as i64 * 60_000,
            tz: 0,
            favorite: false,
            hidden: false,
            state: ItemState::Live,
            original,
            thumb: None,
            live: None,
            edited: None,
            video,
            asset_tag: 1,
            master_tag: 1,
            title: None,
            keywords: Vec::new(),
            location: None,
            screenshot: false,
            original_size: (4032, 3024),
            thumb_size: (480, 360),
            video_rendition: None,
            faces: None,
        };
        s.items.insert(asset.clone(), item);
        s.touch(&master, RecKind::Master(asset.clone()));
        s.touch(&asset, RecKind::Asset(asset.clone()));
        asset
    }

    pub fn add_photos(&self, from: u64, count: u64) -> Vec<String> {
        (from..from + count)
            .map(|n| self.add(n, NewItem::photo(n)))
            .collect()
    }

    fn change_asset(&self, asset: &str, master_too: bool, f: impl FnOnce(&mut Item)) {
        let mut s = self.state.lock().unwrap();
        let it = s.items.get_mut(asset).expect("no such item");
        f(it);
        it.asset_tag += 1;
        if master_too {
            it.master_tag += 1;
        }
        let master = it.master.clone();
        let a = asset.to_owned();
        if master_too {
            s.touch(&master, RecKind::Master(a.clone()));
        }
        s.touch(&a, RecKind::Asset(a.clone()));
    }

    pub fn favorite(&self, asset: &str, on: bool) {
        self.change_asset(asset, false, |i| i.favorite = on);
    }

    /// Who is in an item: its faces, found on the version `found_on`
    /// (`UNADJUSTED` or an edit's fingerprint); `None` takes the field away.
    pub fn set_faces(&self, asset: &str, faces: Option<(&[MadeUpFace<'_>], &str)>) {
        self.change_asset(asset, false, |i| {
            i.faces = faces.map(|(f, on)| (faces_field(f), on.to_owned()));
        });
    }

    /// Adds or renames a person (`CPLPerson`, with made-up contact details);
    /// returns its record name. `n` makes the name.
    pub fn person(&self, n: u64, full_name: Option<&str>) -> String {
        let name = uuid(500_000 + n);
        let mut s = self.state.lock().unwrap();
        let tag = s.seq + 1;
        let merged_into = match s.zone().records.get(&name).map(|r| r.kind.clone()) {
            Some(RecKind::NamedPerson { merged_into, .. }) => merged_into,
            _ => None,
        };
        s.touch(
            &name,
            RecKind::NamedPerson {
                full_name: full_name.map(str::to_owned),
                merged_into,
                tag,
            },
        );
        name
    }

    /// Merges a person into another (both made with [`Fake::person`]).
    pub fn merge_person(&self, person: &str, into: &str) {
        let mut s = self.state.lock().unwrap();
        let tag = s.seq + 1;
        let full_name = match s.zone().records.get(person).map(|r| r.kind.clone()) {
            Some(RecKind::NamedPerson { full_name, .. }) => full_name,
            _ => None,
        };
        s.touch(
            person,
            RecKind::NamedPerson {
                full_name,
                merged_into: Some(into.to_owned()),
                tag,
            },
        );
    }

    /// Adds a face crop of a person whose image is `jpeg`; returns its
    /// record name.
    pub fn face_crop(&self, n: u64, person: &str, jpeg: Vec<u8>) -> String {
        let name = uuid(600_000 + n);
        let mut s = self.state.lock().unwrap();
        let file = s.put_file("public.jpeg", jpeg);
        let tag = s.seq + 1;
        s.touch(
            &name,
            RecKind::FaceCrop {
                person: person.to_owned(),
                file,
                tag,
            },
        );
        name
    }

    pub fn hide(&self, asset: &str, on: bool) {
        self.change_asset(asset, false, |i| i.hidden = on);
    }

    pub fn trash(&self, asset: &str) {
        self.change_asset(asset, true, |i| i.state = ItemState::Trashed);
    }

    pub fn restore(&self, asset: &str) {
        self.change_asset(asset, true, |i| i.state = ItemState::Live);
    }

    pub fn expunge(&self, asset: &str) {
        self.change_asset(asset, true, |i| i.state = ItemState::Expunged);
    }

    /// Moves where an item was taken (or forgets it, with `None`).
    pub fn locate(&self, asset: &str, location: Option<(f64, f64)>) {
        self.change_asset(asset, false, |i| i.location = location);
    }

    /// Edits an item: a new edited full-size rendition on the asset.
    pub fn edit(&self, asset: &str) {
        let key = {
            let mut s = self.state.lock().unwrap();
            s.add_file("public.jpeg", 3000)
        };
        self.change_asset(asset, false, |i| i.edited = Some(key));
    }

    /// Deletes an item for good: only bare deletion records are left.
    pub fn purge(&self, asset: &str) {
        let mut s = self.state.lock().unwrap();
        let master = {
            let it = s.items.get_mut(asset).unwrap();
            it.state = ItemState::Purged;
            it.master.clone()
        };
        s.touch(&master, RecKind::Gone);
        s.touch(asset, RecKind::Gone);
    }

    /// Removes an item without leaving any trace in the change feed (as if
    /// its deletion was forgotten): only a full listing notices.
    pub fn vanish(&self, asset: &str) {
        let mut s = self.state.lock().unwrap();
        let master = s.items[asset].master.clone();
        s.items.get_mut(asset).unwrap().state = ItemState::Purged;
        let z = s.zone();
        z.records.remove(asset);
        z.records.remove(&master);
    }

    /// Downloads of files of type `uti` wait from now on (each until
    /// [`Fake::release_downloads`]).
    pub fn hold_downloads(&self, uti: &str) {
        self.state.lock().unwrap().held_types.insert(uti.to_owned());
    }

    /// Lets the held downloads of `uti` go.
    pub fn release_downloads(&self, uti: &str) {
        self.state.lock().unwrap().held_types.remove(uti);
    }

    /// Lists the item's master without its asset from now on, as iCloud
    /// may for a while (or for good), until [`Fake::attach_asset`].
    pub fn detach_asset(&self, asset: &str) {
        let mut s = self.state.lock().unwrap();
        s.zone().records.remove(asset);
    }

    /// Lists a detached asset again, as a change.
    pub fn attach_asset(&self, asset: &str) {
        let mut s = self.state.lock().unwrap();
        s.touch(asset, RecKind::Asset(asset.to_owned()));
    }

    pub fn add_album(&self, name: &str) -> String {
        let mut s = self.state.lock().unwrap();
        let id = uuid(1_000_000 + s.seq);
        s.touch(
            &id,
            RecKind::Album {
                name: name.to_owned(),
                tag: 1,
            },
        );
        id
    }

    pub fn add_to_album(&self, asset: &str, album: &str) {
        let mut s = self.state.lock().unwrap();
        s.touch(
            &format!("{asset}-IN-{album}"),
            RecKind::Membership {
                asset: asset.to_owned(),
                album: album.to_owned(),
                tag: 1,
            },
        );
    }

    pub fn remove_from_album(&self, asset: &str, album: &str) {
        let mut s = self.state.lock().unwrap();
        s.touch(&format!("{asset}-IN-{album}"), RecKind::Gone);
    }

    /// Deletes an album in iCloud (its relations go with it, as Apple's
    /// change feed reports them).
    pub fn delete_album(&self, album: &str, members: &[&str]) {
        let mut s = self.state.lock().unwrap();
        for asset in members {
            s.touch(&format!("{asset}-IN-{album}"), RecKind::Gone);
        }
        s.touch(album, RecKind::Gone);
    }

    /// Makes every token handed out so far invalid.
    pub fn reject_tokens(&self) {
        self.state.lock().unwrap().token_generation += 1;
    }

    pub fn fail_next(&self, endpoint: Endpoint, fault: Fault) {
        self.state
            .lock()
            .unwrap()
            .faults
            .push_back((endpoint, fault));
    }

    pub fn fail_file(&self, key: &str, fault: Fault) {
        self.state
            .lock()
            .unwrap()
            .file_faults
            .insert(key.to_owned(), fault);
    }

    pub fn clear_file_faults(&self) {
        self.state.lock().unwrap().file_faults.clear();
    }

    pub fn item(&self, asset: &str) -> Item {
        self.state.lock().unwrap().items[asset].clone()
    }

    pub fn file(&self, key: &str) -> Arc<Vec<u8>> {
        self.state.lock().unwrap().files[key].clone()
    }

    /// Replaces a file's content (a new version in iCloud).
    pub fn replace_original(&self, asset: &str) {
        let key = {
            let mut s = self.state.lock().unwrap();
            let uti = s.items[asset].uti.clone();
            s.add_file(&uti, 4096)
        };
        self.change_asset(asset, true, |i| i.original = key);
    }

    pub fn count(&self, e: Endpoint) -> u64 {
        self.counters.get(e)
    }

    /// `records/modify` refuses this asset with `code` from now on
    /// (`None`: takes it again).
    pub fn refuse_record(&self, asset: &str, code: Option<&'static str>) {
        let mut s = self.state.lock().unwrap();
        match code {
            Some(c) => s.refuse_records.insert(asset.to_owned(), c),
            None => s.refuse_records.remove(asset),
        };
    }

    /// The bodies of the `records/modify` requests so far.
    pub fn modify_requests(&self) -> Vec<Value> {
        self.state.lock().unwrap().modify_requests.clone()
    }

    /// How many records `records/modify` moved to Recently Deleted.
    pub fn moved(&self) -> u64 {
        self.counters.moved.load(Ordering::Relaxed)
    }

    /// How many `records/modify` requests asked for anything but that.
    pub fn forbidden_writes(&self) -> u64 {
        self.counters.forbidden_writes.load(Ordering::Relaxed)
    }

    /// Adds an Apple ID to the sign-in stand-in and makes `/validate` need
    /// a web session it gave out.
    pub fn add_apple_account(&self, account: crate::apple::AppleAccount) {
        let mut s = self.state.lock().unwrap();
        s.identity.strict = true;
        s.identity.add_account(account);
    }

    /// Runs `f` on the sign-in stand-in.
    pub fn apple<T>(&self, f: impl FnOnce(&mut crate::apple::Identity) -> T) -> T {
        f(&mut self.state.lock().unwrap().identity)
    }

    /// The code the Apple ID's trusted devices show now.
    pub fn device_code(&self, apple_id: &str) -> Option<String> {
        self.apple(|i| i.current_code(apple_id))
    }

    pub fn apple_stats(&self, apple_id: &str) -> crate::apple::AppleStats {
        self.apple(|i| i.stats(apple_id))
    }
}

pub(crate) fn take_fault(s: &mut State, e: Endpoint) -> Option<Fault> {
    let i = s.faults.iter().position(|(x, _)| *x == e)?;
    s.faults.remove(i).map(|(_, f)| f)
}

pub(crate) fn json_response(status: u16, v: Value) -> Response<Body> {
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Body::full(v.to_string().into_bytes()))
        .unwrap()
}

pub(crate) fn ck_error(status: u16, code: &str, retry_after: Option<u64>) -> Response<Body> {
    let mut v = json!({"serverErrorCode": code, "reason": code, "uuid": "x"});
    if let Some(r) = retry_after {
        v["retryAfter"] = json!(r);
    }
    json_response(status, v)
}

/// Parses `tok:<gen>:<seq>:<nonce>`.
fn parse_token(t: &str, generation: u64) -> Option<u64> {
    let mut p = t.split(':');
    if p.next()? != "tok" {
        return None;
    }
    let g: u64 = p.next()?.parse().ok()?;
    let seq: u64 = p.next()?.parse().ok()?;
    (g == generation).then_some(seq)
}

static NONCE: AtomicU64 = AtomicU64::new(1);

fn token(generation: u64, seq: u64) -> String {
    format!(
        "tok:{generation}:{seq}:{}",
        NONCE.fetch_add(1, Ordering::Relaxed)
    )
}

async fn handle(
    state: Arc<Mutex<State>>,
    counters: Arc<Counters>,
    addr: SocketAddr,
    req: Request<Incoming>,
) -> Response<Body> {
    use http_body_util::BodyExt;
    let path = req.uri().path().to_owned();
    let query = req.uri().query().unwrap_or("").to_owned();
    let method = req.method().as_str().to_owned();
    let headers = req.headers().clone();
    let base = format!("http://{addr}");
    let range = req
        .headers()
        .get("range")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let body = req
        .into_body()
        .collect()
        .await
        .map(|b| b.to_bytes())
        .unwrap_or_default();
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    // For tests driven from outside (a browser): the code an Apple ID's
    // devices show now.
    if path == "/_stand-in/code" {
        let apple_id = query
            .split('&')
            .find_map(|p| p.strip_prefix("appleId="))
            .map(|v| v.replace("%40", "@"))
            .unwrap_or_default();
        let code = state.lock().unwrap().identity.current_code(&apple_id);
        return json_response(200, json!({ "appleId": apple_id, "code": code }));
    }
    {
        let mut s = state.lock().unwrap();
        let asked = crate::apple::Asked {
            method: &method,
            path: &path,
            headers: &headers,
            body: &body,
            now: now_s(),
            base: &base,
        };
        if let Some(a) = s.identity.handle(&asked) {
            return answer(a);
        }
    }
    let strict = state.lock().unwrap().identity.strict;
    let drive = path.starts_with("/drivews/")
        || path.starts_with("/docws/")
        || path.starts_with("/ddl/")
        || path.contains("/com.apple.clouddocs/");
    let shared_albums = path.contains("/sharedstreams/") || path.starts_with("/ssdl/");
    let mut res = if drive {
        crate::drive::handle(state, counters, &path, &query, &base, range, body).await
    } else if shared_albums {
        crate::shared_albums::handle(state, counters, &path, &base, &headers, range, body)
    } else {
        handle_icloud(state, counters, path, base, range, body).await
    };
    if !strict && res.status().is_success() {
        // Without the sign-in stand-in, every session counts as signed in.
        res.headers_mut().append(
            "set-cookie",
            hyper::header::HeaderValue::from_static(
                "X-APPLE-WEBAUTH-TOKEN=\"v=2:t=fake\"; Path=/; HttpOnly",
            ),
        );
    }
    res
}

fn answer(a: crate::apple::Answer) -> Response<Body> {
    let mut b = Response::builder().status(a.status);
    for (k, v) in &a.headers {
        b = b.header(k.as_str(), v.as_str());
    }
    match a.body {
        Some(v) => b
            .header("content-type", "application/json")
            .body(Body::full(v.to_string().into_bytes()))
            .unwrap(),
        None => b.body(Body::full(Vec::new())).unwrap(),
    }
}

async fn handle_icloud(
    state: Arc<Mutex<State>>,
    counters: Arc<Counters>,
    path: String,
    base: String,
    range: Option<String>,
    body: Value,
) -> Response<Body> {
    let endpoint = if path.ends_with("/validate") {
        Endpoint::Validate
    } else if path.ends_with("/zones/list") {
        Endpoint::Zones
    } else if path.ends_with("/changes/database") {
        Endpoint::DbChanges
    } else if path.ends_with("/changes/zone") {
        Endpoint::ZoneChanges
    } else if path.ends_with("/records/lookup") {
        Endpoint::Lookup
    } else if path.ends_with("/records/modify") {
        Endpoint::Modify
    } else if path.ends_with("/records/query") {
        Endpoint::Query
    } else if path.starts_with("/dl/") {
        Endpoint::Download
    } else {
        return json_response(404, json!({"serverErrorCode": "NOT_FOUND"}));
    };
    *counters
        .by_endpoint
        .lock()
        .unwrap()
        .entry(endpoint)
        .or_default() += 1;
    if endpoint == Endpoint::Download {
        let delay = state.lock().unwrap().download_delay_ms;
        if delay > 0 {
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
        let key = path
            .trim_start_matches("/dl/")
            .split('/')
            .next()
            .unwrap_or("");
        loop {
            let held = {
                let s = state.lock().unwrap();
                s.file_uti
                    .get(key)
                    .is_some_and(|uti| s.held_types.contains(uti))
            };
            if !held {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    let mut s = state.lock().unwrap();
    let fault = take_fault(&mut s, endpoint);
    match fault {
        Some(Fault::Status(code, err, ra)) => return ck_error(code, err, ra),
        Some(Fault::Misdirected) => return ck_error(421, "MISDIRECTED", None),
        Some(Fault::ThrottledInBody(ra)) if endpoint != Endpoint::ZoneChanges => {
            return ck_error(200, "THROTTLED", Some(ra));
        }
        _ => {}
    }
    let shared = path.contains("/shared/");
    if matches!(
        endpoint,
        Endpoint::ZoneChanges | Endpoint::Query | Endpoint::Lookup
    ) && let Some(zone) = crate::shared_albums::names_collection(&body)
    {
        return crate::shared_albums::collection_answer(
            &s, &counters, endpoint, &zone, shared, &base, &body,
        );
    }
    match endpoint {
        Endpoint::Validate => {
            if !s.session_valid {
                return json_response(421, json!({}));
            }
            json_response(
                200,
                json!({
                    "dsInfo": {"dsid": "1234567", "hsaVersion": 2, "isWebAccessAllowed": true},
                    "hsaTrustedBrowser": true,
                    "hsaChallengeRequired": false,
                    "webservices": {
                        "ckdatabasews": {"url": base, "status": "active", "pcsRequired": true},
                        "drivews": {"url": format!("{base}/drivews"), "status": "active", "pcsRequired": true},
                        "docws": {"url": format!("{base}/docws"), "status": "active", "pcsRequired": true},
                        "sharedstreams": {"url": format!("{base}{}", crate::shared_albums::SERVICE_PATH), "status": "active"},
                    },
                }),
            )
        }
        Endpoint::Zones => {
            let mut zones: Vec<Value> = if shared {
                vec![]
            } else {
                vec![json!({
                    "zoneID": {"zoneName": "PrimarySync", "ownerRecordName": OWNER, "zoneType": "REGULAR_CUSTOM_ZONE"},
                    "syncToken": token(s.token_generation, s.seq), "atomic": true,
                })]
            };
            // Shared albums of the newer kind: the owner's private
            // database, a member's shared one.
            zones.extend(
                s.shared
                    .collections
                    .iter()
                    .filter(|c| c.listed && c.owned != shared)
                    .map(|c| json!({"zoneID": c.zone_id(), "atomic": true})),
            );
            json_response(200, json!({"zones": zones}))
        }
        Endpoint::DbChanges => {
            let since = match body.get("syncToken").and_then(Value::as_str) {
                None => Some(0),
                Some("") => {
                    counters.empty_tokens.fetch_add(1, Ordering::Relaxed);
                    return ck_error(500, "INTERNAL_ERROR", None);
                }
                Some(tk) => {
                    let mut p = tk.split(':');
                    match (
                        p.next(),
                        p.next().and_then(|g| g.parse::<u64>().ok()),
                        p.next().and_then(|q| q.parse::<u64>().ok()),
                    ) {
                        (Some("db"), Some(g), Some(q)) if g == s.token_generation => Some(q),
                        _ => None,
                    }
                }
            };
            let Some(since) = since else {
                return ck_error(400, "BAD_REQUEST", None);
            };
            let mut zones: Vec<Value> = if !shared && s.db_seq > since {
                vec![
                    json!({"zoneID": {"zoneName": "PrimarySync", "ownerRecordName": OWNER, "zoneType": "REGULAR_CUSTOM_ZONE"}}),
                ]
            } else {
                vec![]
            };
            zones.extend(
                s.shared
                    .collections
                    .iter()
                    .filter(|c| c.owned != shared && c.changed_at > since)
                    .map(|c| json!({"zoneID": c.zone_id()})),
            );
            json_response(
                200,
                json!({"syncToken": format!("db:{}:{}:{}", s.token_generation, s.db_seq, NONCE.fetch_add(1, Ordering::Relaxed)),
                       "moreComing": false, "zones": zones}),
            )
        }
        Endpoint::ZoneChanges => {
            let q = &body["zones"][0];
            let zone = q["zoneID"]["zoneName"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let zone_id = json!({"zoneName": zone, "ownerRecordName": OWNER, "zoneType": "REGULAR_CUSTOM_ZONE"});
            if let Some(Fault::ThrottledInBody(ra)) = fault {
                return json_response(
                    200,
                    json!({"zones": [{"zoneID": zone_id,
                    "serverErrorCode": "THROTTLED", "reason": "slow down", "retryAfter": ra}]}),
                );
            }
            if shared || zone != "PrimarySync" {
                return json_response(
                    200,
                    json!({"zones": [{"zoneID": zone_id,
                    "serverErrorCode": "ZONE_NOT_FOUND", "reason": "Zone does not exist"}]}),
                );
            }
            let since = match q.get("syncToken").and_then(Value::as_str) {
                None => 0,
                Some("") => {
                    counters.empty_tokens.fetch_add(1, Ordering::Relaxed);
                    return ck_error(500, "INTERNAL_ERROR", None);
                }
                Some(tk) => match parse_token(tk, s.token_generation) {
                    Some(x) => x,
                    None => {
                        return json_response(
                            200,
                            json!({"zones": [{"zoneID": zone_id,
                            "serverErrorCode": "BAD_REQUEST", "reason": "Unknown sync continuation type"}]}),
                        );
                    }
                },
            };
            let limit = q["resultsLimit"]
                .as_u64()
                .unwrap_or(200)
                .min(s.page_limit as u64) as usize;
            // An empty page now and then, with more to come.
            if let Some(every) = s.empty_page_every {
                let n = counters.get(Endpoint::ZoneChanges);
                if n.is_multiple_of(every) && s.seq > since {
                    counters.empty_pages.fetch_add(1, Ordering::Relaxed);
                    return json_response(
                        200,
                        json!({"zones": [{"zoneID": zone_id,
                        "syncToken": token(s.token_generation, since), "moreComing": true, "records": []}]}),
                    );
                }
            }
            let mut changed: Vec<(&String, &Rec)> = s.zones["PrimarySync"]
                .records
                .iter()
                .filter(|(_, r)| r.seq > since)
                // Deletions of records the client never saw are not sent.
                .filter(|(_, r)| {
                    !(matches!(r.kind, RecKind::Gone) && since > 0 && r.created > since)
                })
                .collect();
            changed.sort_by_key(|(_, r)| r.seq);
            let page: Vec<(&String, &Rec)> = changed.iter().take(limit).copied().collect();
            let more = changed.len() > page.len();
            let next = if more {
                page.last().map_or(since, |(_, r)| r.seq)
            } else {
                s.seq
            };
            let records: Vec<Value> = page
                .iter()
                .map(|(n, r)| s.record_json(n, r, &base))
                .collect();
            json_response(
                200,
                json!({"zones": [{"zoneID": zone_id,
                "syncToken": token(s.token_generation, next), "moreComing": more, "records": records}]}),
            )
        }
        Endpoint::Lookup => {
            let names: Vec<String> = body["records"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|r| r["recordName"].as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let zone = &s.zones["PrimarySync"];
            let records: Vec<Value> = names
                .iter()
                .map(|n| match zone.records.get(n) {
                    Some(r) if !matches!(r.kind, RecKind::Gone) => {
                        let mut v = s.record_json(n, r, &base);
                        v["zoneID"] = json!({"zoneName": "PrimarySync"});
                        v
                    }
                    _ => json!({"recordName": n, "serverErrorCode": "NOT_FOUND", "reason": "Record not found"}),
                })
                .collect();
            json_response(200, json!({"records": records}))
        }
        Endpoint::Query => {
            let index = body["query"]["recordType"].as_str().unwrap_or_default();
            let wanted = |it: &Item| match index {
                "CPLAssetAndMasterByAssetDateWithoutHiddenOrDeleted" => {
                    it.state == ItemState::Live && !it.hidden
                }
                "CPLAssetAndMasterDeletedByExpungedDate" => it.state == ItemState::Trashed,
                _ => false,
            };
            if !matches!(
                index,
                "CPLAssetAndMasterByAssetDateWithoutHiddenOrDeleted"
                    | "CPLAssetAndMasterDeletedByExpungedDate"
            ) {
                return ck_error(404, "NOT_FOUND", None);
            }
            let mut records = Vec::new();
            for it in s.items.values().filter(|it| wanted(it)) {
                let mut a = s.asset_json(it, &base);
                a["zoneID"] = json!({"zoneName": "PrimarySync"});
                let mut m = s.master_json(it, &base);
                m["zoneID"] = json!({"zoneName": "PrimarySync"});
                records.push(a);
                records.push(m);
            }
            json_response(
                200,
                json!({"records": records, "syncToken": token(s.token_generation, s.seq)}),
            )
        }
        Endpoint::Modify => {
            s.modify_requests.push(body.clone());
            let answer = modify(&mut s, &counters, &body, fault.as_ref());
            if matches!(fault, Some(Fault::DropAfterWrite)) {
                return Response::builder()
                    .status(200)
                    .header("content-type", "application/json")
                    .header("content-length", "1000")
                    .body(Body::broken(b"{\"records\": [".to_vec()))
                    .unwrap();
            }
            answer
        }
        Endpoint::Download => {
            let rest = &path[4..];
            let key = rest.split('/').next().unwrap_or_default().to_owned();
            let bytes = s.files.get(&key).cloned();
            let file_fault = s.file_faults.get(&key).cloned();
            drop(s);
            serve_file(bytes, fault.or(file_fault), range.as_deref(), &counters)
        }
        Endpoint::DriveFolders
        | Endpoint::DriveDetails
        | Endpoint::DriveAppLibraries
        | Endpoint::DriveToken
        | Endpoint::DriveDownload
        | Endpoint::DriveZones
        | Endpoint::DriveDbChanges
        | Endpoint::DriveZoneChanges
        | Endpoint::DriveLookup => unreachable!("routed to the drive"),
        Endpoint::SharedAlbums
        | Endpoint::SharedAssetCount
        | Endpoint::SharedAssets
        | Endpoint::SharedAlbumView
        | Endpoint::SharedChanges
        | Endpoint::SharedDownload => unreachable!("routed to the shared albums"),
    }
}

/// Serves a stored file (or a part of it) as the download host does:
/// `bytes=0-` answers 200 with `Content-Range`, a later start 206.
pub(crate) fn serve_file(
    bytes: Option<Arc<Vec<u8>>>,
    fault: Option<Fault>,
    range: Option<&str>,
    counters: &Counters,
) -> Response<Body> {
    let Some(bytes) = bytes else {
        return Response::builder()
            .status(400)
            .body(Body::full(vec![]))
            .unwrap();
    };
    if matches!(fault, Some(Fault::Gone)) {
        return Response::builder()
            .status(410)
            .body(Body::full(vec![]))
            .unwrap();
    }
    let len = bytes.len();
    let spec = range.and_then(|r| r.strip_prefix("bytes="));
    let (start, end) = match spec.and_then(|r| r.split_once('-')) {
        Some((a, b)) => (
            a.parse::<usize>().ok(),
            (!b.is_empty()).then(|| b.parse::<usize>().ok()).flatten(),
        ),
        None => (None, None),
    };
    let (status, from, to) = match start {
        Some(0) if end.is_none() => (200, 0, len),
        Some(x) if x < len => {
            counters.ranges.fetch_add(1, Ordering::Relaxed);
            (206, x, end.map_or(len, |e| (e + 1).min(len)))
        }
        Some(_) => {
            return Response::builder()
                .status(416)
                .body(Body::full(vec![]))
                .unwrap();
        }
        None => (200, 0, len),
    };
    let mut data = bytes[from..to].to_vec();
    if matches!(fault, Some(Fault::Corrupt)) && !data.is_empty() {
        let last = data.len() - 1;
        data[last] ^= 0xFF;
    }
    let mut b = Response::builder()
        .status(StatusCode::from_u16(status).unwrap())
        .header("content-type", "application/octet-stream")
        .header("accept-ranges", "bytes")
        .header("content-length", data.len().to_string());
    if start.is_some() && len > 0 {
        b = b.header("content-range", format!("bytes {from}-{}/{len}", to - 1));
    }
    let body = match fault {
        Some(Fault::Truncate(n)) => {
            let n = n.min(data.len());
            counters.bytes.fetch_add(n as u64, Ordering::Relaxed);
            Body::broken(data[..n].to_vec())
        }
        _ => {
            counters
                .bytes
                .fetch_add(data.len() as u64, Ordering::Relaxed);
            Body::full(data)
        }
    };
    b.body(body).unwrap()
}

/// `records/modify`: moves assets to Recently Deleted, and nothing else.
fn modify(
    s: &mut State,
    counters: &Counters,
    body: &Value,
    fault: Option<&Fault>,
) -> Response<Body> {
    let refuse = || {
        counters.forbidden_writes.fetch_add(1, Ordering::Relaxed);
        ck_error(400, "BAD_REQUEST", None)
    };
    let ops = match body.get("operations").and_then(Value::as_array) {
        Some(ops) if !ops.is_empty() && ops.len() <= 200 => ops,
        _ => return refuse(),
    };
    if body["zoneID"]["zoneName"] != "PrimarySync" {
        return refuse();
    }
    let atomic = body["atomic"].as_bool().unwrap_or(false);
    let mut wanted: Vec<(String, String)> = Vec::new();
    for op in ops {
        let rec = &op["record"];
        let fields_ok = rec["fields"] == json!({"isDeleted": {"value": 1}})
            || rec["fields"] == json!({"isDeleted": {"value": 1, "type": "INT64"}});
        if op["operationType"] != "update" || rec["recordType"] != "CPLAsset" || !fields_ok {
            return refuse();
        }
        let (Some(name), Some(tag)) = (rec["recordName"].as_str(), rec["recordChangeTag"].as_str())
        else {
            return refuse();
        };
        if wanted.iter().any(|(n, _)| n == name) {
            return refuse();
        }
        wanted.push((name.to_owned(), tag.to_owned()));
    }
    // Per record: refused with a code, or taken.
    let mut verdicts: Vec<(String, Option<&'static str>)> = Vec::new();
    for (name, tag) in &wanted {
        let code = if let Some(Fault::RefuseRecords(code)) = fault {
            Some(*code)
        } else if let Some(code) = s.refuse_records.get(name) {
            Some(*code)
        } else {
            match s.items.get(name) {
                Some(it) if matches!(it.state, ItemState::Live | ItemState::Trashed) => {
                    (format!("a{}", it.asset_tag) != *tag).then_some("CONFLICT")
                }
                _ => Some("NOT_FOUND"),
            }
        };
        verdicts.push((name.clone(), code));
    }
    let failed = verdicts.iter().any(|(_, c)| c.is_some());
    let mut records = Vec::new();
    for (name, code) in &verdicts {
        match code {
            Some(code) => records.push(json!({"recordName": name, "serverErrorCode": code,
                "reason": format!("{code} (fake)")})),
            None if atomic && failed => records.push(json!({"recordName": name,
                "serverErrorCode": "ATOMIC_ERROR", "reason": "Atomic failure (fake)"})),
            None => {
                let master = {
                    let it = s.items.get_mut(name).unwrap();
                    it.state = ItemState::Trashed;
                    it.asset_tag += 1;
                    it.master_tag += 1;
                    it.master.clone()
                };
                s.touch(&master, RecKind::Master(name.clone()));
                s.touch(name, RecKind::Asset(name.clone()));
                counters.moved.fetch_add(1, Ordering::Relaxed);
                let tag = s.items[name].asset_tag;
                records.push(json!({"recordName": name, "recordType": "CPLAsset",
                    "recordChangeTag": format!("a{tag}"), "deleted": false,
                    "fields": {"isDeleted": {"value": 1, "type": "INT64"}},
                    "zoneID": {"zoneName": "PrimarySync", "ownerRecordName": OWNER,
                               "zoneType": "REGULAR_CUSTOM_ZONE"}}));
            }
        }
    }
    json_response(200, json!({"records": records}))
}

/// A response body that is either whole or breaks off after some bytes
/// (after a moment, so that the bytes before reach the client).
pub struct Body {
    data: Option<Bytes>,
    broken: bool,
    delay: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl Body {
    pub(crate) fn full(v: Vec<u8>) -> Self {
        Self {
            data: Some(Bytes::from(v)),
            broken: false,
            delay: None,
        }
    }

    pub(crate) fn broken(v: Vec<u8>) -> Self {
        Self {
            data: Some(Bytes::from(v)),
            broken: true,
            delay: Some(Box::pin(tokio::time::sleep(Duration::from_millis(100)))),
        }
    }
}

impl hyper::body::Body for Body {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        if let Some(d) = self.data.take()
            && !d.is_empty()
        {
            return Poll::Ready(Some(Ok(Frame::data(d))));
        }
        if self.broken {
            if let Some(d) = self.delay.as_mut()
                && d.as_mut().poll(_cx).is_pending()
            {
                return Poll::Pending;
            }
            self.broken = false;
            return Poll::Ready(Some(Err(std::io::Error::other("connection broken"))));
        }
        Poll::Ready(None)
    }
}

/// Waits a little (for tests that poll).
pub fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
