//! iCloud's shared albums: what their records mean for the vault.
//!
//! Two kinds, each listing only its own albums:
//! * the newer kind is a CloudKit `SharedCollection-` zone of the photo
//!   container (the owner's private database, a member's shared one). It
//!   is walked like a library; its `CPLAsset`/`CPLMaster` records are the
//!   library's, with who added each item (`created.userRecordName`) and
//!   its batch (`assetBatchId`); its `cloudkit.share` names the album and
//!   its members;
//! * the older kind is the `sharedstreams` service: an album list, then
//!   each album's items by position (reduced copies of the photos).
//!
//! Every shared album is a library of its own in the catalog; its files go
//! to the account's shared-albums folder, one folder per album.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use icv_catalog::{
    Account, ApplyStats, AssetRecord, ChangeBatch, CkDatabase, Destination, EnumerationCoverage,
    Library, LibraryId, LibraryKind, MasterRecord, OtherRecord, RecordChange, SharedAlbumFacts,
    SharedAlbumRow, SharedItemFacts, SharedMember, SyncRunId, strip_share_secrets,
};
use icv_icloud::photos::{Record, ZoneId};
use icv_icloud::shared_albums::{AssetCursor, SharedAlbum, SharedItem, URL_LIFETIME_S};
use serde::Serialize;
use serde_json::Value;

use crate::Engine;
use crate::api::Api;
use crate::config::{AccountSettings, Versions};
use crate::download::{Downloader, UrlCache};
use crate::error::{EngineError, Result};
use crate::layout::{fold, sanitize_component, short_id};
use crate::mapping::{EXTRACT_VERSION, Mapped, map_record, strip_raw};
use crate::sync::{SyncMode, Walk, add_stats};

/// A shared album the account cannot sync because it has no account
/// folder yet (the older layout): the code the website words.
pub const NEEDS_ACCOUNT_FOLDER: &str = "shared_albums.needs_account_folder";
/// A shared album whose last sync failed.
pub const SYNC_FAILED: &str = "shared_album.sync_failed";

/// What a run did with the account's shared albums.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SharedAlbumsReport {
    /// Why they were not synced (a code), e.g. [`NEEDS_ACCOUNT_FOLDER`].
    pub blocked: Option<String>,
    /// Albums shared with the account now (both kinds).
    pub albums: usize,
    /// Albums whose items were listed.
    pub listed: usize,
    /// Albums that had not changed.
    pub unchanged: usize,
    /// Albums that could not be synced (each marked with
    /// [`SYNC_FAILED`]).
    pub failed: usize,
    /// Albums found no longer shared with the account.
    pub unshared: usize,
    /// The older kind's list could not be read (none of them was synced
    /// or marked).
    pub list_failed: bool,
    pub apply: ApplyStats,
}

/// Errors that stop the run rather than one album.
fn stops_run(e: &EngineError) -> bool {
    matches!(
        e,
        EngineError::Cancelled
            | EngineError::NeedsReauth
            | EngineError::SessionRejected
            | EngineError::Throttled { .. }
            | EngineError::Catalog(_)
    )
}

/// What a record of a `SharedCollection-` zone became.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CollectionMapped {
    Change(RecordChange),
    /// The album's own record.
    Share(Box<ShareFacts>),
    Ignored,
}

/// What a `cloudkit.share` says about its album.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct ShareFacts {
    pub name: Option<String>,
    pub owned: bool,
    pub owner_id: Option<String>,
    pub owner_name: Option<String>,
    pub members: Vec<SharedMember>,
    pub created_ms: Option<i64>,
    /// The record without keys, links and contact details.
    pub raw: Option<String>,
}

fn text(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Who made a record (`created.userRecordName`).
fn created_by(r: &Record) -> Option<String> {
    text(r.created.as_ref()?.extra.get("userRecordName"))
}

fn field_value<'a>(r: &'a Record, name: &str) -> Option<&'a Value> {
    r.fields.get(name).and_then(|f| f.get("value"))
}

