//! iCloud's shared albums.
//!
//! Each shared album an account sees is a library of the account (kind
//! [`LibraryKind::SharedCollection`] or [`LibraryKind::SharedStream`]) with
//! a row in `shared_albums` for what the album says about itself, and a
//! row in `shared_album_items` per item for who added it and when. Their
//! items are assets like a library's, kept apart from the timeline, smart
//! albums, the account's figures and the events: the viewer's scope holds
//! them separately ([`crate::scope`]), API tokens never see them.
//!
//! Two accounts a viewer sees may have the same album (one owns it, the
//! other subscribes): each keeps its own copy, and the viewer sees one
//! card for both. Which copy opens: one still shared, then the owner's,
//! then the account linked first.
//!
//! The vault keeps an album and its items when iCloud no longer has them;
//! the album is then marked not shared now (until it is shared again).
//! With the account's "follow iCloud's deletions" on, they go to the
//! vault's trash instead, after a person confirms when many go at once
//! (always when a whole album goes).

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::audit::{self, Actor, AuditEntry};
use crate::db::{Reader, Writer};
use crate::error::{Error, Result};
use crate::ids::{AccountId, AssetId, LibraryId};
use crate::ingest::SharedItemFacts;
use crate::model::{CkDatabase, LibraryKind, parse_word};
use crate::query::{ThumbRef, thumbs_of};
use crate::scope::{Scope, ScopeSharedAlbum, Viewer};

/// The notification of a shared album whose deletions wait for a person.
pub const SHARED_ALBUM_HELD: &str = "shared_album.deletions_held";

/// A member of a shared album.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedMember {
    /// How Apple names them: a CloudKit user record name (the newer kind)
    /// or a person id (the older kind).
    pub id: String,
    pub name: Option<String>,
    #[serde(default)]
    pub owner: bool,
    /// Took the invitation (the owner always has).
    #[serde(default)]
    pub accepted: bool,
    /// The account itself.
    #[serde(default)]
    pub me: bool,
}

/// What the engine learned about a shared album from a listing.
#[derive(Debug, Clone)]
pub struct SharedAlbumFacts<'a> {
    pub kind: LibraryKind,
    /// The database of the newer kind's zone (the older kind: `Shared`).
    pub database: CkDatabase,
    /// The zone name or the album's guid: the same for every account.
    pub key: &'a str,
    pub zone_owner: Option<&'a str>,
    pub name: Option<&'a str>,
    pub owned: bool,
    pub owner_id: Option<&'a str>,
    pub owner_name: Option<&'a str>,
    /// `None` keeps what is stored.
    pub members: Option<&'a [SharedMember]>,
    pub allow_contributions: Option<bool>,
    pub public: Option<bool>,
    pub icloud_created_at: Option<i64>,
    /// The album's own record without keys and links; `None` keeps it.
    pub raw: Option<&'a str>,
    /// Folders to choose from when the album has none yet, in order: the
    /// folder and its key (folded as case-insensitive file systems
    /// compare). The first one no other album of the account uses is
    /// taken, once.
    pub folders: &'a [(String, String)],
}

/// A shared album as the engine syncs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedAlbumRow {
    pub library: LibraryId,
    pub account: AccountId,
    pub kind: LibraryKind,
    pub database: CkDatabase,
    pub key: String,
    pub zone_owner: Option<String>,
    pub name: Option<String>,
    pub owned: bool,
    /// The older kind: the album's ctag at the last complete listing. The
    /// newer kind: the zone's change token.
    pub token: Option<String>,
    pub folder: Option<String>,
    pub unshared_at: Option<i64>,
    pub held_at: Option<i64>,
    pub kept_at: Option<i64>,
    pub members: Vec<SharedMember>,
    /// Why its last sync failed (a code); `None` when it did not.
    pub error: Option<String>,
}

/// Following iCloud's deletions: what one album has to follow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowAlbum {
    pub library: LibraryId,
    /// Its items in the vault (not in the trash).
    pub items: i64,
    /// Those that left iCloud since following was turned on, not kept.
    pub due: i64,
    /// The whole album is no longer shared with the account (since
    /// following was turned on, and not kept).
    pub whole: bool,
    pub held_at: Option<i64>,
}

/// What deciding about a shared album that waited did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SharedHoldResolved {
    pub account: AccountId,
    /// It waited because the whole album was no longer shared.
    pub whole: bool,
    /// Items kept for good (when kept).
    pub kept: usize,
}

