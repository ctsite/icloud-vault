//! Shared albums of the newer kind in the fake: `SharedCollection-<UUID>`
//! zones of the photo container.
//!
//! Seen on real accounts: the owner has the zone in its private database,
//! a member who accepted has the same zone (same name, same owner, same
//! records) in its shared database. `changes/zone` reads it like the
//! library; library queries fail in it ("Index has invalid data"). Its
//! records are `CPLAsset` and `CPLMaster` in the library's format (with
//! originals, place, favourite and time zone; `assetBatchId` groups what
//! was added together; `created.userRecordName` is who added it), one
//! `cloudkit.share` (`cloudkit.type` `photos_sharedcollections`,
//! `cloudkit.title`, the owner, the participants with their acceptance and
//! names, the current user's own participant), and a few records of other
//! types (`CPLPost` and `CPLLibraryInfo` among them, one of each).
//!
//! Made up here: every value; the change token's form (`col:<n>`); what a
//! removed item leaves (bare deletion records, as in the library).

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use serde_json::{Value, json};

use crate::icloud::{Item, State};

/// A member of a collection.
#[derive(Debug, Clone)]
pub struct CollectionMember {
    /// The user's record name (`_` and 32 hex digits).
    pub user: String,
    pub given: String,
    pub family: String,
    pub owner: bool,
    pub accepted: bool,
}

/// An item of a collection: a library item, who added it and its batch.
#[derive(Debug, Clone)]
pub struct CollectionItem {
    pub item: Item,
    pub contributor: String,
    pub batch: String,
    pub added_ms: i64,
}

#[derive(Debug, Clone)]
pub(crate) enum CollectionRec {
    Share,
    Asset(String),
    Master(String),
    Other(&'static str),
    Gone,
}

/// A `SharedCollection-` zone.
#[derive(Debug, Clone)]
pub struct Collection {
    pub zone: String,
    /// The zone owner's user record name.
    pub owner: String,
    /// The account owns it (its private database has the zone); else it
    /// is a member (its shared database has it).
    pub owned: bool,
    pub title: String,
    pub members: Vec<CollectionMember>,
    pub items: BTreeMap<String, CollectionItem>,
    pub(crate) records: BTreeMap<String, (u64, CollectionRec)>,
    pub(crate) seq: u64,
    /// The database change counter at its last change.
    pub changed_at: u64,
    /// The account sees it (false once it left: deleted, or no longer
    /// shared with the account).
    pub listed: bool,
}

/// The account's own user record name in the fake.
pub const ME: &str = crate::icloud::OWNER;

/// Someone else's user record name.
pub fn other_user(n: u64) -> String {
    format!("_{:032x}", 0xabc0_0000_u64 + n)
}

impl Collection {
    pub(crate) fn touch(&mut self, name: &str, rec: CollectionRec) {
        self.seq += 1;
        self.records.insert(name.to_owned(), (self.seq, rec));
    }

    pub(crate) fn zone_id(&self) -> Value {
        json!({"zoneName": self.zone, "ownerRecordName": self.owner,
               "zoneType": "REGULAR_CUSTOM_ZONE"})
    }

    fn participant(&self, m: &CollectionMember) -> Value {
        json!({
            "participantId": format!("{}-p", m.user),
            "type": if m.owner { "OWNER" } else { "USER" },
            "acceptanceStatus": if m.accepted { "ACCEPTED" } else { "INVITED" },
            "permission": "READ_WRITE",
            "orgUser": false,
            "protectionInfo": {"bytes": "AAAA", "pcsChangeTag": ""},
            "userIdentity": {
                "userRecordName": m.user,
                "nameComponents": {"givenName": m.given, "familyName": m.family},
                "lookupInfo": {"emailAddress": format!("{}@example.invalid", m.given.to_lowercase())},
            },
        })
    }