/// A participant's name from its `nameComponents`.
fn person_name(p: &Value) -> Option<String> {
    let n = p.pointer("/userIdentity/nameComponents")?;
    let given = text(n.get("givenName"));
    let family = text(n.get("familyName"));
    match (given, family) {
        (Some(g), Some(f)) => Some(format!("{g} {f}")),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

fn person_id(p: &Value) -> Option<String> {
    text(p.pointer("/userIdentity/userRecordName"))
}

/// Reads a `cloudkit.share`.
pub(crate) fn share_facts(r: &Record) -> ShareFacts {
    let me = r.extra.get("currentUserParticipant");
    let owner = r.extra.get("owner");
    let me_id = me.and_then(person_id);
    let owner_id = owner.and_then(person_id).or_else(|| created_by(r));
    let owned = me
        .and_then(|p| p.get("type"))
        .and_then(Value::as_str)
        .is_some_and(|t| t == "OWNER")
        || (me_id.is_some() && me_id == owner_id);
    let mut members: Vec<SharedMember> = Vec::new();
    let all = r
        .extra
        .get("participants")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for p in all.iter().chain(owner).chain(me) {
        let Some(id) = person_id(p) else {
            continue;
        };
        if members.iter().any(|m| m.id == id) {
            continue;
        }
        let is_owner = Some(&id) == owner_id.as_ref()
            || p.get("type").and_then(Value::as_str) == Some("OWNER");
        members.push(SharedMember {
            name: person_name(p),
            owner: is_owner,
            accepted: is_owner
                || p.get("acceptanceStatus").and_then(Value::as_str) == Some("ACCEPTED"),
            me: Some(&id) == me_id.as_ref(),
            id,
        });
    }
    let owner_name = members
        .iter()
        .find(|m| m.owner)
        .and_then(|m| m.name.clone());
    let raw = serde_json::to_value(r).ok().map(|mut v| {
        strip_share_secrets(&mut v);
        v.to_string()
    });
    ShareFacts {
        name: field_value(r, "cloudkit.title").and_then(|v| text(Some(v))),
        owned,
        owner_id,
        owner_name,
        members,
        created_ms: r.created.as_ref().and_then(|c| c.timestamp),
        raw,
    }
}

/// The files a shared album keeps go to its folder, not the photos'.
fn to_shared_files(files: &mut [icv_catalog::RemoteFile]) {
    for f in files {
        if f.destination == Destination::Backup {
            f.destination = Destination::SharedAlbums;
        }
    }
}

/// Maps a record of a `SharedCollection-` zone.
pub(crate) fn map_collection_record(r: &Record, versions: &Versions) -> CollectionMapped {
    match r.record_type.as_deref() {
        Some("cloudkit.share") => return CollectionMapped::Share(Box::new(share_facts(r))),
        Some("CPLAsset" | "CPLMaster") | None => {}
        Some(other) => {
            // The album's other records (posts, settings, quota, the
            // zone's counters): kept as they are.
            return CollectionMapped::Change(RecordChange::Other(Box::new(OtherRecord {
                record_name: r.record_name.clone(),
                record_type: other.to_owned(),
                change_tag: r.record_change_tag.clone(),
                raw: strip_raw(r).unwrap_or_default(),
            })));
        }
    }
    match map_record(r, versions) {
        Mapped::Change(RecordChange::Asset(mut a)) => {
            a.shared = Some(SharedItemFacts {
                contributor: created_by(r),
                batch: field_value(r, "assetBatchId").and_then(|v| text(Some(v))),
                batch_at: a.added_at,
                position: None,
                likes: None,
            });
            to_shared_files(&mut a.files);
            CollectionMapped::Change(RecordChange::Asset(a))
        }
        Mapped::Change(RecordChange::Master(mut m)) => {
            to_shared_files(&mut m.files);
            CollectionMapped::Change(RecordChange::Master(m))
        }
        Mapped::Change(c @ RecordChange::Gone { .. }) => CollectionMapped::Change(c),
        Mapped::Change(_) | Mapped::Ignored | Mapped::Unavailable => CollectionMapped::Ignored,
    }
}

/// The record as JSON for the catalog: what [`strip_raw`] keeps, without
/// the CloudKit keys the older kind adds to every record (the share, its
/// participants, keys).
fn stream_raw(r: &Record) -> Option<String> {
    let mut v: Value = serde_json::from_str(&strip_raw(r)?).ok()?;
    if let Some(o) = v.as_object_mut() {
        o.retain(|k, _| {
            matches!(
                k.as_str(),
                "recordName"
                    | "recordType"
                    | "recordChangeTag"
                    | "fields"
                    | "pluginFields"
                    | "created"
                    | "modified"
                    | "deleted"
            )
        });
    }
    strip_share_secrets(&mut v);
    Some(v.to_string())
}

/// An item of an older-kind album as the catalog takes it: its asset (with
/// who added it, its batch and place) and its master.
pub(crate) fn stream_item(item: &SharedItem, versions: &Versions) -> (AssetRecord, MasterRecord) {
    let mut master =
        crate::mapping::master(&item.master_view(), stream_raw(&item.master), versions);
    to_shared_files(&mut master.files);
    let mut asset = crate::mapping::asset(&item.asset_view(), stream_raw(&item.asset), versions);
    to_shared_files(&mut asset.files);
    // The service gives no capture time: the original's creation date
    // stands in (the file's own, with its time zone, wins when it has one).
    if asset.taken_at.is_none() {
        asset.taken_at = field_value(&item.master, "originalCreationDate").and_then(Value::as_i64);
    }
    let c = item.contribution();
    asset.shared = Some(SharedItemFacts {
        contributor: c.contributed_by,
        batch: c.batch_group,
        batch_at: c.batch_created_ms.or(asset.added_at),
        position: Some(i64::try_from(item.position).unwrap_or(i64::MAX)),
        likes: c.like_count,
    });
    (asset, master)
}

/// The older kind's members, from `webgetalbumview`'s `sharinginfo` (the
/// owner is the one whose `sharingtype` is `owned`; `caller` is the
/// account's own id).
pub(crate) fn stream_members(view: &Value, caller: Option<&str>) -> Vec<SharedMember> {
    let Some(list) = view.get("sharinginfo").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out: Vec<SharedMember> = Vec::new();
    for p in list {
        let Some(id) = text(p.get("personid")) else {
            continue;
        };
        if out.iter().any(|m| m.id == id) {
            continue;
        }
        let kind = p.get("sharingtype").and_then(Value::as_str).unwrap_or("");
        let name = text(p.get("fullname")).or_else(|| {
            match (text(p.get("firstname")), text(p.get("lastname"))) {
                (Some(f), Some(l)) => Some(format!("{f} {l}")),
                (Some(x), None) | (None, Some(x)) => Some(x),
                (None, None) => None,
            }
        });
        out.push(SharedMember {
            me: caller == Some(id.as_str()),
            name,
            owner: kind == "owned",
            accepted: kind == "owned" || kind == "subscribed",
            id,
        });
    }
    out
}

/// The entry of one album in a `webgetalbumview` answer.
pub(crate) fn album_view_entry<'a>(view: &'a Value, guid: &str) -> Option<&'a Value> {
    let albums = view.get("albums").or_else(|| view.get("albumlist"))?;
    match albums {
        Value::Array(a) => a
            .iter()
            .find(|x| x.get("albumguid").and_then(Value::as_str) == Some(guid)),
        Value::Object(m) => m.get(guid),
        _ => None,
    }
}

