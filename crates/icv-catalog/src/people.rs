//! People in photos, from iCloud: the faces iCloud's devices found and the
//! user confirmed or named on them, the people (merged ones followed to the
//! person they became), and their face crops as avatars.
//!
//! The website does not recognise faces itself: everything here comes from
//! the account's own library. People belong to a library, so whoever may
//! see the library sees its people and their names, and nobody else.
//!
//! A person's name is the full name, else the display name; people without
//! either are kept but never shown, suggested or searched by name. A person
//! merged into another (`merge_target`) stands for that one (`canonical`).

use std::collections::{BTreeSet, HashMap};

use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::db::{Reader, Writer};
use crate::error::Result;
use crate::ids::{AccountId, AssetId, LibraryId, PersonId};
use crate::ingest::{AssetRecord, Ctx, RawRecord, RecordChange};
use crate::query::shown_size;
use crate::scope::{Narrowing, Scope, Viewer};
use crate::sql::placeholders;

/// Where a face is on a picture as shown, from its top-left corner, in
/// fractions of its width and height.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FaceBox {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A named person in a photo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PersonInPhoto {
    /// The person (the one a merged person became).
    pub person: PersonId,
    /// The full name, else the display name.
    pub name: String,
    /// Their face on the picture as shown; `None` when it has no position,
    /// or the faces were found on another version of the picture (before an
    /// edit, say).
    pub face: Option<FaceBox>,
    /// The version of their avatar, when there is one.
    pub avatar: Option<String>,
}

/// A named person of a library, with how many photos show them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonSummary {
    pub id: PersonId,
    pub account: AccountId,
    pub library: LibraryId,
    /// The full name, else the display name.
    pub name: String,
    pub full_name: Option<String>,
    pub display_name: Option<String>,
    /// Items of the library area showing them.
    pub count: i64,
    /// The version of their avatar, when there is one.
    pub avatar: Option<String>,
}

/// A person's avatar in the cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarFile {
    /// Relative to the cache root.
    pub path: String,
    pub version: String,
    pub size: Option<i64>,
}

/// A face crop whose image is to be fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CropTask {
    pub id: i64,
    pub library: LibraryId,
    pub record_name: String,
    pub size: Option<i64>,
    pub checksum: Option<String>,
    pub attempts: i64,
}

/// What one step of reading the kept records again did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reread {
    /// Records read in this step.
    pub records: u64,
    /// Items whose faces changed.
    pub assets: u64,
    /// More remains to read (in this library or another).
    pub more: bool,
    /// Accounts whose items changed.
    pub accounts: Vec<AccountId>,
}

/// How many records a step of [`Writer::reread_records`] reads.
pub const REREAD_BATCH: usize = 500;

/// Attempts at a crop's image before giving up on it until it changes.
const CROP_ATTEMPTS: i64 = 5;

/// A name, or nothing for an empty one.
fn named(s: Option<String>) -> Option<String> {
    s.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty())
}

/// The name shown: the full name, else the display name.
fn shown_name(full: Option<String>, display: Option<String>) -> Option<String> {
    named(full).or_else(|| named(display))
}

fn json_list(items: &[String]) -> Option<String> {
    (!items.is_empty()).then(|| serde_json::to_string(items).unwrap_or_default())
}

/// Writes the faces of an asset and which version of it they belong to.
pub(crate) fn write_faces(
    conn: &Connection,
    library: LibraryId,
    asset: i64,
    a: &AssetRecord,
) -> Result<bool> {
    conn.prepare_cached(
        "UPDATE assets SET faces_version = ?2, faces_fingerprint = ?3, adjustments_fingerprint = ?4
         WHERE id = ?1",
    )?
    .execute(params![
        asset,
        a.faces_version,
        a.faces_fingerprint,
        a.adjustments_fingerprint
    ])?;
    let removed = conn
        .prepare_cached("DELETE FROM asset_faces WHERE asset_id = ?1")?
        .execute([asset])?;
    let mut insert = conn.prepare_cached(
        "INSERT INTO asset_faces (asset_id, library_id, position, person_record, center_x,
             center_y, size, state, rejected, name_source, detection_type, body, pet)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
    )?;
    for (n, f) in a.faces.iter().enumerate() {
        insert.execute(params![
            asset,
            library,
            i64::try_from(n).unwrap_or(i64::MAX),
            f.person_record,
            f.center_x,
            f.center_y,
            f.size,
            f.state,
            json_list(&f.rejected),
            f.name_source,
            f.detection_type,
            f.body
                .map(|b| serde_json::to_string(&b).unwrap_or_default()),
            f.pet,
        ])?;
    }
    Ok(removed > 0 || !a.faces.is_empty())
}

