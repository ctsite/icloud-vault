//! iCloud Drive in the fake: the folder service (`drivews`), the document
//! service's download tokens (`docws`), the download host and the drive's
//! CloudKit container (`com.apple.clouddocs`), all backed by one tree so
//! that the two views agree.
//!
//! Seen on a real account (2026-11) and copied here:
//! * ids are `<TYPE>::<zone>::<docwsid>`; the user's drive is the zone
//!   `com.apple.CloudDocs` with the folder `root`; an app library is a zone
//!   of its own whose visible folder is `documents` (listed in the root as
//!   `APP_LIBRARY`), and whose own root is not shown;
//! * `retrieveItemDetailsInFolders` answers in the order asked; a folder
//!   that is not there comes back as `{items: [], numberOfItems: 0, status:
//!   "ID_INVALID"}` without its id, Recently Deleted as `{drivewsid:
//!   "TRASH_ROOT", ...}`, an id that is not `A::B::C` as HTTP 400;
//!   `retrieveItemDetails` answers in its own order and leaves out ids it
//!   does not know;
//! * names come without their extension; a file's etag is
//!   `<structure tag>::<content tag>` and a folder's its directory record's
//!   tag (tags are base 36);
//! * `download/by_id` hands out a URL valid for an hour whose `signature`
//!   is the file's `fileChecksum`, and a `thumbnail_token`; an unknown
//!   document is HTTP 404 `WSObjectNotFound`;
//! * the CloudKit records are `directory/<id>`, `documentStructure/<id>`
//!   (type `structure`) and `documentContent/<id>` (type `content`), with
//!   the name in `encryptedBasename` (base64 UTF-8), the parent as a
//!   reference, times in seconds, `countMetrics` starting with the bytes and
//!   files below; deletions are `{recordName, recordType, deleted: true}`;
//!   CloudKit download URLs are valid for 900 seconds;
//! * an empty file has a token and a URL like any other, but the download
//!   host answers its URL with HTTP 400 (its `fileChecksum` is that of no
//!   bytes, so a client makes the empty file itself).
//!
//! Recently Deleted (seen on a real account in a second look): moving an
//! item there changes its structure record: `parent` becomes the zone's
//! hidden `.Trash` folder (in an app's zone, inside `documents`), with
//! `restoreParent` and `restorePath` added; the content record stays.
//! `TRASH_ROOT` lists it under its own id with `parentId: "TRASH_ROOT"`,
//! `restorePath` and `dateExpiration` (30 days on), without `item_id`.
//!
//! Guessed (not seen): a folder's tag changing with everything below it
//! (seen one level deep); the keys of a listed `FOLDER`; `fileCount` and
//! `assetQuota` of a folder counting what is below it; rename, move and
//! delete as record changes; putting back from Recently Deleted as the
//! structure pointing to the old folder again; a folder moved there taking
//! what is in it along unchanged; a move to another app's folder as a new
//! id in the other zone with the same content; shared folders and packages
//! (not modelled); throttling answers.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use hyper::Response;
use serde_json::{Value, json};

use crate::icloud::{
    Body, Counters, Endpoint, Fake, Fault, OWNER, State, ck_error, file_checksum, json_response,
    now_s, serve_file, take_fault, uuid,
};

/// The zone of the user's own drive.
pub const CLOUD_DOCS: &str = "com.apple.CloudDocs";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Folder,
    File,
}

/// A folder or a file of the fake drive.
#[derive(Debug, Clone)]
pub struct DriveNode {
    pub zone: String,
    pub doc: String,
    pub kind: NodeKind,
    /// The parent folder's document id; `None` for a zone's own root.
    pub parent: Option<String>,
    /// Without the extension.
    pub name: String,
    pub ext: Option<String>,
    /// Key of the content in the fake's file store.
    pub file: Option<String>,
    pub thumb: Option<String>,
    pub birth: i64,
    pub mtime: i64,
    pub changed: i64,
    pub opened: Option<i64>,
    pub structure_tag: u64,
    pub content_tag: u64,
    /// In Recently Deleted: the folder it came from.
    pub restore_parent: Option<String>,
    /// The zone's hidden `.Trash` folder.
    pub trash_dir: bool,
    structure_seq: u64,
    content_seq: u64,
}