/// The folders an album may take in the shared-albums folder, in order of
/// preference: its name, then with its owner, its date, its id. With the
/// keys they are compared by.
pub(crate) fn folder_choices(
    name: Option<&str>,
    owner: Option<&str>,
    created_ms: Option<i64>,
    key: &str,
) -> Vec<(String, String)> {
    let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) else {
        return Vec::new();
    };
    let base = sanitize_component(name);
    let mut out = vec![base.clone()];
    if let Some(o) = owner.map(str::trim).filter(|o| !o.is_empty()) {
        out.push(sanitize_component(&format!("{base} ({o})")));
    }
    if let Some(ms) = created_ms
        && let Some(d) = chrono::DateTime::from_timestamp_millis(ms)
    {
        out.push(sanitize_component(&format!(
            "{base} ({})",
            d.format("%Y-%m-%d")
        )));
    }
    out.push(sanitize_component(&format!("{base} ({})", short_id(key))));
    let mut seen = std::collections::HashSet::new();
    out.into_iter()
        .filter(|f| seen.insert(fold(f)))
        .map(|f| {
            let k = fold(&f);
            (f, k)
        })
        .collect()
}

/// How many items an older-kind album has now.
async fn album_count(api: &Api, album: &SharedAlbum) -> Result<u64> {
    api.call_shared(|c| {
        let a = album.clone();
        Box::pin(async move { c.asset_count(&a).await })
    })
    .await
}

