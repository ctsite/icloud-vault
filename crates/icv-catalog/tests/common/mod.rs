//! Synthetic fixtures shared by the integration tests. Every name, path and
//! record here is made up.

#![allow(dead_code)]

use std::sync::Arc;

use icv_catalog::time::now_ms;
use icv_catalog::*;
use serde_json::json;
use tempfile::TempDir;

pub const T0: i64 = 1_700_000_000_000;
pub const HOUR: i64 = 3_600_000;
pub const DAY: i64 = 24 * HOUR;

pub struct World {
    pub dir: TempDir,
    pub cat: Catalog,
    /// The super administrator, made at setup.
    pub root: UserId,
    /// An administrator without any grant.
    pub admin: UserId,
    pub alice: UserId,
    pub bob: UserId,
    pub acc_a: AccountId,
    pub acc_b: AccountId,
    pub lib_a: LibraryId,
    pub lib_b: LibraryId,
}

pub fn catalog() -> (TempDir, Catalog) {
    let dir = tempfile::tempdir().unwrap();
    let cat = Catalog::open(dir.path().join("catalog.db")).unwrap();
    (dir, cat)
}

pub fn user(cat: &Catalog, name: &str, role: Role) -> UserId {
    cat.writer()
        .unwrap()
        .create_user(
            &Actor::system(),
            &NewUser {
                username: name,
                display_name: name,
                password_hash: Some("$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA"),
                role,
                locale: None,
                must_change_password: false,
            },
            T0,
        )
        .unwrap()
}

pub fn account(cat: &Catalog, actor: &Actor, owner: UserId, name: &str) -> AccountId {
    cat.writer()
        .unwrap()
        .create_account(
            actor,
            owner,
            &NewAccount {
                display_name: name,
                apple_id: &format!("{name}@example.invalid"),
                realm: Realm::Global,
                folder: icv_catalog::AccountFolder::Photos(&format!("/icloud/{name}")),
                layout_template: "{yyyy}/{mm}/{dd}/{filename}",
                schedule: json!({}),
                filters: json!({}),
                options: json!({}),
                save_password: true,
            },
            T0,
        )
        .unwrap()
}

pub fn library(cat: &Catalog, account: AccountId, zone: &str, kind: LibraryKind) -> LibraryId {
    cat.writer()
        .unwrap()
        .upsert_library(
            account,
            &ZoneInput {
                database: CkDatabase::Private,
                zone_name: zone,
                zone_owner: Some("_owner"),
                zone_type: Some("REGULAR_CUSTOM_ZONE"),
                kind,
            },
            T0,
        )
        .unwrap()
}

/// The super administrator, an administrator, Alice (owns account A) and
/// Bob (owns account B). Neither administrator has a grant.
pub fn world() -> World {
    let (dir, cat) = catalog();
    let root = user(&cat, "root", Role::SuperAdmin);
    let admin = user(&cat, "admin", Role::Admin);
    let alice = user(&cat, "alice", Role::User);
    let bob = user(&cat, "bob", Role::User);
    let acc_a = account(&cat, &Actor::user(admin), alice, "alpha");
    let acc_b = account(&cat, &Actor::user(admin), bob, "bravo");
    let lib_a = library(&cat, acc_a, "PrimarySync", LibraryKind::Primary);
    let lib_b = library(&cat, acc_b, "PrimarySync", LibraryKind::Primary);
    World {
        dir,
        cat,
        root,
        admin,
        alice,
        bob,
        acc_a,
        acc_b,
        lib_a,
        lib_b,
    }
}

/// Alice and Bob share their accounts (photos and files) with the super
/// administrator, who otherwise sees neither: tests that read everything
/// through one viewer use root after this.
#[allow(dead_code)]
pub fn share_with_root(w: &World) {
    let mut wr = w.cat.writer().unwrap();
    for (owner, account) in [(w.alice, w.acc_a), (w.bob, w.acc_b)] {
        wr.grant_access(&Actor::user(owner), account, w.root, AccessRole::Viewer, T0)
            .unwrap();
        wr.set_viewer_files(&Actor::user(owner), account, w.root, true, T0)
            .unwrap();
    }
}

pub fn file(kind: FileKind, destination: Destination, checksum: &str) -> RemoteFile {
    RemoteFile {
        kind,
        destination,
        wanted: true,
        uti: Some("public.jpeg".into()),
        width: Some(4032),
        height: Some(3024),
        size: Some(1_000_000),
        fingerprint: Some(format!("fp-{checksum}")),
        checksum: Some(checksum.into()),
    }
}

/// An asset taken at `taken_at` (UTC, offset 0) with a master `m-<name>`.
pub fn asset(name: &str, taken_at: i64) -> AssetRecord {
    AssetRecord {
        record_name: name.into(),
        change_tag: Some("t1".into()),
        master_record: Some(format!("m-{name}")),
        taken_at: Some(taken_at),
        added_at: Some(taken_at),
        tz_offset: Some(0),
        media_kind: MediaKind::Photo,
        width: Some(4032),
        height: Some(3024),
        raw: Some(json!({"recordName": name, "recordType": "CPLAsset"}).to_string()),
        ..AssetRecord::default()
    }
}

/// The master of [`asset`]: an original (backup) and a thumbnail (cache).
pub fn master(name: &str, filename: &str) -> MasterRecord {
    MasterRecord {
        record_name: format!("m-{name}"),
        change_tag: Some("t1".into()),
        filename: Some(filename.into()),
        item_type: Some("public.heic".into()),
        width: Some(4032),
        height: Some(3024),
        files: vec![
            file(
                FileKind::Original,
                Destination::Backup,
                &format!("orig-{name}"),
            ),
            file(
                FileKind::Thumb,
                Destination::Cache,
                &format!("thumb-{name}"),
            ),
        ],
        raw: Some(
            json!({"recordName": format!("m-{name}"), "recordType": "CPLMaster"}).to_string(),
        ),
        ..MasterRecord::default()
    }
}