    fn share_json(&self) -> Value {
        let t = |k: &str, v: Value| json!({"type": k, "value": v});
        let owner = self.members.iter().find(|m| m.owner);
        let me = self
            .members
            .iter()
            .find(|m| m.user == ME)
            .or(owner)
            .expect("a member");
        let participants: Vec<Value> = self
            .members
            .iter()
            .filter(|m| self.owned || m.accepted)
            .map(|m| self.participant(m))
            .collect();
        json!({
            "recordName": "cloudkit.zoneshare",
            "recordType": "cloudkit.share",
            "recordChangeTag": format!("s{}", self.seq),
            "deleted": false,
            "created": {"timestamp": 1_717_000_000_000_i64, "userRecordName": self.owner, "deviceID": "1"},
            "modified": {"timestamp": 1_717_000_000_000_i64, "userRecordName": self.owner, "deviceID": "1"},
            "fields": {
                "cloudkit.type": t("STRING", json!("photos_sharedcollections")),
                "cloudkit.title": t("STRING", json!(self.title)),
                "cloudkit.thumbnailImageData": t("BYTES", json!(B64.encode(b"thumb"))),
                "keyAssetIdentifier": t("STRING", json!("key")),
                "sharedCollectionState": t("INT64", json!(1)),
                "viewingMode": t("INT64", json!(0)),
            },
            "owner": owner.map(|m| self.participant(m)),
            "currentUserParticipant": self.participant(me),
            "participants": participants,
            "invitedPCS": {"bytes": "AAAA", "pcsChangeTag": "x"},
            "publicPermission": "NONE",
            "displayedHostname": "www.example.invalid",
            "denyAccessRequests": false,
            "blocked": [],
        })
    }

    /// The record of a name as `changes/zone` gives it.
    pub(crate) fn record_json(
        &self,
        s: &State,
        name: &str,
        rec: &CollectionRec,
        base: &str,
    ) -> Value {
        match rec {
            CollectionRec::Share => self.share_json(),
            CollectionRec::Asset(a) => {
                let ci = &self.items[a];
                let mut v = s.asset_json(&ci.item, base);
                v["fields"]["masterRef"]["value"]["zoneID"] = self.zone_id();
                v["fields"]["addedDate"] = json!({"type": "TIMESTAMP", "value": ci.added_ms});
                v["fields"]["assetBatchId"] = json!({"type": "STRING", "value": ci.batch});
                let stamp = json!({"timestamp": ci.added_ms, "userRecordName": ci.contributor,
                                   "deviceID": "2"});
                v["created"] = stamp.clone();
                v["modified"] = stamp;
                v
            }
            CollectionRec::Master(a) => {
                let ci = &self.items[a];
                let mut v = s.master_json(&ci.item, base);
                v["created"] = json!({"timestamp": ci.added_ms, "userRecordName": ci.contributor,
                                      "deviceID": "2"});
                v
            }
            CollectionRec::Other(kind) => json!({
                "recordName": name,
                "recordType": kind,
                "recordChangeTag": "o1",
                "deleted": false,
                "fields": {},
            }),
            CollectionRec::Gone => json!({"recordName": name, "deleted": true}),
        }
    }
}

/// What a test puts into the fake's `SharedCollection-` zones.
impl crate::icloud::Fake {
    /// Adds a shared album of the newer kind and returns its zone's name.
    /// `owned`: the account shares it (the zone is in its private
    /// database); else someone else shares it with the account, which
    /// accepted (the zone is in its shared database).
    pub fn shared_collection(&self, title: &str, owned: bool) -> String {
        let mut s = self.state.lock().unwrap();
        s.shared.next += 1;
        let n = s.shared.next;
        let zone = format!("SharedCollection-{}", crate::icloud::uuid(740_000 + n));
        let other = other_user(n);
        let (owner, members) = if owned {
            (
                ME.to_owned(),
                vec![
                    CollectionMember {
                        user: ME.to_owned(),
                        given: "Alex".into(),
                        family: "Doe".into(),
                        owner: true,
                        accepted: true,
                    },
                    CollectionMember {
                        user: other,
                        given: "Kim".into(),
                        family: "Lee".into(),
                        owner: false,
                        accepted: true,
                    },
                ],
            )
        } else {
            (
                other.clone(),
                vec![
                    CollectionMember {
                        user: other,
                        given: "Kim".into(),
                        family: "Lee".into(),
                        owner: true,
                        accepted: true,
                    },
                    CollectionMember {
                        user: ME.to_owned(),
                        given: "Alex".into(),
                        family: "Doe".into(),
                        owner: false,
                        accepted: true,
                    },
                ],
            )
        };
        let mut c = Collection {
            zone: zone.clone(),
            owner,
            owned,
            title: title.to_owned(),
            members,
            items: BTreeMap::new(),
            records: BTreeMap::new(),
            seq: 0,
            changed_at: 0,
            listed: true,
        };
        c.touch("cloudkit.zoneshare", CollectionRec::Share);
        for (name, kind) in [("post-1", "CPLPost"), ("library-info", "CPLLibraryInfo")] {
            c.touch(name, CollectionRec::Other(kind));
        }
        c.changed_at = s.bump_db();
        s.shared.collections.push(c);
        zone
    }