/// A shared album as the album list shows it: one card per album, for
/// every copy the viewer sees.
#[derive(Debug, Clone, PartialEq)]
pub struct SharedAlbumCard {
    /// The copy that opens.
    pub library: LibraryId,
    pub account: AccountId,
    pub kind: LibraryKind,
    /// Every copy the viewer sees, the one that opens first.
    pub copies: Vec<(LibraryId, AccountId)>,
    pub name: Option<String>,
    /// The opening copy's account owns the album.
    pub owned: bool,
    pub owner_name: Option<String>,
    /// No copy the viewer sees is shared now; since when (the latest).
    pub unshared_since: Option<i64>,
    /// Of the opening copy: items (not in the trash), of which videos.
    pub items: i64,
    pub videos: i64,
    pub last_added_at: Option<i64>,
    pub first_ms: Option<i64>,
    pub last_ms: Option<i64>,
    /// Its newest items, up to five.
    pub covers: Vec<(AssetId, Option<ThumbRef>)>,
    /// The files are reduced copies (the older kind).
    pub reduced: bool,
}

/// A batch of items added together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedBatch {
    /// Who added them (a member's id) and their name when known.
    pub contributor: Option<String>,
    pub contributor_name: Option<String>,
    /// The account itself added them.
    pub by_account: bool,
    /// When the batch was added (its newest item).
    pub added_at: Option<i64>,
    pub count: i64,
    /// `PageAt::After(start)` of the album's list (in the order items were
    /// added) begins with the batch.
    pub start: crate::query::Cursor,
}

/// One shared album as its page shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct SharedAlbumDetail {
    pub card: SharedAlbumCard,
    pub members: Vec<SharedMember>,
    pub allow_contributions: Option<bool>,
    pub public: Option<bool>,
    pub icloud_created_at: Option<i64>,
    /// Where its files are, from the account folder.
    pub folder: Option<String>,
    /// Newest first.
    pub batches: Vec<SharedBatch>,
}

/// What the viewer's information panel says about an item of a shared
/// album.
#[derive(Debug, Clone, PartialEq)]
pub struct SharedItemInfo {
    pub library: LibraryId,
    pub album_name: Option<String>,
    pub owned: bool,
    pub owner_name: Option<String>,
    pub contributor: Option<String>,
    pub contributor_name: Option<String>,
    pub by_account: bool,
    pub added_at: Option<i64>,
    /// Items added in the same batch (itself included).
    pub batch_count: i64,
    /// Its place in the album, from 1, and the album's size.
    pub index: Option<i64>,
    pub total: i64,
    pub reduced: bool,
    pub unshared_since: Option<i64>,
    /// Other accounts the viewer sees that have this item too.
    pub other_accounts: Vec<AccountId>,
    /// Its file in the shared-albums folder, from the account folder
    /// (`shared-albums/<album>/<file>`), when written.
    pub path: Option<String>,
}

/// An account's shared albums in figures (no names): for its settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedAlbumsFigures {
    pub albums: i64,
    pub owned: i64,
    pub subscribed: i64,
    pub unshared: i64,
    /// Items in the vault (not in the trash).
    pub items: i64,
    /// Bytes of their files in the shared-albums folder.
    pub bytes: i64,
    /// Albums the last run could not sync.
    pub failing: i64,
    /// Albums whose deletions wait for a person.
    pub held: Vec<HeldAlbum>,
}

/// A shared album whose deletions wait for a person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldAlbum {
    pub library: LibraryId,
    pub since: i64,
    pub items: i64,
    /// The whole album is no longer shared with the account.
    pub whole: bool,
}

pub(crate) fn put_item(
    conn: &Connection,
    library: LibraryId,
    asset: i64,
    f: &SharedItemFacts,
) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO shared_album_items (asset_id, library_id, contributor, batch, batch_at,
                                         position, likes)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (asset_id) DO UPDATE SET contributor = excluded.contributor,
             batch = excluded.batch, batch_at = excluded.batch_at,
             position = excluded.position, likes = excluded.likes",
    )?
    .execute(params![
        asset,
        library,
        f.contributor,
        f.batch,
        f.batch_at,
        f.position,
        f.likes
    ])?;
    Ok(())
}

fn parse_members(text: Option<&str>) -> Vec<SharedMember> {
    text.and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default()
}

/// The name of a member, by id.
fn member_name(members: &[SharedMember], id: Option<&str>) -> Option<String> {
    let id = id?;
    members
        .iter()
        .find(|m| m.id == id)
        .and_then(|m| m.name.clone())
}

fn is_me(members: &[SharedMember], id: Option<&str>) -> bool {
    id.is_some_and(|id| members.iter().any(|m| m.me && m.id == id))
}