/// A CloudKit zone: the drive or an app library.
#[derive(Debug, Default)]
pub struct DriveZone {
    /// The app's name, for an app library.
    pub app: Option<String>,
    pub nodes: BTreeMap<String, DriveNode>,
    /// Deleted records: name -> (record type, sequence).
    gone: BTreeMap<String, (&'static str, u64)>,
    tag: u64,
    seq: u64,
    db_seq: u64,
}

/// iCloud Drive of the fake account.
#[derive(Debug)]
pub struct DriveState {
    pub zones: BTreeMap<String, DriveZone>,
    next_doc: u64,
    db_seq: u64,
    generation: u64,
    /// Answer an empty page with more to come every N `changes/zone`
    /// requests (a real zone does this a lot).
    pub empty_page_every: Option<u64>,
    /// The most records a `changes/zone` page holds.
    pub page_limit: usize,
}

static NONCE: AtomicU64 = AtomicU64::new(1);

fn b36(mut n: u64) -> String {
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if n == 0 {
        return "0".into();
    }
    let mut out = Vec::new();
    while n > 0 {
        out.push(DIGITS[(n % 36) as usize]);
        n /= 36;
    }
    out.reverse();
    String::from_utf8(out).unwrap()
}

/// `YYYY-MM-DDTHH:MM:SSZ` of a Unix time.
pub fn iso(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

impl DriveState {
    pub fn new() -> Self {
        let mut s = Self {
            zones: BTreeMap::new(),
            next_doc: 0,
            db_seq: 0,
            generation: 1,
            empty_page_every: None,
            page_limit: 200,
        };
        s.add_zone(CLOUD_DOCS, None);
        s
    }

    fn add_zone(&mut self, zone: &str, app: Option<&str>) {
        let mut z = DriveZone {
            app: app.map(str::to_owned),
            ..DriveZone::default()
        };
        let now = now_s();
        let root = DriveNode {
            zone: zone.to_owned(),
            doc: "root".into(),
            kind: NodeKind::Folder,
            parent: None,
            name: String::new(),
            ext: None,
            file: None,
            thumb: None,
            birth: now,
            mtime: now,
            changed: now,
            opened: None,
            structure_tag: 0,
            content_tag: 0,
            structure_seq: 0,
            content_seq: 0,
            restore_parent: None,
            trash_dir: false,
        };
        z.nodes.insert("root".into(), root);
        self.zones.insert(zone.to_owned(), z);
        self.touch(zone, "root", true);
        if let Some(app) = app {
            let docs = DriveNode {
                doc: "documents".into(),
                parent: Some("root".into()),
                name: app.to_owned(),
                ..self.zones[zone].nodes["root"].clone()
            };
            self.zones
                .get_mut(zone)
                .unwrap()
                .nodes
                .insert("documents".into(), docs);
            self.touch(zone, "documents", true);
        }
    }

    fn new_doc(&mut self) -> String {
        self.next_doc += 1;
        uuid(1_000_000 + self.next_doc)
    }

    /// Gives a node a new tag (its structure's, or its content's) and the
    /// folders above it new tags too (their counts changed).
    fn touch(&mut self, zone: &str, doc: &str, structure: bool) {
        self.db_seq += 1;
        let db_seq = self.db_seq;
        let z = self.zones.get_mut(zone).unwrap();
        z.db_seq = db_seq;
        let mut at = Some(doc.to_owned());
        let mut first = true;
        while let Some(d) = at {
            z.tag += 1;
            z.seq += 1;
            let (tag, seq) = (z.tag, z.seq);
            let Some(n) = z.nodes.get_mut(&d) else { break };
            if first && !structure {
                n.content_tag = tag;
                n.content_seq = seq;
            } else {
                n.structure_tag = tag;
                n.structure_seq = seq;
            }
            first = false;
            at = n.parent.clone();
        }
    }

    fn bump_time(n: &mut DriveNode) -> i64 {
        let now = now_s().max(n.changed + 1);
        n.changed = now;
        now
    }

    /// Recursive bytes (content and previews) and files below a node.
    fn metrics(
        &self,
        zone: &str,
        doc: &str,
        files: &std::collections::HashMap<String, Arc<Vec<u8>>>,
    ) -> (u64, u64) {
        let z = &self.zones[zone];
        let n = &z.nodes[doc];
        let size = |k: &Option<String>| k.as_ref().map_or(0, |k| files[k].len() as u64);
        match n.kind {
            NodeKind::File => (size(&n.file) + size(&n.thumb), 1),
            NodeKind::Folder => z
                .nodes
                .values()
                .filter(|c| c.parent.as_deref() == Some(doc))
                .map(|c| self.metrics(zone, &c.doc, files))
                .fold((0, 0), |(a, b), (c, d)| (a + c, b + d)),
        }
    }

    /// Finds a node by its `drivewsid`.
    fn find(&self, id: &str) -> Option<&DriveNode> {
        let mut p = id.splitn(3, "::");
        let (kind, zone, doc) = (p.next()?, p.next()?, p.next()?);
        let n = self.zones.get(zone)?.nodes.get(doc)?;
        let ok = match n.kind {
            NodeKind::Folder => kind == "FOLDER",
            NodeKind::File => kind == "FILE",
        };
        // An app library's own root is not shown.
        let hidden = zone != CLOUD_DOCS && doc == "root";
        (ok && !hidden).then_some(n)
    }

    fn drivewsid(n: &DriveNode) -> String {
        match n.kind {
            NodeKind::Folder => format!("FOLDER::{}::{}", n.zone, n.doc),
            NodeKind::File => format!("FILE::{}::{}", n.zone, n.doc),
        }
    }

    fn etag(n: &DriveNode) -> String {
        match n.kind {
            NodeKind::Folder => b36(n.structure_tag),
            NodeKind::File => format!("{}::{}", b36(n.structure_tag), b36(n.content_tag)),
        }
    }

    fn parent_id(&self, n: &DriveNode) -> Option<String> {
        let p = n.parent.as_ref()?;
        if n.zone != CLOUD_DOCS && p == "documents" {
            return Some(format!("FOLDER::{}::documents", n.zone));
        }
        if n.zone != CLOUD_DOCS && p == "root" {
            // The app library's folder sits in the drive's root.
            return Some(format!("FOLDER::{CLOUD_DOCS}::root"));
        }
        Some(format!("FOLDER::{}::{p}", n.zone))
    }

    /// An item as a listing shows it.
    fn item_json(
        &self,
        n: &DriveNode,
        files: &std::collections::HashMap<String, Arc<Vec<u8>>>,
    ) -> Value {
        let mut v = json!({
            "drivewsid": Self::drivewsid(n),
            "docwsid": n.doc,
            "zone": n.zone,
            "name": n.name,
            "etag": Self::etag(n),
            "dateCreated": iso(n.birth),
        });
        if let Some(p) = self.parent_id(n) {
            v["parentId"] = json!(p);
        }
        match n.kind {
            NodeKind::File => {
                v["type"] = json!("FILE");
                v["size"] = json!(n.file.as_ref().map_or(0, |k| files[k].len()));
                v["dateModified"] = json!(iso(n.mtime));
                v["dateChanged"] = json!(iso(n.changed));
                v["item_id"] = json!(format!("CKfake{}", n.doc.replace('-', "")));
                if let Some(e) = &n.ext {
                    v["extension"] = json!(e);
                }
                if let Some(o) = n.opened {
                    v["lastOpenTime"] = json!(iso(o));
                }
            }
            NodeKind::Folder if n.zone != CLOUD_DOCS && n.doc == "documents" => {
                v["type"] = json!("APP_LIBRARY");
                v["maxDepth"] = json!("ANY");
                v["icons"] = json!([]);
                v["supportedExtensions"] = json!([]);
                v["supportedTypes"] = json!([]);
            }
            NodeKind::Folder => {
                let (bytes, count) = self.metrics(&n.zone, &n.doc, files);
                v["type"] = json!("FOLDER");
                v["assetQuota"] = json!(bytes);
                v["fileCount"] = json!(count);
                v["directChildrenCount"] = json!(self.children(&n.zone, &n.doc).len());
                v["shareCount"] = json!(0);
                v["shareAliasCount"] = json!(0);
            }
        }
        v
    }

    fn children(&self, zone: &str, doc: &str) -> Vec<&DriveNode> {
        let mut out: Vec<&DriveNode> = self.zones[zone]
            .nodes
            .values()
            .filter(|c| c.parent.as_deref() == Some(doc) && !c.trash_dir)
            .collect();
        if zone == CLOUD_DOCS && doc == "root" {
            for z in self.zones.values().filter(|z| z.app.is_some()) {
                if let Some(d) = z.nodes.get("documents") {
                    out.push(d);
                }
            }
        }
        out
    }

    fn listing(&self, id: &str, files: &std::collections::HashMap<String, Arc<Vec<u8>>>) -> Value {
        if id.ends_with("::TRASH_ROOT") {
            let mut items = Vec::new();
            for z in self.zones.values() {
                for n in z.nodes.values() {
                    let in_trash = n
                        .parent
                        .as_ref()
                        .and_then(|p| z.nodes.get(p))
                        .is_some_and(|p| p.trash_dir);
                    if !in_trash {
                        continue;
                    }
                    let mut v = self.item_json(n, files);
                    if let Some(o) = v.as_object_mut() {
                        o.remove("item_id");
                    }
                    v["parentId"] = json!("TRASH_ROOT");
                    v["restorePath"] = json!(self.restore_path(n));
                    v["dateExpiration"] = json!(iso(n.changed + 30 * 86_400));
                    items.push(v);
                }
            }
            return json!({"drivewsid": "TRASH_ROOT", "numberOfItems": items.len(), "items": items});
        }
        let Some(n) = self.find(id).filter(|n| n.kind == NodeKind::Folder) else {
            return json!({"items": [], "numberOfItems": 0, "status": "ID_INVALID"});
        };
        let items: Vec<Value> = self
            .children(&n.zone, &n.doc)
            .into_iter()
            .map(|c| self.item_json(c, files))
            .collect();
        let mut v = self.item_json(n, files);
        v["status"] = json!("OK");
        v["numberOfItems"] = json!(items.len());
        v["items"] = Value::Array(items);
        v
    }

    /// An item's path below its zone's visible folder, from where it was
    /// (the folder it came from, for an item in Recently Deleted).
    fn restore_path(&self, n: &DriveNode) -> String {
        let z = &self.zones[&n.zone];
        let top = if n.zone == CLOUD_DOCS {
            "root"
        } else {
            "documents"
        };
        let name = |x: &DriveNode| match &x.ext {
            Some(e) => format!("{}.{e}", x.name),
            None => x.name.clone(),
        };
        let mut parts = vec![name(n)];
        let mut at = n.restore_parent.clone().or_else(|| n.parent.clone());
        while let Some(p) = at {
            if p == top {
                break;
            }
            let Some(pn) = z.nodes.get(&p) else { break };
            parts.push(name(pn));
            at = pn.parent.clone();
        }
        parts.reverse();
        parts.join("/")
    }

    fn record_json(
        &self,
        zone: &str,
        name: &str,
        base: &str,
        files: &std::collections::HashMap<String, Arc<Vec<u8>>>,
    ) -> Option<Value> {
        let z = &self.zones[zone];
        if let Some((rtype, _)) = z.gone.get(name) {
            return Some(json!({"recordName": name, "recordType": rtype, "deleted": true}));
        }
        let (prefix, doc) = name.split_once('/')?;
        let n = z.nodes.get(doc)?;
        let t = |kind: &str, v: Value| json!({"type": kind, "value": v});
        let basename = t("ENCRYPTED_BYTES", json!(B64.encode(n.name.as_bytes())));
        let stamp =
            json!({"timestamp": n.changed * 1000, "userRecordName": OWNER, "deviceID": "1"});
        let parent = n.parent.as_ref().map(|p| {
            t(
                "REFERENCE",
                json!({"recordName": format!("directory/{p}"), "action": "VALIDATE",
                       "zoneID": {"zoneName": zone, "ownerRecordName": OWNER, "zoneType": "REGULAR_CUSTOM_ZONE"}}),
            )
        });
        let asset = |key: &str, ttl: i64| {
            let bytes = &files[key];
            json!({
                "size": bytes.len(),
                "downloadURL": format!("{base}/ddl/{key}/${{f}}?o=AbC&v=1&e={}", now_s() + ttl),
                "fileChecksum": file_checksum(bytes),
                "referenceChecksum": "AWZha2VyZWZlcmVuY2VjaGVja3N1bQ==",
                "wrappingKey": "AAAAAAAAAAAAAAAAAAAAAA==",
            })
        };
        let (bytes, count) = self.metrics(zone, doc, files);
        let mut fields = json!({"encryptedBasename": basename});
        let (rtype, tag) = match (prefix, n.kind) {
            ("directory", NodeKind::Folder) => {
                fields["birthtime"] = t("INT64", json!(n.birth));
                fields["countMetrics"] = t("INT64_LIST", json!([bytes, count, 0, 0, 0]));
                fields["lastUserUpdateEtag"] = t("STRING", json!(b36(n.structure_tag)));
                ("structure", n.structure_tag)
            }
            ("documentStructure", NodeKind::File) => {
                fields["birthtime"] = t("INT64", json!(n.birth));
                fields["countMetrics"] = t("INT64_LIST", json!([bytes, 1, 0, 0, 0]));
                fields["hiddenExt"] = t("INT64", json!(0));
                fields["executable"] = t("INT64", json!(0));
                fields["writable"] = t("INT64", json!(1));
                if let Some(o) = n.opened {
                    fields["lastOpenTime"] = t("INT64", json!(o));
                }
                if let Some(e) = &n.ext {
                    fields["extension"] = t("STRING", json!(e));
                }
                ("structure", n.structure_tag)
            }
            ("documentContent", NodeKind::File) => {
                let key = n.file.as_ref()?;
                fields["size"] = t("INT64", json!(files[key].len()));
                fields["mtime"] = t("INT64", json!(n.mtime));
                fields["fileContent"] = t("ASSETID", asset(key, 900));
                if let Some(th) = &n.thumb {
                    fields["thumb1024"] = t("ASSETID", asset(th, 900));
                }
                if let Some(e) = &n.ext {
                    fields["extension"] = t("STRING", json!(e));
                }
                ("content", n.content_tag)
            }
            _ => return None,
        };
        if let Some(p) = parent {
            fields["parent"] = p;
        }
        if prefix != "documentContent"
            && let Some(rp) = &n.restore_parent
        {
            fields["restoreParent"] = t(
                "REFERENCE",
                json!({"recordName": format!("directory/{rp}"), "action": "NONE",
                       "zoneID": {"zoneName": zone, "ownerRecordName": OWNER, "zoneType": "REGULAR_CUSTOM_ZONE"}}),
            );
            fields["restorePath"] = t(
                "ENCRYPTED_BYTES",
                json!(B64.encode(self.restore_path(n).as_bytes())),
            );
        }
        Some(json!({
            "recordName": name,
            "recordType": rtype,
            "recordChangeTag": b36(tag),
            "deleted": false,
            "fields": fields,
            "created": {"timestamp": n.birth * 1000, "userRecordName": OWNER, "deviceID": "1"},
            "modified": stamp,
            "pluginFields": {},
        }))
    }

    /// Record names that changed after `since`, oldest first.
    fn changed_since(&self, zone: &str, since: u64) -> Vec<(u64, String)> {
        let z = &self.zones[zone];
        let mut out: Vec<(u64, String)> = Vec::new();
        for n in z.nodes.values() {
            match n.kind {
                NodeKind::Folder => {
                    if n.structure_seq > since {
                        out.push((n.structure_seq, format!("directory/{}", n.doc)));
                    }
                }
                NodeKind::File => {
                    if n.structure_seq > since {
                        out.push((n.structure_seq, format!("documentStructure/{}", n.doc)));
                    }
                    if n.content_seq > since {
                        out.push((n.content_seq, format!("documentContent/{}", n.doc)));
                    }
                }
            }
        }
        for (name, (_, seq)) in &z.gone {
            if *seq > since {
                out.push((*seq, name.clone()));
            }
        }
        out.sort();
        out
    }
}

impl Default for DriveState {
    fn default() -> Self {
        Self::new()
    }
}

fn parse_token(t: &str, prefix: &str, generation: u64) -> Option<u64> {
    let mut p = t.split(':');
    if p.next()? != prefix {
        return None;
    }
    let g: u64 = p.next()?.parse().ok()?;
    let seq: u64 = p.next()?.parse().ok()?;
    (g == generation).then_some(seq)
}

fn token(prefix: &str, generation: u64, seq: u64) -> String {
    format!(
        "{prefix}:{generation}:{seq}:{}",
        NONCE.fetch_add(1, Ordering::Relaxed)
    )
}

/// Answers a request for iCloud Drive.
pub(crate) async fn handle(
    state: Arc<Mutex<State>>,
    counters: Arc<Counters>,
    path: &str,
    query: &str,
    base: &str,
    range: Option<String>,
    body: Value,
) -> Response<Body> {
    let ck = path.contains("/com.apple.clouddocs/");
    let endpoint = if path.starts_with("/ddl/") {
        Endpoint::DriveDownload
    } else if path.ends_with("/retrieveItemDetailsInFolders") {
        Endpoint::DriveFolders
    } else if path.ends_with("/retrieveItemDetails") {
        Endpoint::DriveDetails
    } else if path.ends_with("/retrieveAppLibraries") {
        Endpoint::DriveAppLibraries
    } else if path.starts_with("/docws/ws/") && path.contains("/download/by_id") {
        Endpoint::DriveToken
    } else if ck && path.ends_with("/zones/list") {
        Endpoint::DriveZones
    } else if ck && path.ends_with("/changes/database") {
        Endpoint::DriveDbChanges
    } else if ck && path.ends_with("/changes/zone") {
        Endpoint::DriveZoneChanges
    } else if ck && path.ends_with("/records/lookup") {
        Endpoint::DriveLookup
    } else {
        // Anything else (writes included) does not exist here.
        return json_response(404, json!({"errorCode": 404, "errorReason": "Not Found"}));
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
        Some(Fault::Status(code, err, ra)) => return ck_error(code, err, ra),
        Some(Fault::Misdirected) => return ck_error(421, "MISDIRECTED", None),
        Some(Fault::ThrottledInBody(ra)) => return ck_error(200, "THROTTLED", Some(ra)),
        _ => {}
    }
    let shared = path.contains("/shared/");
    match endpoint {
        Endpoint::DriveDownload => {
            let key = path[5..].split('/').next().unwrap_or_default().to_owned();
            // An empty file cannot be downloaded.
            let bytes = s.files.get(&key).cloned().filter(|b| !b.is_empty());
            let file_fault = s.file_faults.get(&key).cloned();
            drop(s);
            serve_file(bytes, fault.or(file_fault), range.as_deref(), &counters)
        }
        Endpoint::DriveFolders => {
            let Some(asked) = body.as_array() else {
                return bad_request();
            };
            let mut out = Vec::new();
            for a in asked {
                let id = a["drivewsid"].as_str().unwrap_or_default();
                if id.split("::").count() != 3 {
                    return bad_request();
                }
                out.push(s.drive.listing(id, &s.files));
            }
            json_response(200, Value::Array(out))
        }
        Endpoint::DriveDetails => {
            let ids: Vec<&str> = body["items"]
                .as_array()
                .map(|a| a.iter().filter_map(|i| i["drivewsid"].as_str()).collect())
                .unwrap_or_default();
            if ids.iter().any(|id| id.split("::").count() != 3) {
                return bad_request();
            }
            let mut items: Vec<Value> = ids
                .iter()
                .filter_map(|id| s.drive.find(id))
                .map(|n| s.drive.item_json(n, &s.files))
                .collect();
            items.sort_by(|a, b| a["drivewsid"].as_str().cmp(&b["drivewsid"].as_str()));
            json_response(200, json!({ "items": items }))
        }
        Endpoint::DriveAppLibraries => {
            let items: Vec<Value> = s
                .drive
                .zones
                .values()
                .filter(|z| z.app.is_some())
                .filter_map(|z| z.nodes.get("documents"))
                .map(|n| {
                    let mut v = s.drive.item_json(n, &s.files);
                    if let Some(o) = v.as_object_mut() {
                        o.remove("etag");
                        o.remove("parentId");
                    }
                    v
                })
                .collect();
            json_response(200, json!({ "items": items }))
        }
        Endpoint::DriveToken => {
            let zone = path
                .strip_prefix("/docws/ws/")
                .and_then(|r| r.split('/').next())
                .unwrap_or_default();
            let doc = query
                .split('&')
                .find_map(|p| p.strip_prefix("document_id="))
                .unwrap_or_default();
            let node = s
                .drive
                .zones
                .get(zone)
                .and_then(|z| z.nodes.get(doc))
                .filter(|n| n.kind == NodeKind::File);
            let Some(n) = node else {
                return json_response(
                    404,
                    json!({"error_code": "WSObjectNotFound", "reason": "ObjectNotFoundException: Could not find document",
                           "serverErrorCode": "NOT_FOUND", "uuid": "x"}),
                );
            };
            let tok = |key: &str| {
                let sum = file_checksum(&s.files[key]);
                json!({
                    "url": format!("{base}/ddl/{key}/f?o=AbC&v=1&e={}", now_s() + 3600),
                    "token": "fake-token",
                    "signature": sum,
                    "reference_signature": "AWZha2VyZWZlcmVuY2VjaGVja3N1bQ==",
                    "wrapping_key": "AAAAAAAAAAAAAAAAAAAAAA==",
                })
            };
            let mut v = json!({
                "document_id": n.doc,
                "item_id": format!("CKfake{}", n.doc.replace('-', "")),
                "owner_dsid": 1_234_567,
                "double_etag": DriveState::etag(n),
            });
            if let Some(k) = &n.file {
                v["data_token"] = tok(k);
            }
            if let Some(k) = &n.thumb {
                v["thumbnail_token"] = tok(k);
            }
            json_response(200, v)
        }
        Endpoint::DriveZones => {
            let zones: Vec<Value> = if shared {
                vec![]
            } else {
                s.drive
                    .zones
                    .iter()
                    .map(|(name, z)| {
                        json!({"zoneID": {"zoneName": name, "ownerRecordName": OWNER, "zoneType": "REGULAR_CUSTOM_ZONE"},
                               "syncToken": token("dz", s.drive.generation, z.seq), "atomic": true})
                    })
                    .collect()
            };
            json_response(200, json!({ "zones": zones }))
        }
        Endpoint::DriveDbChanges => {
            let g = s.drive.generation;
            let since = match body.get("syncToken").and_then(Value::as_str) {
                None => 0,
                Some("") => return ck_error(500, "INTERNAL_ERROR", None),
                Some(t) => match parse_token(t, "ddb", g) {
                    Some(n) => n,
                    None => return ck_error(400, "BAD_REQUEST", None),
                },
            };
            let zones: Vec<Value> = if shared {
                vec![]
            } else {
                s.drive
                    .zones
                    .iter()
                    .filter(|(_, z)| z.db_seq > since)
                    .map(|(name, _)| json!({"zoneID": {"zoneName": name, "ownerRecordName": OWNER, "zoneType": "REGULAR_CUSTOM_ZONE"}}))
                    .collect()
            };
            json_response(
                200,
                json!({"syncToken": token("ddb", g, s.drive.db_seq), "moreComing": false, "zones": zones}),
            )
        }
        Endpoint::DriveZoneChanges => {
            let q = &body["zones"][0];
            let zone = q["zoneID"]["zoneName"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let zone_id = json!({"zoneName": zone, "ownerRecordName": OWNER, "zoneType": "REGULAR_CUSTOM_ZONE"});
            if shared || !s.drive.zones.contains_key(&zone) {
                return json_response(
                    200,
                    json!({"zones": [{"zoneID": zone_id, "serverErrorCode": "ZONE_NOT_FOUND", "reason": "Zone does not exist"}]}),
                );
            }
            let g = s.drive.generation;
            let since = match q.get("syncToken").and_then(Value::as_str) {
                None => 0,
                Some("") => return ck_error(500, "INTERNAL_ERROR", None),
                Some(t) => match parse_token(t, "dz", g) {
                    Some(n) => n,
                    None => {
                        return json_response(
                            200,
                            json!({"zones": [{"zoneID": zone_id, "serverErrorCode": "BAD_REQUEST",
                                              "reason": "Unknown sync continuation type"}]}),
                        );
                    }
                },
            };
            let changed = s.drive.changed_since(&zone, since);
            if let Some(every) = s.drive.empty_page_every {
                let n = counters.get(Endpoint::DriveZoneChanges);
                if n.is_multiple_of(every) && !changed.is_empty() {
                    counters.empty_pages.fetch_add(1, Ordering::Relaxed);
                    return json_response(
                        200,
                        json!({"zones": [{"zoneID": zone_id, "syncToken": token("dz", g, since),
                                          "moreComing": true, "records": []}]}),
                    );
                }
            }
            let limit = q["resultsLimit"]
                .as_u64()
                .unwrap_or(200)
                .min(s.drive.page_limit as u64) as usize;
            let page: Vec<&(u64, String)> = changed.iter().take(limit).collect();
            let more = changed.len() > page.len();
            let next = if more {
                page.last().map_or(since, |(seq, _)| *seq)
            } else {
                s.drive.zones[&zone].seq
            };
            let records: Vec<Value> = page
                .iter()
                .filter_map(|(_, name)| s.drive.record_json(&zone, name, base, &s.files))
                .collect();
            json_response(
                200,
                json!({"zones": [{"zoneID": zone_id, "syncToken": token("dz", g, next),
                                  "moreComing": more, "records": records}]}),
            )
        }
        Endpoint::DriveLookup => {
            let zone = body["zoneID"]["zoneName"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            if !s.drive.zones.contains_key(&zone) {
                return ck_error(200, "ZONE_NOT_FOUND", None);
            }
            let records: Vec<Value> = body["records"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| r["recordName"].as_str())
                .map(|name| match s.drive.record_json(&zone, name, base, &s.files) {
                    Some(mut v) if !v["deleted"].as_bool().unwrap_or(false) => {
                        v["zoneID"] = json!({"zoneName": zone});
                        v
                    }
                    _ => json!({"recordName": name, "serverErrorCode": "NOT_FOUND", "reason": "Record not found"}),
                })
                .collect();
            json_response(200, json!({ "records": records }))
        }
        _ => unreachable!("not a drive endpoint"),
    }
}

fn bad_request() -> Response<Body> {
    json_response(
        400,
        json!({"errorCode": 400, "errorReason": "Bad Request", "requestUUID": "x"}),
    )
}

/// What a test puts into the fake drive.
impl Fake {
    /// Adds an app library (a zone of its own) and returns the `drivewsid`
    /// of its visible folder.
    pub fn drive_app(&self, zone: &str, name: &str) -> String {
        let mut s = self.state.lock().unwrap();
        assert!(zone != CLOUD_DOCS && !s.drive.zones.contains_key(zone));
        s.drive.add_zone(zone, Some(name));
        format!("FOLDER::{zone}::documents")
    }

    fn parent_of(s: &State, parent: &str) -> (String, String) {
        let n = s
            .drive
            .find(parent)
            .unwrap_or_else(|| panic!("no folder {parent}"));
        assert_eq!(n.kind, NodeKind::Folder, "{parent} is not a folder");
        (n.zone.clone(), n.doc.clone())
    }

    /// Adds a folder; returns its `drivewsid`.
    pub fn drive_folder(&self, parent: &str, name: &str) -> String {
        let mut s = self.state.lock().unwrap();
        let (zone, pdoc) = Self::parent_of(&s, parent);
        let doc = s.drive.new_doc();
        let now = now_s();
        let node = DriveNode {
            zone: zone.clone(),
            doc: doc.clone(),
            kind: NodeKind::Folder,
            parent: Some(pdoc),
            name: name.to_owned(),
            ext: None,
            file: None,
            thumb: None,
            birth: now,
            mtime: now,
            changed: now,
            opened: None,
            structure_tag: 0,
            content_tag: 0,
            structure_seq: 0,
            content_seq: 0,
            restore_parent: None,
            trash_dir: false,
        };
        s.drive
            .zones
            .get_mut(&zone)
            .unwrap()
            .nodes
            .insert(doc.clone(), node);
        s.drive.touch(&zone, &doc, true);
        format!("FOLDER::{zone}::{doc}")
    }

    /// Adds a file (`name` without the extension); returns its `drivewsid`.
    pub fn drive_file(
        &self,
        parent: &str,
        name: &str,
        ext: Option<&str>,
        content: Vec<u8>,
    ) -> String {
        let mut s = self.state.lock().unwrap();
        let (zone, pdoc) = Self::parent_of(&s, parent);
        let key = s.put_file("public.data", content);
        let doc = s.drive.new_doc();
        let now = now_s();
        let node = DriveNode {
            zone: zone.clone(),
            doc: doc.clone(),
            kind: NodeKind::File,
            parent: Some(pdoc),
            name: name.to_owned(),
            ext: ext.map(str::to_owned),
            file: Some(key),
            thumb: None,
            birth: now,
            mtime: now,
            changed: now,
            opened: Some(now),
            structure_tag: 0,
            content_tag: 0,
            structure_seq: 0,
            content_seq: 0,
            restore_parent: None,
            trash_dir: false,
        };
        s.drive
            .zones
            .get_mut(&zone)
            .unwrap()
            .nodes
            .insert(doc.clone(), node);
        s.drive.touch(&zone, &doc, true);
        s.drive.touch(&zone, &doc, false);
        format!("FILE::{zone}::{doc}")
    }

    fn with_node<T>(&self, id: &str, f: impl FnOnce(&mut State, String, String) -> T) -> T {
        let mut s = self.state.lock().unwrap();
        let n = s.drive.find(id).unwrap_or_else(|| panic!("no item {id}"));
        let (zone, doc) = (n.zone.clone(), n.doc.clone());
        f(&mut s, zone, doc)
    }

    /// Gives a file a preview image.
    pub fn drive_thumbnail(&self, file: &str, jpeg: Vec<u8>) {
        self.with_node(file, |s, zone, doc| {
            let key = s.put_file("public.jpeg", jpeg);
            s.drive
                .zones
                .get_mut(&zone)
                .unwrap()
                .nodes
                .get_mut(&doc)
                .unwrap()
                .thumb = Some(key);
            s.drive.touch(&zone, &doc, false);
        });
    }

    /// Replaces a file's content.
    pub fn drive_edit(&self, file: &str, content: Vec<u8>) {
        self.with_node(file, |s, zone, doc| {
            let key = s.put_file("public.data", content);
            let n = s
                .drive
                .zones
                .get_mut(&zone)
                .unwrap()
                .nodes
                .get_mut(&doc)
                .unwrap();
            n.file = Some(key);
            let now = DriveState::bump_time(n);
            n.mtime = now;
            s.drive.touch(&zone, &doc, false);
        });
    }

    /// Renames an item (`name` without the extension).
    pub fn drive_rename(&self, id: &str, name: &str) {
        self.with_node(id, |s, zone, doc| {
            let n = s
                .drive
                .zones
                .get_mut(&zone)
                .unwrap()
                .nodes
                .get_mut(&doc)
                .unwrap();
            n.name = name.to_owned();
            DriveState::bump_time(n);
            s.drive.touch(&zone, &doc, true);
        });
    }

    /// Moves an item into another folder of the same zone.
    pub fn drive_move(&self, id: &str, parent: &str) {
        let (pzone, pdoc) = Self::parent_of(&self.state.lock().unwrap(), parent);
        self.with_node(id, |s, zone, doc| {
            assert_eq!(zone, pzone, "moves across zones are not modelled");
            // The old parent's counts change as well.
            let old = s.drive.zones[&zone].nodes[&doc].parent.clone();
            let n = s
                .drive
                .zones
                .get_mut(&zone)
                .unwrap()
                .nodes
                .get_mut(&doc)
                .unwrap();
            n.parent = Some(pdoc);
            DriveState::bump_time(n);
            s.drive.touch(&zone, &doc, true);
            if let Some(old) = old {
                s.drive.touch(&zone, &old, true);
            }
        });
    }

    /// Deletes an item for good, with everything below it.
    pub fn drive_delete(&self, id: &str) {
        self.with_node(id, |s, zone, doc| {
            let parent = s.drive.zones[&zone].nodes[&doc].parent.clone();
            let mut stack = vec![doc];
            while let Some(d) = stack.pop() {
                let z = s.drive.zones.get_mut(&zone).unwrap();
                stack.extend(
                    z.nodes
                        .values()
                        .filter(|c| c.parent.as_deref() == Some(d.as_str()))
                        .map(|c| c.doc.clone()),
                );
                let n = z.nodes.remove(&d).unwrap();
                let names: Vec<(&'static str, String)> = match n.kind {
                    NodeKind::Folder => vec![("structure", format!("directory/{d}"))],
                    NodeKind::File => vec![
                        ("structure", format!("documentStructure/{d}")),
                        ("content", format!("documentContent/{d}")),
                    ],
                };
                for (t, name) in names {
                    z.seq += 1;
                    let seq = z.seq;
                    z.gone.insert(name, (t, seq));
                }
            }
            if let Some(p) = parent {
                s.drive.touch(&zone, &p, true);
            }
        });
    }

    /// Takes an item (with everything below it) out of its zone: what a
    /// deletion and a move to Recently Deleted have in common.
    fn take_out(s: &mut State, zone: &str, doc: &str) -> Vec<DriveNode> {
        let parent = s.drive.zones[zone].nodes[doc].parent.clone();
        let mut out = Vec::new();
        let mut stack = vec![doc.to_owned()];
        while let Some(d) = stack.pop() {
            let z = s.drive.zones.get_mut(zone).unwrap();
            stack.extend(
                z.nodes
                    .values()
                    .filter(|c| c.parent.as_deref() == Some(d.as_str()))
                    .map(|c| c.doc.clone()),
            );
            let n = z.nodes.remove(&d).unwrap();
            let names: Vec<(&'static str, String)> = match n.kind {
                NodeKind::Folder => vec![("structure", format!("directory/{d}"))],
                NodeKind::File => vec![
                    ("structure", format!("documentStructure/{d}")),
                    ("content", format!("documentContent/{d}")),
                ],
            };
            for (t, name) in names {
                z.seq += 1;
                let seq = z.seq;
                z.gone.insert(name, (t, seq));
            }
            out.push(n);
        }
        if let Some(p) = parent {
            s.drive.touch(zone, &p, true);
        }
        out
    }

    /// The zone's hidden `.Trash` folder (made on first use).
    fn trash_dir(s: &mut State, zone: &str) -> String {
        let top = if zone == CLOUD_DOCS {
            "root"
        } else {
            "documents"
        };
        if let Some(n) = s.drive.zones[zone].nodes.values().find(|n| n.trash_dir) {
            return n.doc.clone();
        }
        let doc = s.drive.new_doc();
        let now = now_s();
        let node = DriveNode {
            zone: zone.to_owned(),
            doc: doc.clone(),
            kind: NodeKind::Folder,
            parent: Some(top.to_owned()),
            name: ".Trash".into(),
            ext: None,
            file: None,
            thumb: None,
            birth: now,
            mtime: now,
            changed: now,
            opened: None,
            structure_tag: 0,
            content_tag: 0,
            structure_seq: 0,
            content_seq: 0,
            restore_parent: None,
            trash_dir: true,
        };
        s.drive
            .zones
            .get_mut(zone)
            .unwrap()
            .nodes
            .insert(doc.clone(), node);
        s.drive.touch(zone, &doc, true);
        doc
    }

    /// Moves an item to Recently Deleted, as iCloud does: its structure
    /// points to the zone's `.Trash` folder and names where it was; what a
    /// folder holds goes along unchanged.
    pub fn drive_trash(&self, id: &str) {
        self.with_node(id, |s, zone, doc| {
            let trash = Self::trash_dir(s, &zone);
            let n = s
                .drive
                .zones
                .get_mut(&zone)
                .unwrap()
                .nodes
                .get_mut(&doc)
                .unwrap();
            let old = n.parent.replace(trash);
            n.restore_parent = old.clone();
            DriveState::bump_time(n);
            s.drive.touch(&zone, &doc, true);
            if let Some(old) = old {
                s.drive.touch(&zone, &old, true);
            }
        });
    }

    /// Puts an item back from Recently Deleted: its structure points to the
    /// folder it came from again (same id).
    pub fn drive_put_back(&self, id: &str) {
        self.with_node(id, |s, zone, doc| {
            let n = s
                .drive
                .zones
                .get_mut(&zone)
                .unwrap()
                .nodes
                .get_mut(&doc)
                .unwrap();
            let back = n
                .restore_parent
                .take()
                .unwrap_or_else(|| panic!("{id} is not in Recently Deleted"));
            let trash = n.parent.replace(back);
            DriveState::bump_time(n);
            s.drive.touch(&zone, &doc, true);
            if let Some(t) = trash {
                s.drive.touch(&zone, &t, true);
            }
        });
    }

    /// Deletes an item from Recently Deleted for good.
    pub fn drive_empty_trash_item(&self, id: &str) {
        self.drive_delete(id);
    }

    /// Moves a file into a folder of another zone (an app's folder): it
    /// leaves its zone and comes back there under a new id with the same
    /// content. Returns its new `drivewsid`.
    pub fn drive_move_across(&self, id: &str, parent: &str) -> String {
        let (pzone, pdoc) = Self::parent_of(&self.state.lock().unwrap(), parent);
        let node = self.with_node(id, |s, zone, doc| {
            assert_ne!(zone, pzone, "use drive_move within a zone");
            Self::take_out(s, &zone, &doc).remove(0)
        });
        assert_eq!(
            node.kind,
            NodeKind::File,
            "only files are moved across here"
        );
        let mut s = self.state.lock().unwrap();
        let doc = s.drive.new_doc();
        let n = DriveNode {
            zone: pzone.clone(),
            doc: doc.clone(),
            parent: Some(pdoc),
            structure_tag: 0,
            content_tag: 0,
            structure_seq: 0,
            content_seq: 0,
            ..node
        };
        s.drive
            .zones
            .get_mut(&pzone)
            .unwrap()
            .nodes
            .insert(doc.clone(), n);
        s.drive.touch(&pzone, &doc, true);
        s.drive.touch(&pzone, &doc, false);
        format!("FILE::{pzone}::{doc}")
    }

    /// An item of the fake drive, by `drivewsid`.
    pub fn drive_node(&self, id: &str) -> Option<DriveNode> {
        self.state.lock().unwrap().drive.find(id).cloned()
    }

    /// The content of a file of the fake drive.
    pub fn drive_content(&self, id: &str) -> Vec<u8> {
        let s = self.state.lock().unwrap();
        let n = s.drive.find(id).unwrap_or_else(|| panic!("no item {id}"));
        s.files[n.file.as_ref().unwrap()].to_vec()
    }

    /// The etag the folder service shows for an item.
    pub fn drive_etag(&self, id: &str) -> String {
        let s = self.state.lock().unwrap();
        DriveState::etag(s.drive.find(id).unwrap_or_else(|| panic!("no item {id}")))
    }

    /// Makes every drive sync token stale.
    pub fn drive_reject_tokens(&self) {
        self.state.lock().unwrap().drive.generation += 1;
    }

    /// Fills the drive with a small, fixed sample (for tests and the
    /// stand-in): nested folders, files of several kinds, an empty file, a
    /// name in each Unicode form, and two app libraries.
    pub fn drive_sample(&self) -> SampleDrive {
        let documents = self.drive_folder(ROOT, "Documents");
        let trips = self.drive_folder(&documents, "Trips");
        let lisbon = self.drive_folder(&trips, "Lisbon 2024");
        let empty_folder = self.drive_folder(ROOT, "Empty");
        let mut files = vec![
            self.drive_file(&documents, "Report", Some("pdf"), pdf(4_000, 1)),
            self.drive_file(
                &documents,
                "Notes",
                Some("txt"),
                b"Things to pack:\n- passport\n".to_vec(),
            ),
            self.drive_file(&documents, "Empty", Some("txt"), Vec::new()),
            self.drive_file(
                &trips,
                "Itinerary",
                Some("csv"),
                b"day,city\n1,Lisbon\n2,Porto\n".to_vec(),
            ),
            // The same accented name in its composed and decomposed forms.
            self.drive_file(
                &lisbon,
                "Caf\u{e9}",
                Some("jpg"),
                crate::icloud::content("public.jpeg", 30_000, 41),
            ),
            self.drive_file(
                &lisbon,
                "Cafe\u{301} 2",
                Some("jpg"),
                crate::icloud::content("public.jpeg", 20_000, 42),
            ),
            self.drive_file(
                &lisbon,
                "Clip",
                Some("mov"),
                crate::icloud::content("com.apple.quicktime-movie", 120_000, 43),
            ),
            self.drive_file(ROOT, "Archive", Some("zip"), zip_header(8_000)),
            self.drive_file(ROOT, "README", None, b"no extension\n".to_vec()),
        ];
        self.drive_thumbnail(&files[4], crate::icloud::content("public.jpeg", 900, 44));
        let pages = self.drive_app("com.apple.Pages", "Pages");
        files.push(self.drive_file(&pages, "Letter", Some("pages"), zip_header(5_000)));
        let numbers = self.drive_app("com.apple.Numbers", "Numbers");
        files.push(self.drive_file(&numbers, "Budget", Some("numbers"), zip_header(6_000)));
        SampleDrive {
            folders: vec![documents, trips, lisbon, empty_folder],
            files,
            apps: vec![pages, numbers],
        }
    }
}

/// What [`Fake::drive_sample`] made, as `drivewsid`s.
#[derive(Debug, Clone)]
pub struct SampleDrive {
    pub folders: Vec<String>,
    pub files: Vec<String>,
    pub apps: Vec<String>,
}

/// The root of the fake drive.
const ROOT: &str = "FOLDER::com.apple.CloudDocs::root";

fn pdf(size: usize, seed: u64) -> Vec<u8> {
    let mut v = b"%PDF-1.7\n".to_vec();
    v.extend(crate::icloud::content("public.data", size, seed));
    v
}

fn zip_header(size: usize) -> Vec<u8> {
    let mut v = b"PK\x03\x04".to_vec();
    v.extend(crate::icloud::content("public.data", size, size as u64));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_dates_and_tags() {
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(1_614_834_367), "2021-03-04T05:06:07Z");
        assert_eq!(iso(951_825_600), "2000-02-29T12:00:00Z");
        assert_eq!(b36(0), "0");
        assert_eq!(b36(35), "z");
        assert_eq!(b36(36), "10");
    }
}