/// How long before their end the older kind's links are no longer used.
const URL_MARGIN_S: i64 = 15 * 60;

impl Engine {
    /// Records a shared album of the newer kind that a zone list showed
    /// (its name and members come with its records).
    pub(crate) async fn record_collection(
        &self,
        account: icv_catalog::AccountId,
        database: CkDatabase,
        zone: &ZoneId,
    ) -> Result<Library> {
        let key = zone.zone_name.clone();
        let owner = zone.owner_record_name.clone();
        let now = icv_catalog::time::now_ms();
        let id = self
            .inner
            .db(move |c| {
                c.writer()?.upsert_shared_album(
                    account,
                    &SharedAlbumFacts {
                        kind: LibraryKind::SharedCollection,
                        database,
                        key: &key,
                        zone_owner: owner.as_deref(),
                        name: None,
                        owned: database == CkDatabase::Private,
                        owner_id: None,
                        owner_name: None,
                        members: None,
                        allow_contributions: None,
                        public: None,
                        icloud_created_at: None,
                        raw: None,
                        folders: &[],
                    },
                    now,
                )
            })
            .await?;
        self.inner
            .db(move |c| c.reader()?.library(id))
            .await?
            .ok_or_else(|| EngineError::Invalid("library vanished".into()))
    }

    /// Takes in what a newer-kind album's `cloudkit.share` says (and gives
    /// it its folder once it has a name).
    pub(crate) async fn record_share(&self, lib: &Library, f: &ShareFacts) -> Result<()> {
        let (account, database) = (lib.account, lib.database);
        let key = lib.zone_name.clone();
        let zone_owner = lib.zone_owner.clone();
        let f = f.clone();
        let now = icv_catalog::time::now_ms();
        self.inner
            .db(move |c| {
                let folders = folder_choices(
                    f.name.as_deref(),
                    f.owner_name.as_deref(),
                    f.created_ms,
                    &key,
                );
                c.writer()?.upsert_shared_album(
                    account,
                    &SharedAlbumFacts {
                        kind: LibraryKind::SharedCollection,
                        database,
                        key: &key,
                        zone_owner: zone_owner.as_deref(),
                        name: f.name.as_deref(),
                        owned: f.owned,
                        owner_id: f.owner_id.as_deref(),
                        owner_name: f.owner_name.as_deref(),
                        members: Some(&f.members),
                        allow_contributions: None,
                        public: None,
                        icloud_created_at: f.created_ms,
                        raw: f.raw.as_deref(),
                        folders: &folders,
                    },
                    now,
                )
            })
            .await?;
        Ok(())
    }

    async fn set_album_error(&self, library: LibraryId, code: Option<&'static str>) -> Result<()> {
        let now = icv_catalog::time::now_ms();
        self.inner
            .db(move |c| c.writer()?.set_shared_album_error(library, code, now))
            .await
    }

    async fn unshare(&self, library: LibraryId, run: SyncRunId) -> Result<bool> {
        let now = icv_catalog::time::now_ms();
        self.inner
            .db(move |c| c.writer()?.unshare_shared_album(library, Some(run), now))
            .await
    }