/// For the search index: the album's name and the name of who added the
/// item, when the asset is in a shared album.
pub(crate) fn search_text(
    conn: &Connection,
    library: i64,
    asset: i64,
) -> Result<Option<(Option<String>, Option<String>)>> {
    let row: Option<(Option<String>, Option<String>)> = conn
        .prepare_cached("SELECT name, members FROM shared_albums WHERE library_id = ?1")?
        .query_row([library], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((name, members)) = row else {
        return Ok(None);
    };
    let contributor: Option<String> = conn
        .prepare_cached("SELECT contributor FROM shared_album_items WHERE asset_id = ?1")?
        .query_row([asset], |r| r.get(0))
        .optional()?
        .flatten();
    let members = parse_members(members.as_deref());
    Ok(Some((name, member_name(&members, contributor.as_deref()))))
}

const ROW_COLUMNS: &str = "s.library_id, s.account_id, l.kind, l.ck_database, s.album_key,
     l.zone_owner, s.name, s.owned, l.sync_token, s.folder, s.unshared_at, s.held_at,
     s.kept_at, s.members, s.error";

fn row_from(r: &rusqlite::Row<'_>) -> rusqlite::Result<SharedAlbumRow> {
    let kind: String = r.get(2)?;
    let db: String = r.get(3)?;
    let members: Option<String> = r.get(13)?;
    Ok(SharedAlbumRow {
        library: r.get(0)?,
        account: r.get(1)?,
        kind: parse_word(&kind, LibraryKind::parse)?,
        database: parse_word(&db, CkDatabase::parse)?,
        key: r.get(4)?,
        zone_owner: r.get(5)?,
        name: r.get(6)?,
        owned: r.get(7)?,
        token: r.get(8)?,
        folder: r.get(9)?,
        unshared_at: r.get(10)?,
        held_at: r.get(11)?,
        kept_at: r.get(12)?,
        members: parse_members(members.as_deref()),
        error: r.get(14)?,
    })
}

impl Writer<'_> {
    /// Records a shared album a listing found shared with the account (its
    /// library, made when new, and what it says about itself). An album
    /// that was not shared now is shared again: its marker goes, and so
    /// does a person's choice to keep it. Returns its library.
    pub fn upsert_shared_album(
        &mut self,
        account: AccountId,
        f: &SharedAlbumFacts<'_>,
        now: i64,
    ) -> Result<LibraryId> {
        if !f.kind.is_shared_album() {
            return Err(Error::Invalid("not a shared album".into()));
        }
        let tx = self.tx()?;
        let library: LibraryId = tx.query_row(
            "INSERT INTO libraries (account_id, ck_database, zone_name, zone_owner, kind,
                                    created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
             ON CONFLICT (account_id, ck_database, zone_name) DO UPDATE SET
                 zone_owner = coalesce(excluded.zone_owner, zone_owner),
                 kind = excluded.kind, removed_at = NULL, updated_at = excluded.updated_at
             RETURNING id",
            params![account, f.database, f.key, f.zone_owner, f.kind, now],
            |r| r.get(0),
        )?;
        let old: Option<(Option<String>, Option<String>, Option<String>)> = tx
            .query_row(
                "SELECT name, members, folder FROM shared_albums WHERE library_id = ?1",
                [library],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let members = f
            .members
            .map(serde_json::to_string)
            .transpose()?
            .or_else(|| old.as_ref().and_then(|o| o.1.clone()));
        tx.execute(
            "INSERT INTO shared_albums (library_id, account_id, album_key, name, owned, owner_id,
                 owner_name, members, allow_contributions, public, icloud_created_at, reduced,
                 seen_at, raw, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?13, ?13)
             ON CONFLICT (library_id) DO UPDATE SET
                 name = coalesce(excluded.name, name), owned = excluded.owned,
                 owner_id = coalesce(excluded.owner_id, owner_id),
                 owner_name = coalesce(excluded.owner_name, owner_name),
                 members = excluded.members,
                 allow_contributions = coalesce(excluded.allow_contributions,
                                                allow_contributions),
                 public = coalesce(excluded.public, public),
                 icloud_created_at = coalesce(excluded.icloud_created_at, icloud_created_at),
                 reduced = excluded.reduced,
                 unshared_at = NULL, kept_at = NULL,
                 held_at = CASE WHEN held_whole = 1 THEN NULL ELSE held_at END,
                 held_items = CASE WHEN held_whole = 1 THEN NULL ELSE held_items END,
                 held_whole = 0,
                 seen_at = excluded.seen_at, raw = coalesce(excluded.raw, raw),
                 updated_at = excluded.updated_at",
            params![
                library,
                account,
                f.key,
                f.name,
                f.owned,
                f.owner_id,
                f.owner_name,
                members,
                f.allow_contributions,
                f.public,
                f.icloud_created_at,
                f.kind == LibraryKind::SharedStream,
                now,
                f.raw
            ],
        )?;
        if old.as_ref().is_none_or(|o| o.2.is_none()) {
            for (folder, key) in f.folders {
                let used: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM shared_albums
                                    WHERE account_id = ?1 AND folder_key = ?2)",
                    params![account, key],
                    |r| r.get(0),
                )?;
                if !used {
                    tx.execute(
                        "UPDATE shared_albums SET folder = ?2, folder_key = ?3 WHERE library_id = ?1",
                        params![library, folder, key],
                    )?;
                    break;
                }
            }
        }
        // The search finds items by the album's name and who added them.
        let renamed = old.as_ref().is_some_and(|o| {
            (f.name.is_some() && o.0.as_deref() != f.name)
                || (f.members.is_some() && o.1.as_deref() != members.as_deref())
        });
        if renamed {
            let ids: Vec<i64> = tx
                .prepare_cached("SELECT id FROM assets WHERE library_id = ?1")?
                .query_map([library], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for id in ids {
                crate::fts::reindex_asset(&tx, id)?;
            }
        }
        tx.commit()?;
        Ok(library)
    }

    /// The older kind: until when the download links of the album's last
    /// listing work (`None`: they do not; its files wait for the next
    /// listing).
    pub fn set_shared_urls(&mut self, library: LibraryId, until: Option<i64>) -> Result<()> {
        self.conn().execute(
            "UPDATE shared_albums SET urls_until = ?2 WHERE library_id = ?1",
            params![library, until],
        )?;
        Ok(())
    }

    /// Records why the last run could not sync a shared album (`None`: it
    /// could).
    pub fn set_shared_album_error(
        &mut self,
        library: LibraryId,
        code: Option<&str>,
        now: i64,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE shared_albums SET error = ?2,
                 error_at = CASE WHEN ?2 IS NULL THEN NULL ELSE ?3 END
             WHERE library_id = ?1",
            params![library, code, now],
        )?;
        Ok(())
    }

    /// Following iCloud's deletions: marks a shared album as waiting for a
    /// person to confirm, and notifies the owner and the administrators
    /// (the album's name is not in the notification: an administrator who
    /// does not see the account must not learn it). Returns `false` when it
    /// was already waiting.
    pub fn hold_shared_album(
        &mut self,
        library: LibraryId,
        items: i64,
        whole: bool,
        now: i64,
    ) -> Result<bool> {
        let tx = self.tx()?;
        let account: Option<AccountId> = tx
            .query_row(
                "UPDATE shared_albums SET held_at = ?2, held_items = ?3, held_whole = ?4,
                     updated_at = ?2
                 WHERE library_id = ?1 AND held_at IS NULL RETURNING account_id",
                params![library, now, items, whole],
                |r| r.get(0),
            )
            .optional()?;
        let Some(account) = account else {
            return Ok(false);
        };
        crate::notifications::notify_account(
            &tx,
            account,
            SHARED_ALBUM_HELD,
            "warning",
            &json!({
                "account": account,
                "shared_album": library,
                "items": items,
                "whole": whole,
            }),
            now,
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Ends a shared album's wait. With `keep`, what waited stays for good
    /// (the whole album until it is shared again; items until they are
    /// back in iCloud and leave it again); otherwise it may go (the engine
    /// moves it to the trash). The account's owner or an administrator;
    /// audited. Returns the items kept.
    pub fn resolve_shared_hold(
        &mut self,
        actor: &Actor,
        library: LibraryId,
        keep: bool,
        now: i64,
    ) -> Result<SharedHoldResolved> {
        let tx = self.tx()?;
        let row: Option<(AccountId, Option<i64>, bool)> = tx
            .query_row(
                "SELECT account_id, held_at, held_whole FROM shared_albums WHERE library_id = ?1",
                [library],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((account, held_at, whole)) = row else {
            return Err(Error::NotFound("shared album"));
        };
        crate::accounts::require_admin_or_owner(&tx, actor, account)?;
        if held_at.is_none() {
            return Err(Error::Conflict("nothing waits for a confirmation".into()));
        }
        let kept = if keep {
            if whole {
                tx.execute(
                    "UPDATE shared_albums SET kept_at = ?2 WHERE library_id = ?1",
                    params![library, now],
                )?;
            }
            tx.execute(
                "UPDATE assets SET mirror_keep = 1, updated_at = ?2
                 WHERE library_id = ?1 AND area <> 2 AND mirror_keep = 0
                   AND (icloud_state <> 0 OR ?3)",
                params![library, now, whole],
            )?
        } else {
            0
        };
        tx.execute(
            "UPDATE shared_albums SET held_at = NULL, held_items = NULL, held_whole = 0,
                 updated_at = ?2
             WHERE library_id = ?1",
            params![library, now],
        )?;
        audit::record(
            &tx,
            actor,
            &AuditEntry::new(if keep {
                "deletions.dismiss"
            } else {
                "deletions.confirm"
            })
            .target("account", account.get())
            .account(account)
            .detail(json!({
                "what": "shared_album",
                "shared_album": library,
                "kept": kept,
                "whole": whole
            })),
            now,
        )?;
        tx.commit()?;
        Ok(SharedHoldResolved {
            account,
            whole,
            kept,
        })
    }

    /// Following iCloud's deletions: items of a shared album due for the
    /// trash, in id order after `after`: those that left iCloud since
    /// `since` (or all of them when the whole album went), not in the
    /// trash and not kept.
    pub fn shared_follow_due(
        &mut self,
        library: LibraryId,
        since: i64,
        whole: bool,
        after: Option<AssetId>,
        limit: usize,
    ) -> Result<Vec<AssetId>> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT id FROM assets WHERE library_id = ?1 AND area <> 2 AND mirror_keep = 0
                   AND (?3 OR (icloud_state <> 0 AND left_icloud_at >= ?2)) AND id > ?4
                 ORDER BY id LIMIT ?5",
            )?
            .query_map(
                params![
                    library,
                    since,
                    whole,
                    after.map_or(0, AssetId::get),
                    crate::audit::limit(limit)
                ],
                |r| r.get(0),
            )?
            .collect::<rusqlite::Result<_>>()?)
    }
}