/// After people were written or removed: follows every merge again, and
/// returns the assets whose names in the search may have changed (those
/// showing the people touched, the people merged into them, and the people
/// whose merge now leads elsewhere).
pub(crate) fn settle(
    conn: &Connection,
    library: LibraryId,
    touched: &BTreeSet<String>,
) -> Result<Vec<i64>> {
    let rows: Vec<(String, Option<String>, Option<String>)> = conn
        .prepare_cached(
            "SELECT record_name, merge_target, canonical FROM people WHERE library_id = ?1",
        )?
        .query_map([library], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let targets: HashMap<&str, Option<&str>> = rows
        .iter()
        .map(|(name, target, _)| (name.as_str(), target.as_deref()))
        .collect();
    let resolve = |start: &str| -> String {
        let mut at = start;
        // A merge leads to a person kept here; a loop or a long chain stops.
        for _ in 0..32 {
            match targets.get(at).copied().flatten() {
                Some(next) if next != at && targets.contains_key(next) => at = next,
                _ => break,
            }
        }
        at.to_owned()
    };
    let mut affected: BTreeSet<String> = touched.clone();
    let mut update = conn.prepare_cached(
        "UPDATE people SET canonical = ?3 WHERE library_id = ?1 AND record_name = ?2",
    )?;
    let mut canonical: HashMap<&str, String> = HashMap::new();
    for (name, _, stored) in &rows {
        let now = resolve(name);
        if stored.as_deref() != Some(now.as_str()) {
            update.execute(params![library, name, now])?;
            affected.insert(name.clone());
        }
        canonical.insert(name.as_str(), now);
    }
    for (name, target) in &canonical {
        if touched.contains(target) {
            affected.insert((*name).to_owned());
        }
    }
    let mut assets = BTreeSet::new();
    let mut find = conn.prepare_cached(
        "SELECT DISTINCT asset_id FROM asset_faces WHERE library_id = ?1 AND person_record = ?2",
    )?;
    for person in &affected {
        for id in find.query_map(params![library, person], |r| r.get::<_, i64>(0))? {
            assets.insert(id?);
        }
    }
    Ok(assets.into_iter().collect())
}

/// The names of the people in an asset, for the search: every form (full
/// and display) of each named person, once.
pub(crate) fn names_of(conn: &Connection, asset: i64) -> Result<String> {
    let rows: Vec<(Option<String>, Option<String>)> = conn
        .prepare_cached(
            "SELECT DISTINCT t.full_name, t.display_name FROM asset_faces f
             JOIN people p ON p.library_id = f.library_id AND p.record_name = f.person_record
             JOIN people t ON t.library_id = p.library_id
                          AND t.record_name = coalesce(p.canonical, p.record_name)
             WHERE f.asset_id = ?1
             ORDER BY f.position",
        )?
        .query_map([asset], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut names: Vec<String> = Vec::new();
    for (full, display) in rows {
        for n in [named(full), named(display)].into_iter().flatten() {
            if !names.contains(&n) {
                names.push(n);
            }
        }
    }
    Ok(names.join(" "))
}

/// The condition of a list that keeps the items showing a person (or
/// anyone merged into them).
pub(crate) const SHOWS_PERSON: &str = "a.id IN (SELECT f.asset_id FROM asset_faces f
     JOIN people p ON p.library_id = f.library_id AND p.record_name = f.person_record
     JOIN people t ON t.library_id = p.library_id
                  AND t.record_name = coalesce(p.canonical, p.record_name)
     WHERE t.id = ?)";

/// The version of a person's avatar, and where it lies: a crop of theirs
/// (or of someone merged into them) whose image is in the cache, theirs
/// first, then the newest. Crops of a face said not to be them are left out.
fn avatar_of(conn: &Connection, library: LibraryId, record: &str) -> Result<Option<AvatarFile>> {
    Ok(conn
        .prepare_cached(
            "SELECT c.image_path, c.image_hash, c.image_size FROM face_crops c
             JOIN people p ON p.library_id = c.library_id AND p.record_name = c.person_record
             WHERE c.library_id = ?1 AND coalesce(p.canonical, p.record_name) = ?2
               AND c.rejected_person IS NULL AND c.image_path IS NOT NULL
               AND c.image_hash IS NOT NULL
             ORDER BY p.record_name = ?2 DESC, c.updated_at DESC, c.id
             LIMIT 1",
        )?
        .query_row(params![library, record], |r| {
            Ok(AvatarFile {
                path: r.get(0)?,
                version: r.get(1)?,
                size: r.get(2)?,
            })
        })
        .optional()?)
}

/// Whether faces found on one version of a picture fit the version shown.
/// `UNADJUSTED`: the original, so only while it is not edited. A fingerprint:
/// that edit, so only while it is the current one. None (older analyses):
/// the current version, unless an edit changed the picture's shape (a crop),
/// which the boxes would no longer fit.
fn faces_fit(
    found_on: Option<&str>,
    current_edit: Option<&str>,
    edited: bool,
    shown: (f64, f64),
    original: Option<(f64, f64)>,
) -> bool {
    match found_on {
        Some("UNADJUSTED") => !edited,
        Some(edit) => current_edit == Some(edit),
        None if !edited => true,
        None => original.is_some_and(|(w, h)| {
            let a = w / h;
            let b = shown.0 / shown.1;
            a.is_finite() && b.is_finite() && ((a - b) / a).abs() <= 0.01
        }),
    }
}

/// The face's square on a picture `w` × `h` as shown, from the top-left,
/// cut to the picture (see [`crate::FaceRecord`] for how faces are measured).
fn face_box(cx: f64, cy: f64, size: f64, w: f64, h: f64) -> Option<FaceBox> {
    if !(w > 0.0 && h > 0.0 && size > 0.0 && cx.is_finite() && cy.is_finite()) {
        return None;
    }
    let longer = w.max(h);
    let (bw, bh) = (size * longer / w, size * longer / h);
    let (left, top) = (cx - bw / 2.0, (1.0 - cy) - bh / 2.0);
    let x0 = left.clamp(0.0, 1.0);
    let y0 = top.clamp(0.0, 1.0);
    let x1 = (left + bw).clamp(0.0, 1.0);
    let y1 = (top + bh).clamp(0.0, 1.0);
    (x1 > x0 && y1 > y0).then_some(FaceBox {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

/// The named people in an asset, in the order of its faces.
pub(crate) fn people_in(conn: &Connection, asset: AssetId) -> Result<Vec<PersonInPhoto>> {
    type Shape = (
        LibraryId,
        Option<String>,
        Option<String>,
        bool,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
    );
    let shape: Option<Shape> = conn
        .prepare_cached(
            "SELECT a.library_id, a.faces_fingerprint, a.adjustments_fingerprint, a.edited,
                    a.width, a.height, a.orientation, m.width, m.height, m.original_orientation
             FROM assets a
             LEFT JOIN masters m ON m.library_id = a.library_id AND m.record_name = a.master_record
             WHERE a.id = ?1",
        )?
        .query_row([asset], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
            ))
        })
        .optional()?;
    let Some((library, found_on, current, edited, w, h, o, mw, mh, mo)) = shape else {
        return Ok(Vec::new());
    };
    let size = |w: Option<i64>, h: Option<i64>, o: Option<i64>| {
        let (w, h) = shown_size(w, h, o);
        #[allow(clippy::cast_precision_loss)]
        Some((w? as f64, h? as f64)).filter(|(w, h)| *w > 0.0 && *h > 0.0)
    };
    let shown = size(w, h, o);
    let fits = shown.is_some_and(|s| {
        faces_fit(
            found_on.as_deref(),
            current.as_deref(),
            edited,
            s,
            size(mw, mh, mo),
        )
    });
    let faces: Vec<(
        PersonId,
        String,
        Option<String>,
        Option<String>,
        Option<f64>,
        Option<f64>,
        Option<f64>,
    )> = conn
        .prepare_cached(
            "SELECT t.id, t.record_name, t.full_name, t.display_name, f.center_x, f.center_y,
                    f.size
             FROM asset_faces f
             JOIN people p ON p.library_id = f.library_id AND p.record_name = f.person_record
             JOIN people t ON t.library_id = p.library_id
                          AND t.record_name = coalesce(p.canonical, p.record_name)
             WHERE f.asset_id = ?1
             ORDER BY f.position",
        )?
        .query_map([asset], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut avatars: HashMap<String, Option<String>> = HashMap::new();
    let mut out = Vec::new();
    for (id, record, full, display, cx, cy, s) in faces {
        let Some(name) = shown_name(full, display) else {
            continue;
        };
        let face = match (fits, shown, cx, cy, s) {
            (true, Some((w, h)), Some(cx), Some(cy), Some(s)) => face_box(cx, cy, s, w, h),
            _ => None,
        };
        let avatar = match avatars.get(&record) {
            Some(a) => a.clone(),
            None => {
                let a = avatar_of(conn, library, &record)?.map(|f| f.version);
                avatars.insert(record.clone(), a.clone());
                a
            }
        };
        out.push(PersonInPhoto {
            person: id,
            name,
            face,
            avatar,
        });
    }
    Ok(out)
}

/// The named people of `libraries` who show in items of the library area,
/// with how many: those whose names `matches` accepts (any form of them),
/// the most shown first.
pub(crate) fn people_of(
    conn: &Connection,
    libraries: &[LibraryId],
    matches: &dyn Fn(&str) -> bool,
) -> Result<Vec<PersonSummary>> {
    if libraries.is_empty() {
        return Ok(Vec::new());
    }
    type Row = (
        PersonId,
        AccountId,
        LibraryId,
        String,
        Option<String>,
        Option<String>,
        i64,
    );
    let rows: Vec<Row> = conn
        .prepare_cached(&format!(
            "SELECT t.id, t.account_id, t.library_id, t.record_name, t.full_name, t.display_name,
                    count(DISTINCT f.asset_id)
             FROM people t
             JOIN people p ON p.library_id = t.library_id
                          AND coalesce(p.canonical, p.record_name) = t.record_name
             JOIN asset_faces f ON f.library_id = p.library_id AND f.person_record = p.record_name
             JOIN assets a ON a.id = f.asset_id AND a.area = 0
             WHERE t.library_id IN ({})
               AND coalesce(t.canonical, t.record_name) = t.record_name
               AND (t.full_name IS NOT NULL OR t.display_name IS NOT NULL)
             GROUP BY t.id",
            placeholders(libraries.len())
        ))?
        .query_map(params_from_iter(libraries.iter()), |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = Vec::new();
    for (id, account, library, record, full, display, count) in rows {
        let (full, display) = (named(full), named(display));
        let Some(name) = shown_name(full.clone(), display.clone()) else {
            continue;
        };
        if !(full.as_deref().is_some_and(matches) || display.as_deref().is_some_and(matches)) {
            continue;
        }
        out.push(PersonSummary {
            id,
            account,
            library,
            name,
            full_name: full,
            display_name: display,
            count,
            avatar: avatar_of(conn, library, &record)?.map(|a| a.version),
        });
    }
    out.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    Ok(out)
}

/// The person `id` if the viewer sees them: in a library of the scope, and
/// shown by an item the viewer may see (hidden ones only to those who may
/// see hidden photos). Returns their library and record name.
fn visible_person(
    conn: &Connection,
    scope: &Scope,
    id: PersonId,
) -> Result<Option<(LibraryId, String)>> {
    let row: Option<(LibraryId, String)> = conn
        .prepare_cached(
            "SELECT library_id, record_name FROM people
             WHERE id = ?1 AND coalesce(canonical, record_name) = record_name",
        )?
        .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((library, record)) = row else {
        return Ok(None);
    };
    if !scope.libraries(&Narrowing::default()).contains(&library) {
        return Ok(None);
    }
    let shown: Option<i64> = conn
        .prepare_cached(
            "SELECT 1 FROM asset_faces f
             JOIN people p ON p.library_id = f.library_id AND p.record_name = f.person_record
             JOIN assets a ON a.id = f.asset_id
             WHERE f.library_id = ?1 AND coalesce(p.canonical, p.record_name) = ?2
               AND (a.hidden = 0 OR ?3)
             LIMIT 1",
        )?
        .query_row(params![library, record, scope.hidden], |r| r.get(0))
        .optional()?;
    Ok(shown.map(|_| (library, record)))
}

impl Reader<'_> {
    /// The named people of the libraries the viewer sees, with how many
    /// items of the library area show each, the most shown first.
    pub fn people_shown(
        &self,
        viewer: &Viewer,
        narrowing: &Narrowing<'_>,
    ) -> Result<Vec<PersonSummary>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            people_of(c, &scope.libraries(narrowing), &|_| true)
        })
    }

    /// A named person the viewer sees (see [`Reader::people_shown`]).
    pub fn person(&self, viewer: &Viewer, id: PersonId) -> Result<Option<PersonSummary>> {
        self.scoped(viewer, |c, scope| {
            scope.require_catalog()?;
            let Some((library, record)) = visible_person(c, scope, id)? else {
                return Ok(None);
            };
            let row: Option<(AccountId, Option<String>, Option<String>)> = c
                .prepare_cached(
                    "SELECT account_id, full_name, display_name FROM people WHERE id = ?1",
                )?
                .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .optional()?;
            let Some((account, full, display)) = row else {
                return Ok(None);
            };
            let (full, display) = (named(full), named(display));
            let Some(name) = shown_name(full.clone(), display.clone()) else {
                return Ok(None);
            };
            let count: i64 = c
                .prepare_cached(
                    "SELECT count(DISTINCT f.asset_id) FROM asset_faces f
                     JOIN people p ON p.library_id = f.library_id
                                  AND p.record_name = f.person_record
                     JOIN assets a ON a.id = f.asset_id AND a.area = 0
                     WHERE f.library_id = ?1 AND coalesce(p.canonical, p.record_name) = ?2",
                )?
                .query_row(params![library, record], |r| r.get(0))?;
            Ok(Some(PersonSummary {
                id,
                account,
                library,
                name,
                full_name: full,
                display_name: display,
                count,
                avatar: avatar_of(c, library, &record)?.map(|a| a.version),
            }))
        })
    }

    /// Where the avatar of a person the viewer sees lies in the cache. An
    /// image, as a photo's renditions: tokens need `files:read`.
    pub fn person_avatar(&self, viewer: &Viewer, id: PersonId) -> Result<Option<AvatarFile>> {
        self.scoped(viewer, |c, scope| {
            scope.require_files()?;
            match visible_person(c, scope, id)? {
                Some((library, record)) => avatar_of(c, library, &record),
                None => Ok(None),
            }
        })
    }
}