    fn with_collection<T>(&self, zone: &str, f: impl FnOnce(&mut State, usize) -> T) -> T {
        let mut s = self.state.lock().unwrap();
        let i = s
            .shared
            .collections
            .iter()
            .position(|c| c.zone == zone)
            .expect("no such shared collection");
        let out = f(&mut s, i);
        let at = s.bump_db();
        s.shared.collections[i].changed_at = at;
        out
    }

    /// Adds a photo (an original HEIC with a place) to a collection, added
    /// by `contributor` (a user record name, [`ME`] for the account) in
    /// batch `batch`; returns the asset's record name.
    pub fn collection_photo(&self, zone: &str, n: u64, contributor: &str, batch: u64) -> String {
        let mut new = crate::icloud::NewItem::photo(900_000 + n);
        new.location = Some((38.7 + n as f64 / 1000.0, -9.1));
        new.filename = format!("IMG_{n:04}.HEIC");
        self.with_collection(zone, |s, i| {
            let item = s.make_item(900_000 + n, new);
            let asset = item.asset.clone();
            let master = item.master.clone();
            let added_ms = 1_717_300_000_000 + n as i64 * 60_000;
            let c = &mut s.shared.collections[i];
            c.items.insert(
                asset.clone(),
                CollectionItem {
                    item,
                    contributor: contributor.to_owned(),
                    batch: format!("batch-{batch}"),
                    added_ms,
                },
            );
            c.touch(&master, CollectionRec::Master(asset.clone()));
            c.touch(&asset, CollectionRec::Asset(asset.clone()));
            asset
        })
    }

    /// Removes an item from a collection (deleted by whoever may).
    pub fn collection_remove(&self, zone: &str, asset: &str) {
        self.with_collection(zone, |s, i| {
            let c = &mut s.shared.collections[i];
            if let Some(ci) = c.items.remove(asset) {
                c.touch(&ci.item.master, CollectionRec::Gone);
                c.touch(asset, CollectionRec::Gone);
            }
        });
    }

    /// Renames a collection.
    pub fn collection_rename(&self, zone: &str, title: &str) {
        self.with_collection(zone, |s, i| {
            let c = &mut s.shared.collections[i];
            c.title = title.to_owned();
            c.touch("cloudkit.zoneshare", CollectionRec::Share);
        });
    }

    /// The account no longer sees a collection (its owner deleted it or
    /// stopped sharing it with the account), or sees it again.
    pub fn collection_listed(&self, zone: &str, listed: bool) {
        self.with_collection(zone, |s, i| s.shared.collections[i].listed = listed);
    }

    /// The bytes of an item's original in a collection.
    pub fn collection_original(&self, zone: &str, asset: &str) -> Vec<u8> {
        let s = self.state.lock().unwrap();
        let c = s
            .shared
            .collections
            .iter()
            .find(|c| c.zone == zone)
            .expect("no such shared collection");
        s.files[&c.items[asset].item.original].to_vec()
    }
}