impl Reader<'_> {
    /// An account's shared albums, for the engine.
    pub fn shared_album_rows(&self, account: AccountId) -> Result<Vec<SharedAlbumRow>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {ROW_COLUMNS} FROM shared_albums s JOIN libraries l ON l.id = s.library_id
                 WHERE s.account_id = ?1 ORDER BY s.library_id"
            ))?;
            Ok(stmt
                .query_map([account], row_from)?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Files of a shared album still to download (or being downloaded).
    pub fn shared_album_pending(&self, library: LibraryId) -> Result<i64> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(
                "SELECT count(*) FROM asset_files WHERE library_id = ?1
                   AND state IN ('pending', 'downloading')",
            )?
            .query_row([library], |r| r.get(0))?)
        })
    }

    /// Following iCloud's deletions (turned on at `since`): what each of
    /// an account's shared albums has to follow. Albums with nothing to
    /// follow are left out.
    pub fn shared_follow_plan(&self, account: AccountId, since: i64) -> Result<Vec<FollowAlbum>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT s.library_id, s.held_at,
                        s.unshared_at IS NOT NULL AND s.unshared_at >= ?2 AND s.kept_at IS NULL,
                        (SELECT count(*) FROM assets a WHERE a.library_id = s.library_id
                           AND a.area <> 2),
                        (SELECT count(*) FROM assets a WHERE a.library_id = s.library_id
                           AND a.area <> 2 AND a.mirror_keep = 0 AND a.icloud_state <> 0
                           AND a.left_icloud_at >= ?2)
                 FROM shared_albums s WHERE s.account_id = ?1 ORDER BY s.library_id",
            )?;
            let rows: Vec<(LibraryId, Option<i64>, bool, i64, i64)> = stmt
                .query_map(params![account, since], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows
                .into_iter()
                .filter_map(|(library, held_at, whole, items, due)| {
                    let due = if whole {
                        // Every item not kept goes with the album.
                        items
                    } else {
                        due
                    };
                    (due > 0 || held_at.is_some()).then_some(FollowAlbum {
                        library,
                        items,
                        due,
                        whole,
                        held_at,
                    })
                })
                .collect())
        })
    }

    /// An account's shared albums in figures, without names (for its
    /// settings, also for administrators who do not see the account).
    pub fn shared_albums_figures(&self, account: AccountId) -> Result<SharedAlbumsFigures> {
        self.snapshot(|c| {
            let (albums, owned, unshared, failing): (i64, i64, i64, i64) = c.query_row(
                "SELECT count(*), coalesce(sum(owned), 0),
                        coalesce(sum(unshared_at IS NOT NULL), 0),
                        coalesce(sum(error IS NOT NULL), 0)
                 FROM shared_albums WHERE account_id = ?1",
                [account],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
            let items: i64 = c.query_row(
                "SELECT count(*) FROM assets a JOIN shared_albums s ON s.library_id = a.library_id
                 WHERE s.account_id = ?1 AND a.area <> 2",
                [account],
                |r| r.get(0),
            )?;
            let bytes: i64 = c.query_row(
                "SELECT coalesce(sum(local_size), 0) FROM asset_files
                 WHERE account_id = ?1 AND destination = 'shared_albums'
                   AND local_path IS NOT NULL",
                [account],
                |r| r.get(0),
            )?;
            let mut stmt = c.prepare_cached(
                "SELECT library_id, held_at, coalesce(held_items, 0), held_whole
                 FROM shared_albums WHERE account_id = ?1 AND held_at IS NOT NULL
                 ORDER BY held_at, library_id",
            )?;
            let held = stmt
                .query_map([account], |r| {
                    Ok(HeldAlbum {
                        library: r.get(0)?,
                        since: r.get(1)?,
                        items: r.get(2)?,
                        whole: r.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            Ok(SharedAlbumsFigures {
                albums,
                owned,
                subscribed: albums - owned,
                unshared,
                items,
                bytes,
                failing,
                held,
            })
        })
    }

    /// A shared album's items in the vault (not in the trash), whoever
    /// asks: for removing the album from the vault.
    pub fn shared_album_items_kept(&self, library: LibraryId) -> Result<Vec<AssetId>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(
                "SELECT id FROM assets WHERE library_id = ?1 AND area <> 2 ORDER BY id",
            )?
            .query_map([library], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// The account of a shared album (whoever asks: for permission checks
    /// that follow the account).
    pub fn shared_album_account(&self, library: LibraryId) -> Result<Option<AccountId>> {
        self.snapshot(|c| {
            Ok(
                c.prepare_cached("SELECT account_id FROM shared_albums WHERE library_id = ?1")?
                    .query_row([library], |r| r.get(0))
                    .optional()?,
            )
        })
    }

    /// The shared albums the viewer sees (of these accounts), one card per
    /// album, the most recently added to first.
    pub fn shared_album_cards(
        &self,
        viewer: &Viewer,
        accounts: Option<&[AccountId]>,
    ) -> Result<Vec<SharedAlbumCard>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            let mut out = Vec::new();
            for chosen in scope.shared_album_choice(accounts) {
                out.push(card(c, scope, chosen, accounts)?);
            }
            out.sort_by(|a, b| {
                b.last_added_at
                    .cmp(&a.last_added_at)
                    .then(a.library.cmp(&b.library))
            });
            Ok(out)
        })
    }

    /// One shared album the viewer sees (any copy's id): `None` when it does
    /// not see it.
    pub fn shared_album_detail(
        &self,
        viewer: &Viewer,
        library: LibraryId,
    ) -> Result<Option<SharedAlbumDetail>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            let Some(copy) = scope.shared_album(library) else {
                return Ok(None);
            };
            // The copy asked for is shown, and it comes first.
            let mut card = card(c, scope, copy, None)?;
            card.copies.sort_by_key(|(l, _)| *l != library);
            let row: (
                Option<String>,
                Option<bool>,
                Option<bool>,
                Option<i64>,
                Option<String>,
            ) = c.query_row(
                "SELECT members, allow_contributions, public, icloud_created_at, folder
                     FROM shared_albums WHERE library_id = ?1",
                [library],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
            let members = parse_members(row.0.as_deref());
            let batches = batches(c, library, &members)?;
            Ok(Some(SharedAlbumDetail {
                card,
                members,
                allow_contributions: row.1,
                public: row.2,
                icloud_created_at: row.3,
                folder: row
                    .4
                    .map(|f| format!("{}/{f}", crate::accounts::SHARED_ALBUMS_SUBFOLDER)),
                batches,
            }))
        })
    }

    /// What the viewer's information panel says about an item of a shared
    /// album; `None` when the item is not one (or not visible).
    pub fn shared_item_info(
        &self,
        viewer: &Viewer,
        asset: AssetId,
    ) -> Result<Option<SharedItemInfo>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            let Some(v) = crate::query::visible_asset(c, scope, asset)? else {
                return Ok(None);
            };
            let Some(copy) = scope.shared_album(v.library) else {
                return Ok(None);
            };
            let row: Option<(
                Option<String>,
                bool,
                Option<String>,
                Option<String>,
                bool,
                Option<i64>,
                Option<String>,
            )> = c
                .query_row(
                    "SELECT name, owned, owner_name, members, reduced, unshared_at, folder
                     FROM shared_albums WHERE library_id = ?1",
                    [v.library],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                            r.get(6)?,
                        ))
                    },
                )
                .optional()?;
            let Some((name, owned, owner_name, members, reduced, unshared_at, _folder)) = row
            else {
                return Ok(None);
            };
            let members = parse_members(members.as_deref());
            let (record, contributor, batch, added, key): (
                String,
                Option<String>,
                Option<String>,
                Option<i64>,
                i64,
            ) = c.query_row(
                "SELECT a.record_name, i.contributor, i.batch, a.added_at, coalesce(a.added_at, a.sort_key)
                 FROM assets a LEFT JOIN shared_album_items i ON i.asset_id = a.id
                 WHERE a.id = ?1",
                [asset],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
            let batch_count: i64 = match &batch {
                Some(b) => c.query_row(
                    "SELECT count(*) FROM shared_album_items i JOIN assets a ON a.id = i.asset_id
                     WHERE i.library_id = ?1 AND i.batch = ?2 AND a.area = 0",
                    params![v.library, b],
                    |r| r.get(0),
                )?,
                None => 1,
            };
            let (total, before): (i64, i64) = c.query_row(
                "SELECT count(*),
                        coalesce(sum(coalesce(added_at, sort_key) > ?2
                                     OR (coalesce(added_at, sort_key) = ?2 AND id > ?3)), 0)
                 FROM assets WHERE library_id = ?1 AND area = 0",
                params![v.library, key, asset],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            // The same item in the other copies the viewer sees.
            let mut other_accounts = Vec::new();
            for other in scope.copies_of(&copy.key, None) {
                if other.library == v.library {
                    continue;
                }
                let has: bool = c
                    .prepare_cached(
                        "SELECT EXISTS (SELECT 1 FROM assets WHERE library_id = ?1
                                        AND record_name = ?2)",
                    )?
                    .query_row(params![other.library, record], |r| r.get(0))?;
                if has && !other_accounts.contains(&other.account) {
                    other_accounts.push(other.account);
                }
            }
            let path: Option<String> = c
                .prepare_cached(
                    "SELECT f.local_path FROM asset_files f
                     LEFT JOIN assets a ON a.id = ?1
                     LEFT JOIN masters m ON m.library_id = a.library_id
                                        AND m.record_name = a.master_record
                     WHERE (f.asset_id = ?1 OR f.master_id = m.id)
                       AND f.destination = 'shared_albums' AND f.kind = 'original'
                       AND f.local_path IS NOT NULL
                     LIMIT 1",
                )?
                .query_row([asset], |r| r.get(0))
                .optional()?;
            Ok(Some(SharedItemInfo {
                library: v.library,
                album_name: name,
                owned,
                owner_name,
                contributor_name: member_name(&members, contributor.as_deref()),
                by_account: is_me(&members, contributor.as_deref()),
                contributor,
                added_at: added,
                batch_count,
                index: Some(before + 1),
                total,
                reduced,
                unshared_since: unshared_at,
                other_accounts,
                path: path.map(|p| format!("{}/{p}", crate::accounts::SHARED_ALBUMS_SUBFOLDER)),
            }))
        })
    }
}

