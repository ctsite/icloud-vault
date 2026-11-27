//! What the backup of iCloud Drive assumes about Apple's side without
//! having seen it yet on a real account. Each assumption is a switch or a
//! small function here, so the next look at a real account changes this
//! file rather than the engine.
//!
//! Seen (on a real account): the drive's CloudKit container holds a zone
//! per app library and one for the user's own drive; `directory`,
//! `documentStructure` and `documentContent` records; deletions keep their
//! record type; download URLs work without cookies and with ranges; an
//! empty file's URL answers HTTP 400; `drivews` lists the top level (app
//! folders as `APP_LIBRARY`) and Recently Deleted (`TRASH_ROOT`).
//!
//! Recently Deleted (seen): moving an item there does not delete its
//! records. Its `documentStructure` (or `directory`) record changes:
//! `parent` points to the zone's hidden `.Trash` folder (in an app's zone a
//! folder inside `documents`), and `restoreParent` and `restorePath` say
//! where it was; its content record stays. `drivews` lists it in
//! `TRASH_ROOT` under its own id with `dateExpiration` (deleted + 30 days).
//! The catalog keeps such an item where it was and marks it as in iCloud's
//! Recently Deleted; the `documents` folder's counts include `.Trash`.
//!
//! To be checked:
//! * **Renames and moves within a zone keep the document id** (only the
//!   `documentStructure` record changes). The engine relies on it to
//!   rename on disk instead of downloading again.
//! * **A move to another app's folder** gives the file a new id in the
//!   other zone (the old one is deleted there). [`ADOPT_MOVED_CONTENT`]
//!   lets the new item take over the old one's file when name, size and
//!   checksum agree, so it is renamed on disk, not downloaded again.
//! * **Putting back from Recently Deleted**: assumed to change the
//!   structure record again, to the folder it came from (not seen yet).
//! * **A folder moved to Recently Deleted**: assumed to change its own
//!   record only; what is inside is taken to be there with it (its state
//!   is inherited in the layout).
//! * **Folder tags** change with what is below them (`countMetrics` are
//!   recursive). Not relied on: walks never skip folders by tag.
//! * **Packages** (folders the Finder shows as one file) are not modelled:
//!   their records are taken as they come (a `.numbers` was a single file).
//! * **Shared folders** live in the shared database or another owner's
//!   zone: not read yet (only the private database's zones are).
//! * **Paging of `drivews` listings** was not seen (small folders only).

use icv_catalog::{CLOUD_DOCS_ZONE, DeletedRecord, DriveChange};
use icv_icloud::drive::{DriveRecord, RecordKind};
use icv_icloud::photos::Record;

/// Let a new file take over the downloaded content of one that just left
/// iCloud with the same name, size and checksum (a move to another app's
/// folder).
pub const ADOPT_MOVED_CONTENT: bool = true;

/// Read `drivews`'s Recently Deleted on each sync for when iCloud empties
/// each item from it (`dateExpiration`). Which items are there comes from
/// CloudKit.
pub const TRASH_EXPIRY_FROM_DRIVEWS: bool = true;

/// The zones of the private database the backup reads: the user's drive
/// and the app libraries the folder service shows at the top level. The
/// shared database (folders others share) is not read yet.
pub fn reads_zone(zone_name: &str, shown_at_top: bool) -> bool {
    zone_name == CLOUD_DOCS_ZONE || shown_at_top
}

/// A record as the catalog takes it in; `None` for records of other kinds.
pub fn change_of(record: &Record) -> Option<DriveChange> {
    let r = DriveRecord::parse(record)?;
    let ms = |s: Option<i64>| s.map(|s| s.saturating_mul(1000));
    if r.deleted {
        return Some(DriveChange::Deleted {
            doc: r.doc,
            record: match r.kind {
                RecordKind::Directory => DeletedRecord::Folder,
                RecordKind::Structure => DeletedRecord::Structure,
                RecordKind::Content => DeletedRecord::Content,
            },
        });
    }
    let size = |a: &Option<icv_icloud::drive::Asset>| {
        a.as_ref()
            .and_then(|a| a.size)
            .and_then(|s| i64::try_from(s).ok())
    };
    Some(match r.kind {
        RecordKind::Directory => DriveChange::Folder {
            parent: r.parent.clone(),
            restore_parent: r.restore_parent.clone(),
            name: r.name.clone(),
            birth_ms: ms(r.birth_time),
            tag: r.change_tag.clone(),
            count_bytes: r.total_bytes(),
            count_files: r.total_files(),
            doc: r.doc,
        },
        RecordKind::Structure => DriveChange::Structure {
            parent: r.parent.clone(),
            restore_parent: r.restore_parent.clone(),
            name: r.name.clone(),
            extension: r.extension.clone(),
            birth_ms: ms(r.birth_time),
            mtime_ms: ms(r.modified_time),
            opened_ms: ms(r.last_opened),
            tag: r.change_tag.clone(),
            doc: r.doc,
        },
        RecordKind::Content => DriveChange::Content {
            size: r
                .size
                .and_then(|s| i64::try_from(s).ok())
                .or_else(|| size(&r.content)),
            mtime_ms: ms(r.modified_time),
            checksum: r.content.as_ref().and_then(|a| a.checksum.clone()),
            thumb_checksum: r.thumbnail.as_ref().and_then(|a| a.checksum.clone()),
            thumb_size: size(&r.thumbnail),
            extension: r.extension.clone(),
            tag: r.change_tag.clone(),
            doc: r.doc,
        },
    })
}

/// The document ids `drivews` gives for an item of Recently Deleted: its
/// zone and document id, from its own id (`FILE::<zone>::<doc>`) or its
/// fields.
pub fn recently_deleted_doc(item: &icv_icloud::drive::DriveItem) -> Option<(String, String)> {
    Some((item.zone_name()?, item.document_id()?))
}

/// When a CloudKit download URL stops working: its `e` parameter (Unix
/// seconds).
pub fn url_expiry(url: &str) -> Option<i64> {
    let query = url.split_once('?')?.1;
    query
        .split('&')
        .find_map(|p| p.strip_prefix("e="))
        .and_then(|v| v.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_expiry_reads_e() {
        assert_eq!(
            url_expiry("https://h.example.invalid/a/${f}?o=x&e=1700000900"),
            Some(1_700_000_900)
        );
        assert_eq!(url_expiry("https://h.example.invalid/a"), None);
    }
}