impl Writer<'_> {
    /// Face crops of an account whose images are due: crops of named people
    /// (not of a face said not to be them) without an image of their
    /// current version, whose last attempt was long enough ago.
    pub fn face_crops_due(
        &mut self,
        account: AccountId,
        now: i64,
        limit: usize,
    ) -> Result<Vec<CropTask>> {
        let conn = self.conn();
        Ok(conn
            .prepare_cached(
                "SELECT c.id, c.library_id, c.record_name, c.image_size, c.image_checksum,
                        c.image_attempts
                 FROM face_crops c
                 JOIN people p ON p.library_id = c.library_id AND p.record_name = c.person_record
                 JOIN people t ON t.library_id = p.library_id
                              AND t.record_name = coalesce(p.canonical, p.record_name)
                 WHERE c.account_id = ?1 AND c.image_state IS NULL
                   AND c.image_fingerprint IS NOT NULL AND c.rejected_person IS NULL
                   AND (c.image_next_at IS NULL OR c.image_next_at <= ?2)
                   AND (t.full_name IS NOT NULL OR t.display_name IS NOT NULL)
                 ORDER BY c.id LIMIT ?3",
            )?
            .query_map(params![account, now, crate::audit::limit(limit)], |r| {
                Ok(CropTask {
                    id: r.get(0)?,
                    library: r.get(1)?,
                    record_name: r.get(2)?,
                    size: r.get(3)?,
                    checksum: r.get(4)?,
                    attempts: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// A crop's image is in the cache at `path` (relative to its root).
    pub fn face_crop_fetched(&mut self, crop: i64, path: &str, hash: &str, now: i64) -> Result<()> {
        self.conn()
            .prepare_cached(
                "UPDATE face_crops SET image_state = 'ready', image_path = ?2, image_hash = ?3,
                     image_attempts = 0, image_next_at = NULL, updated_at = ?4
                 WHERE id = ?1",
            )?
            .execute(params![crop, path, hash, now])?;
        Ok(())
    }

    /// A crop's image could not be fetched: tried again after `retry_at`,
    /// or given up after a few attempts (until its image changes).
    pub fn face_crop_failed(&mut self, crop: i64, retry_at: i64) -> Result<()> {
        self.conn()
            .prepare_cached(
                "UPDATE face_crops SET image_attempts = image_attempts + 1, image_next_at = ?2,
                     image_state = CASE WHEN image_attempts + 1 >= ?3 THEN 'failed' END
                 WHERE id = ?1",
            )?
            .execute(params![crop, retry_at, CROP_ATTEMPTS])?;
        Ok(())
    }

    /// Reads the kept records of a library again with a newer parsing
    /// (`version`, the engine's), up to [`REREAD_BATCH`] of them, in one
    /// transaction: the people and face crops, and the faces of the items
    /// (nothing else of an item changes, and no event is sent). `map` turns
    /// a stored record into what the newer parsing makes of it. Only
    /// libraries with rows of an older parsing are read; a pass resumes
    /// where it stopped.
    pub fn reread_records(
        &mut self,
        version: i64,
        limit: usize,
        now: i64,
        map: &dyn Fn(&RawRecord) -> Option<RecordChange>,
    ) -> Result<Reread> {
        let tx = self.tx()?;
        let due: Option<(LibraryId, AccountId, Option<String>)> = tx
            .prepare_cached(
                "SELECT l.id, l.account_id, l.reread_after FROM libraries l
                 WHERE l.reread_version < ?1
                   AND (EXISTS (SELECT 1 FROM assets a WHERE a.library_id = l.id
                                AND a.extract_version < ?1)
                     OR EXISTS (SELECT 1 FROM people p WHERE p.library_id = l.id
                                AND p.extract_version < ?1)
                     OR EXISTS (SELECT 1 FROM face_crops c WHERE c.library_id = l.id
                                AND c.extract_version < ?1))
                 ORDER BY l.id LIMIT 1",
            )?
            .query_row([version], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        let Some((library, account, after)) = due else {
            return Ok(Reread::default());
        };
        let rows: Vec<RawRecord> = tx
            .prepare_cached(
                "SELECT record_name, record_type, change_tag, record FROM raw_records
                 WHERE library_id = ?1
                   AND record_type IN ('CPLAsset', 'CPLPerson', 'CPLFaceCrop')
                   AND (?2 IS NULL OR record_name > ?2)
                 ORDER BY record_name LIMIT ?3",
            )?
            .query_map(params![library, after, crate::audit::limit(limit)], |r| {
                Ok(RawRecord {
                    record_name: r.get(0)?,
                    record_type: r.get(1)?,
                    change_tag: r.get(2)?,
                    record: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut stats = crate::ingest::ApplyStats::default();
        let mut ctx = Ctx {
            library,
            account,
            run: None,
            extract_version: version,
            enumeration: None,
            now,
            stats: &mut stats,
            fts: BTreeSet::new(),
            announce: BTreeSet::new(),
            retake: BTreeSet::new(),
            people: BTreeSet::new(),
        };
        let mut assets = 0u64;
        for raw in &rows {
            match map(raw) {
                Some(RecordChange::Asset(a)) => {
                    let id: Option<i64> = tx
                        .prepare_cached(
                            "SELECT id FROM assets WHERE library_id = ?1 AND record_name = ?2",
                        )?
                        .query_row(params![library, a.record_name], |r| r.get(0))
                        .optional()?;
                    let Some(id) = id else { continue };
                    if write_faces(&tx, library, id, &a)? {
                        ctx.fts.insert(id);
                        assets += 1;
                    }
                    tx.prepare_cached(
                        "UPDATE assets SET extract_version = max(extract_version, ?2) WHERE id = ?1",
                    )?
                    .execute(params![id, version])?;
                }
                Some(RecordChange::Person(p)) => crate::ingest::upsert_person(&tx, &mut ctx, &p)?,
                Some(RecordChange::FaceCrop(f)) => {
                    crate::ingest::upsert_face_crop(&tx, &mut ctx, &f)?;
                }
                _ => {}
            }
        }
        let done = rows.len() < limit.max(1);
        if done {
            tx.prepare_cached(
                "UPDATE libraries SET reread_version = ?2, reread_after = NULL WHERE id = ?1",
            )?
            .execute(params![library, version])?;
            // Masters and albums are read as before (a version that reads
            // them differently must read them again here too): they count
            // as read with this version, and a full listing does not
            // rewrite them all for nothing.
            for table in ["masters", "albums"] {
                tx.prepare_cached(&format!(
                    "UPDATE {table} SET extract_version = ?2
                     WHERE library_id = ?1 AND extract_version < ?2"
                ))?
                .execute(params![library, version])?;
            }
        } else {
            tx.prepare_cached("UPDATE libraries SET reread_after = ?2 WHERE id = ?1")?
                .execute(params![
                    library,
                    rows.last().map(|r| r.record_name.as_str())
                ])?;
        }
        crate::ingest::finish(&tx, &mut ctx)?;
        tx.commit()?;
        Ok(Reread {
            records: rows.len() as u64,
            assets,
            more: true,
            accounts: if assets > 0 {
                vec![account]
            } else {
                Vec::new()
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_are_squares_on_the_longer_side_from_the_bottom_left() {
        let b = face_box(0.25, 0.25, 0.2, 4000.0, 3000.0).unwrap();
        assert!((b.width - 0.2).abs() < 1e-9);
        assert!((b.height - 0.2 * 4.0 / 3.0).abs() < 1e-9);
        assert!((b.x - 0.15).abs() < 1e-9);
        assert!((b.y + b.height / 2.0 - 0.75).abs() < 1e-9);
        // Cut at an edge.
        let b = face_box(0.98, 0.02, 0.1, 1000.0, 1000.0).unwrap();
        assert!((b.x + b.width - 1.0).abs() < 1e-9 && (b.y + b.height - 1.0).abs() < 1e-9);
        assert!((b.width - 0.07).abs() < 1e-9);
        assert_eq!(face_box(0.5, 0.5, 0.0, 10.0, 10.0), None);
    }

    #[test]
    fn faces_fit_only_the_version_they_were_found_on() {
        let shown = (3000.0, 4000.0);
        let original = Some((3000.0, 4000.0));
        // The original, unedited.
        assert!(faces_fit(Some("UNADJUSTED"), None, false, shown, original));
        assert!(!faces_fit(
            Some("UNADJUSTED"),
            Some("E1"),
            true,
            shown,
            original
        ));
        // An edit: only that edit.
        assert!(faces_fit(Some("E1"), Some("E1"), true, shown, original));
        assert!(!faces_fit(Some("E1"), Some("E2"), true, shown, original));
        assert!(!faces_fit(Some("E1"), None, false, shown, original));
        // Not said: fits unless an edit changed the shape.
        assert!(faces_fit(None, None, false, shown, original));
        assert!(faces_fit(
            None,
            Some("E1"),
            true,
            (980.0, 1308.0),
            Some((2320.0, 3088.0))
        ));
        assert!(!faces_fit(
            None,
            Some("E1"),
            true,
            (3000.0, 3000.0),
            original
        ));
        assert!(!faces_fit(None, Some("E1"), true, shown, None));
    }
}