    /// Takes in the account's shared albums, after its libraries: the
    /// newer kind's zones (`collections`, found in the `listed`
    /// databases), then the older kind's albums. A problem with one album
    /// is recorded with it; only a stop of the run is returned.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn sync_shared_albums(
        &self,
        api: &Api,
        acct: &Account,
        settings: &AccountSettings,
        run: SyncRunId,
        mode: SyncMode,
        urls: &UrlCache,
        downloader: Option<&Arc<Downloader>>,
        changed: &HashMap<CkDatabase, Option<HashSet<String>>>,
        collections: &[(Library, ZoneId)],
        listed: &HashSet<CkDatabase>,
        report: &mut SharedAlbumsReport,
    ) -> Result<()> {
        let account = acct.id;
        let rows = self
            .inner
            .db(move |c| c.reader()?.shared_album_rows(account))
            .await?;
        for (lib, zone) in collections {
            report.albums += 1;
            let row = rows.iter().find(|r| r.library == lib.id);
            let mut walk = self.choose_walk(lib, acct, settings, mode, changed);
            // An album that failed, or still has no folder, is read again.
            if matches!(walk, Walk::Unchanged)
                && row.is_some_and(|r| r.error.is_some() || r.folder.is_none())
            {
                walk = Walk::Incremental(lib.sync_token.clone());
            }
            if matches!(walk, Walk::Unchanged) {
                report.unchanged += 1;
                continue;
            }
            match self
                .walk_library(
                    api, acct, settings, lib, zone, walk, run, urls, downloader, None,
                )
                .await
            {
                Ok(r) => {
                    add_stats(&mut report.apply, &r.apply);
                    report.listed += 1;
                    self.set_album_error(lib.id, None).await?;
                }
                Err(e) if stops_run(&e) => return Err(e),
                Err(e) => {
                    tracing::warn!(library = lib.id.get(), error = %e, "a shared album failed");
                    report.failed += 1;
                    self.set_album_error(lib.id, Some(SYNC_FAILED)).await?;
                }
            }
        }
        // Newer-kind albums whose database was listed without them.
        let present: HashSet<LibraryId> = collections.iter().map(|(l, _)| l.id).collect();
        for r in rows.iter().filter(|r| {
            r.kind == LibraryKind::SharedCollection
                && r.unshared_at.is_none()
                && listed.contains(&r.database)
                && !present.contains(&r.library)
        }) {
            if self.unshare(r.library, run).await? {
                report.unshared += 1;
            }
        }
        if api.shared.is_some() {
            self.sync_streams(api, settings, acct, run, urls, downloader, &rows, report)
                .await?;
        }
        Ok(())
    }

    /// The older kind: the album list, each album's names and members when
    /// it is new or changed, then the items of every album that changed
    /// (or still has files to download: their links last three hours and
    /// come only with a listing).
    #[allow(clippy::too_many_arguments)]
    async fn sync_streams(
        &self,
        api: &Api,
        settings: &AccountSettings,
        acct: &Account,
        run: SyncRunId,
        urls: &UrlCache,
        downloader: Option<&Arc<Downloader>>,
        rows: &[SharedAlbumRow],
        report: &mut SharedAlbumsReport,
    ) -> Result<()> {
        let account = acct.id;
        let list = match api.call_shared(|c| Box::pin(c.albums())).await {
            Ok(l) => l,
            Err(e) if stops_run(&e) => return Err(e),
            Err(e) => {
                tracing::warn!(error = %e, "cannot list the shared albums");
                report.list_failed = true;
                return Ok(());
            }
        };
        let stored: HashMap<&str, &SharedAlbumRow> = rows
            .iter()
            .filter(|r| r.kind == LibraryKind::SharedStream)
            .map(|r| (r.key.as_str(), r))
            .collect();
        // Names and members of the albums that are new or changed.
        let wanted: Vec<&SharedAlbum> = list
            .albums
            .iter()
            .filter(|a| {
                stored
                    .get(a.guid.as_str())
                    .is_none_or(|r| r.token != a.ctag || r.members.is_empty())
            })
            .collect();
        let mut views: HashMap<String, Value> = HashMap::new();
        for chunk in wanted.chunks(10) {
            let guids: Vec<String> = chunk.iter().map(|a| a.guid.clone()).collect();
            let r = api
                .call_shared(|c| {
                    let guids = guids.clone();
                    Box::pin(async move {
                        let refs: Vec<&str> = guids.iter().map(String::as_str).collect();
                        c.album_view_json(&refs).await
                    })
                })
                .await;
            match r {
                Ok(v) => {
                    for a in chunk {
                        if let Some(e) = album_view_entry(&v, &a.guid) {
                            views.insert(a.guid.clone(), e.clone());
                        }
                    }
                }
                Err(e) if stops_run(&e) => return Err(e),
                Err(e) => tracing::warn!(error = %e, "cannot read the shared albums' members"),
            }
        }
        let caller = list.caller_id.clone();
        let mut seen: HashSet<&str> = HashSet::new();
        for a in &list.albums {
            seen.insert(a.guid.as_str());
            report.albums += 1;
            let members = views
                .get(&a.guid)
                .map(|v| stream_members(v, caller.as_deref()));
            let owner = members
                .as_ref()
                .and_then(|m| m.iter().find(|m| m.owner).cloned());
            let mut raw = a.raw.clone();
            strip_share_secrets(&mut raw);
            let raw = raw.to_string();
            let album = a.clone();
            let now = icv_catalog::time::now_ms();
            let id = self
                .inner
                .db(move |c| {
                    let folders = folder_choices(
                        album.name.as_deref(),
                        owner.as_ref().and_then(|o| o.name.as_deref()),
                        album.created_ms,
                        &album.guid,
                    );
                    c.writer()?.upsert_shared_album(
                        account,
                        &SharedAlbumFacts {
                            kind: LibraryKind::SharedStream,
                            database: CkDatabase::Shared,
                            key: &album.guid,
                            zone_owner: None,
                            name: album.name.as_deref(),
                            owned: album.is_owned(),
                            owner_id: owner.as_ref().map(|o| o.id.as_str()),
                            owner_name: owner.as_ref().and_then(|o| o.name.as_deref()),
                            members: members.as_deref(),
                            allow_contributions: album.allow_contributions,
                            public: album.public,
                            icloud_created_at: album.created_ms,
                            raw: Some(&raw),
                            folders: &folders,
                        },
                        now,
                    )
                })
                .await?;
            let (lib, pending) = self
                .inner
                .db(move |c| {
                    let r = c.reader()?;
                    Ok((r.library(id)?, r.shared_album_pending(id)?))
                })
                .await?;
            let Some(lib) = lib else {
                continue;
            };
            let failed_before = stored
                .get(a.guid.as_str())
                .is_some_and(|r| r.error.is_some());
            if lib.sync_token.is_some()
                && lib.sync_token == a.ctag
                && pending == 0
                && !failed_before
            {
                report.unchanged += 1;
                continue;
            }
            match self
                .walk_stream(api, settings, &lib, a, run, urls, downloader)
                .await
            {
                Ok(stats) => {
                    add_stats(&mut report.apply, &stats);
                    report.listed += 1;
                    self.set_album_error(lib.id, None).await?;
                }
                Err(e) if stops_run(&e) => return Err(e),
                Err(e) => {
                    tracing::warn!(library = lib.id.get(), error = %e, "a shared album failed");
                    report.failed += 1;
                    self.set_album_error(lib.id, Some(SYNC_FAILED)).await?;
                }
            }
        }
        // Albums the complete list no longer has.
        for r in rows.iter().filter(|r| {
            r.kind == LibraryKind::SharedStream
                && r.unshared_at.is_none()
                && !seen.contains(r.key.as_str())
        }) {
            if self.unshare(r.library, run).await? {
                report.unshared += 1;
            }
        }
        Ok(())
    }

    /// Lists an older-kind album's items. What the listing did not return
    /// leaves iCloud only when it was complete: as many items as the album
    /// counted before and after, every asset with its master.
    #[allow(clippy::too_many_arguments)]
    async fn walk_stream(
        &self,
        api: &Api,
        settings: &AccountSettings,
        lib: &Library,
        album: &SharedAlbum,
        run: SyncRunId,
        urls: &UrlCache,
        downloader: Option<&Arc<Downloader>>,
    ) -> Result<ApplyStats> {
        let inner = &self.inner;
        let library = lib.id;
        let now = icv_catalog::time::now_ms();
        let generation = inner
            .db(move |c| c.writer()?.begin_enumeration(library, now))
            .await?;
        let before = album_count(api, album).await?;
        let mut cursor = AssetCursor::new(before);
        let mut received = 0u64;
        let mut unpaired = 0usize;
        let mut stats = ApplyStats::default();
        let mut links_until: Option<i64> = None;
        while let Some((start, end)) = cursor.next_range() {
            if api.cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            let a = album.clone();
            let page = api
                .call_shared(|c| {
                    let a = a.clone();
                    Box::pin(async move { c.assets(&a, start, end).await })
                })
                .await?;
            cursor.apply(&page);
            unpaired += page.unpaired;
            received += page.items.len() as u64;
            let mut changes = Vec::with_capacity(page.items.len() * 2);
            for item in &page.items {
                urls.add_record(&item.master);
                urls.add_record(&item.asset);
                let (asset, master) = stream_item(item, &settings.options.versions);
                changes.push(RecordChange::Master(Box::new(master)));
                changes.push(RecordChange::Asset(Box::new(asset)));
                // The links' own end, else three hours after the listing.
                let ends = item
                    .resources()
                    .iter()
                    .filter(|r| r.file.download_url.is_some())
                    .map(|r| {
                        r.file
                            .url_expires_at()
                            .unwrap_or(item.fetched_at + URL_LIFETIME_S)
                    })
                    .min();
                if let Some(end) = ends {
                    let until = (end - URL_MARGIN_S) * 1000;
                    links_until = Some(links_until.map_or(until, |u| u.min(until)));
                }
            }
            let now = icv_catalog::time::now_ms();
            let s = inner
                .db(move |c| {
                    let mut w = c.writer()?;
                    let s = w.apply_changes(
                        &ChangeBatch {
                            library,
                            changes: &changes,
                            sync_token: None,
                            run: Some(run),
                            extract_version: EXTRACT_VERSION,
                            enumeration: Some(generation),
                        },
                        now,
                    )?;
                    if links_until.is_some() {
                        w.set_shared_urls(library, links_until)?;
                    }
                    Ok(s)
                })
                .await?;
            add_stats(&mut stats, &s);
            if let Some(d) = downloader {
                d.wake.notify_one();
            }
        }
        let after = album_count(api, album).await?;
        if received == before && before == after && unpaired == 0 {
            let ctag = album.ctag.clone();
            let s = inner
                .db(move |c| {
                    c.writer()?.finish_enumeration(
                        library,
                        generation,
                        &EnumerationCoverage::all(),
                        ctag.as_deref(),
                        Some(run),
                        icv_catalog::time::now_ms(),
                    )
                })
                .await?;
            add_stats(&mut stats, &s);
        } else {
            tracing::info!(
                library = library.get(),
                before,
                after,
                received,
                unpaired,
                "a shared album changed while it was listed; it is listed again next time"
            );
        }
        if let Some(d) = downloader {
            d.wake.notify_one();
        }
        Ok(stats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_fall_back_to_the_owner_the_date_and_the_id() {
        let f = folder_choices(
            Some("Trip: day 1"),
            Some("Kim"),
            Some(1_700_000_000_000),
            "g-1",
        );
        let names: Vec<&str> = f.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names[0], "Trip_ day 1");
        assert_eq!(names[1], "Trip_ day 1 (Kim)");
        assert_eq!(names[2], "Trip_ day 1 (2023-11-14)");
        assert!(names[3].starts_with("Trip_ day 1 ("));
        assert_eq!(f[0].1, "trip_ day 1");
        assert!(folder_choices(None, None, None, "g").is_empty());
    }

    #[test]
    fn members_come_from_the_sharing_info() {
        let view = serde_json::json!({"sharinginfo": [
            {"personid": "aa", "fullname": "Kim Lee", "sharingtype": "owned"},
            {"personid": "bb", "firstname": "Sam", "sharingtype": "subscribed"},
            {"personid": "cc", "sharingtype": "unshared"},
        ]});
        let m = stream_members(&view, Some("bb"));
        assert_eq!(m.len(), 3);
        assert!(m[0].owner && m[0].accepted && !m[0].me);
        assert_eq!(m[1].name.as_deref(), Some("Sam"));
        assert!(m[1].me && m[1].accepted);
        assert!(!m[2].accepted);
    }
}