pub fn pair(name: &str, taken_at: i64, filename: &str) -> Vec<RecordChange> {
    vec![
        RecordChange::Asset(Box::new(asset(name, taken_at))),
        RecordChange::Master(Box::new(master(name, filename))),
    ]
}

pub fn apply(cat: &Catalog, library: LibraryId, changes: &[RecordChange]) -> ApplyStats {
    apply_with(cat, library, changes, None, None)
}

pub fn apply_with(
    cat: &Catalog,
    library: LibraryId,
    changes: &[RecordChange],
    token: Option<&str>,
    run: Option<SyncRunId>,
) -> ApplyStats {
    cat.writer()
        .unwrap()
        .apply_changes(
            &ChangeBatch {
                library,
                changes,
                sync_token: token,
                run,
                extract_version: 1,
                enumeration: None,
            },
            T0,
        )
        .unwrap()
}

pub fn viewer(cat: &Catalog, user: UserId) -> Viewer {
    cat.reader()
        .unwrap()
        .viewer_for_user(user)
        .unwrap()
        .unwrap()
}

/// A viewer through a web session; `elevated` unlocks the hidden area.
pub fn session_viewer(cat: &Catalog, user: UserId, token: &[u8], elevated: bool) -> Viewer {
    let now = now_ms();
    let mut w = cat.writer().unwrap();
    let session = w
        .create_session(user, token, false, now + HOUR, Some("192.0.2.1"), None, now)
        .unwrap();
    if elevated {
        w.elevate_session(session, now + HOUR, now).unwrap();
    }
    drop(w);
    let (v, _) = cat
        .reader()
        .unwrap()
        .viewer_for_session(token)
        .unwrap()
        .unwrap();
    v
}

pub fn asset_id(cat: &Catalog, v: &Viewer, area: Area, title_or_name: &str) -> Option<AssetId> {
    let r = cat.reader().unwrap();
    let page = r
        .timeline(
            v,
            &AssetFilter {
                area: Some(area),
                ..AssetFilter::default()
            },
            None,
            1000,
        )
        .unwrap();
    page.items
        .iter()
        .find(|s| {
            r.asset(v, s.id).unwrap().is_some_and(|d| {
                d.record_name == title_or_name || d.title.as_deref() == Some(title_or_name)
            })
        })
        .map(|s| s.id)
}

pub fn timeline_ids(cat: &Catalog, v: &Viewer, filter: &AssetFilter<'_>) -> Vec<AssetId> {
    let r = cat.reader().unwrap();
    let mut out = Vec::new();
    let mut after = None;
    loop {
        let page = r.timeline(v, filter, after, 7).unwrap();
        out.extend(page.items.iter().map(|s| s.id));
        match page.next {
            Some(c) => after = Some(c),
            None => break,
        }
    }
    out
}

/// Marks every backup file of an account downloaded and verified.
pub fn download_all(cat: &Catalog, account: AccountId, run: Option<SyncRunId>) -> Vec<AssetId> {
    let mut announced = Vec::new();
    loop {
        let tasks = cat
            .writer()
            .unwrap()
            .claim_downloads(account, 50, 60_000, T0)
            .unwrap();
        if tasks.is_empty() {
            break;
        }
        for t in tasks {
            let path = format!("2023/11/{}-{}", t.record_name, t.kind.as_str());
            announced.extend(
                cat.writer()
                    .unwrap()
                    .complete_download(
                        t.file,
                        &Downloaded {
                            local_path: &path,
                            size: 1_000_000,
                            sha256: &[7u8; 32],
                            checksum_ok: Some(true),
                            verified: true,
                        },
                        run,
                        T0,
                    )
                    .unwrap(),
            );
        }
    }
    announced
}

/// Names places by an item's latitude: [`place_at`]`(i)` is a location it
/// names `names[i]` (a locality without a Chinese name in the made-up
/// country `Q`, with no region), any other location none.
pub struct NamedPlaces {
    pub names: Vec<String>,
    pub version: i64,
}

impl PlaceResolver for NamedPlaces {
    fn version(&self) -> i64 {
        self.version
    }

    fn resolve(&self, latitude: f64, longitude: f64) -> Option<PlaceInput> {
        if longitude != 0.0 || latitude.fract() != 0.0 || latitude < 0.0 {
            return None;
        }
        let name = self.names.get(latitude as usize)?;
        Some(PlaceInput {
            key: format!("test-{latitude}"),
            country_code: "QQ".into(),
            country: PlaceName {
                en: "Q".into(),
                zh_hant: None,
            },
            region: None,
            locality: Some(PlaceName {
                en: name.clone(),
                zh_hant: None,
            }),
            aliases: Vec::new(),
        })
    }
}

/// A location [`NamedPlaces`] names with its `i`-th name.
pub fn place_at(i: usize) -> Location {
    Location {
        latitude: i as f64,
        longitude: 0.0,
        altitude: None,
    }
}

/// Lets the catalog name places with [`NamedPlaces`] of `names`.
pub fn name_places(cat: &Catalog, names: &[&str]) {
    cat.set_place_resolver(Arc::new(NamedPlaces {
        names: names.iter().map(|n| (*n).to_owned()).collect(),
        version: 1,
    }));
}