/// The card of one album, from the copy that opens.
fn card(
    c: &Connection,
    scope: &Scope,
    chosen: &ScopeSharedAlbum,
    accounts: Option<&[AccountId]>,
) -> Result<SharedAlbumCard> {
    let copies = scope.copies_of(&chosen.key, accounts);
    let unshared_since = if copies.iter().any(|s| s.shared_now) {
        None
    } else {
        let mut latest = None;
        for s in &copies {
            let at: Option<i64> = c
                .prepare_cached("SELECT unshared_at FROM shared_albums WHERE library_id = ?1")?
                .query_row([s.library], |r| r.get(0))?;
            latest = latest.max(at);
        }
        latest
    };
    let base = SharedAlbumCard {
        library: chosen.library,
        account: chosen.account,
        kind: LibraryKind::SharedStream,
        copies: copies.iter().map(|s| (s.library, s.account)).collect(),
        name: None,
        owned: chosen.owned,
        owner_name: None,
        unshared_since,
        items: 0,
        videos: 0,
        last_added_at: None,
        first_ms: None,
        last_ms: None,
        covers: Vec::new(),
        reduced: false,
    };
    card_of_copy(c, chosen, base)
}

/// Fills a card with what one copy holds.
fn card_of_copy(
    c: &Connection,
    copy: &ScopeSharedAlbum,
    base: SharedAlbumCard,
) -> Result<SharedAlbumCard> {
    let library = copy.library;
    let (name, owner_name, reduced, kind): (Option<String>, Option<String>, bool, String) = c
        .prepare_cached(
            "SELECT s.name, s.owner_name, s.reduced, l.kind FROM shared_albums s
             JOIN libraries l ON l.id = s.library_id WHERE s.library_id = ?1",
        )?
        .query_row([library], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
    let (items, videos, last_added, first, last): (
        i64,
        i64,
        Option<i64>,
        Option<i64>,
        Option<i64>,
    ) = c
        .prepare_cached(
            "SELECT count(*), coalesce(sum(media_kind = 2), 0),
                    max(coalesce(added_at, sort_key)), min(sort_key), max(sort_key)
             FROM assets WHERE library_id = ?1 AND area = 0",
        )?
        .query_row([library], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?;
    let newest: Vec<AssetId> = c
        .prepare_cached(
            "SELECT id FROM assets WHERE library_id = ?1 AND area = 0
             ORDER BY coalesce(added_at, sort_key) DESC, id DESC LIMIT 5",
        )?
        .query_map([library], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let thumbs = thumbs_of(c, &newest)?;
    Ok(SharedAlbumCard {
        library,
        account: copy.account,
        kind: parse_word(&kind, LibraryKind::parse)?,
        name,
        owned: copy.owned,
        owner_name,
        items,
        videos,
        last_added_at: last_added,
        first_ms: if items > 0 { first } else { None },
        last_ms: if items > 0 { last } else { None },
        covers: newest
            .into_iter()
            .map(|a| (a, thumbs.get(&a).cloned()))
            .collect(),
        reduced,
        ..base
    })
}

/// The batches of an album: items added together (by one person, at one
/// time), newest first.
fn batches(
    c: &Connection,
    library: LibraryId,
    members: &[SharedMember],
) -> Result<Vec<SharedBatch>> {
    let mut stmt = c.prepare_cached(
        "SELECT a.id, coalesce(a.added_at, a.sort_key), i.contributor, i.batch
         FROM assets a LEFT JOIN shared_album_items i ON i.asset_id = a.id
         WHERE a.library_id = ?1 AND a.area = 0
         ORDER BY coalesce(a.added_at, a.sort_key) DESC, a.id DESC",
    )?;
    let rows: Vec<(i64, i64, Option<String>, Option<String>)> = stmt
        .query_map([library], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut out: Vec<SharedBatch> = Vec::new();
    let mut index: HashMap<(Option<String>, String), usize> = HashMap::new();
    for (id, key, contributor, batch) in rows {
        // Items without a batch of their own: one per person and day.
        let group = batch.unwrap_or_else(|| format!("day:{}", crate::time::Day::of_local_ms(key)));
        let k = (contributor.clone(), group);
        if let Some(&i) = index.get(&k) {
            out[i].count += 1;
            continue;
        }
        index.insert(k, out.len());
        out.push(SharedBatch {
            contributor_name: member_name(members, contributor.as_deref()),
            by_account: is_me(members, contributor.as_deref()),
            contributor,
            added_at: Some(key),
            count: 1,
            start: crate::query::Cursor {
                key,
                id: id.saturating_add(1),
            },
        });
    }
    Ok(out)
}

/// Removes from a share's or an album entry's JSON what must not be
/// stored: keys, sharing links, contact details.
pub fn strip_share_secrets(v: &mut Value) {
    const SECRET: &[&str] = &[
        "protectionInfo",
        "invitedPCS",
        "selfAddedPCS",
        "invitedKeysToRemove",
        "oneTimeStableUrlInfo",
        "stableUrl",
        "shortGUID",
        "shortTokenHash",
        "pcs",
        "publicPCS",
        "zoneishPCS",
        "routingKey",
        "encryptedPublicSharingKey",
        "publicSharingIdentity",
        "lookupInfo",
        "emailAddress",
        "phoneNumber",
        "publicurl",
        "albumlocation",
        "ownerdsid",
        "downloadURL",
        "wrappingKey",
        "referenceSignature",
        "url",
        "email",
        "invitationguid",
    ];
    match v {
        Value::Object(map) => {
            map.retain(|k, _| !SECRET.contains(&k.as_str()));
            for x in map.values_mut() {
                strip_share_secrets(x);
            }
        }
        Value::Array(a) => {
            for x in a {
                strip_share_secrets(x);
            }
        }
        _ => {}
    }
}
