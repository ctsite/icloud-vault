-- People in photos, from iCloud: the faces that iCloud's devices found and
-- the user confirmed or named (CPLAsset.faces), people merged into others,
-- the face crops that stand for a person, and the names in the search.

-- One row per face, in the order of the asset's record. Positions are
-- fractions of the picture as shown (upright, the version the faces were
-- found on: assets.faces_fingerprint), measured from its bottom-left
-- corner; size is the side of a square, a fraction of the longer side.
CREATE TABLE asset_faces (
    id             INTEGER PRIMARY KEY,
    asset_id       INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    library_id     INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    position       INTEGER NOT NULL,
    -- The CPLPerson (its record name); NULL for a face of nobody yet.
    person_record  TEXT,
    center_x       REAL,
    center_y       REAL,
    size           REAL,
    -- Bits: placed by the user, the person's key face.
    state          INTEGER,
    -- JSON array of the record names of the people it is not.
    rejected       TEXT,
    name_source    INTEGER,
    detection_type INTEGER,
    -- JSON [centre x, centre y, width, height] of the body around it.
    body           TEXT,
    -- A pet's face rather than a person's.
    pet            INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX asset_faces_asset ON asset_faces(asset_id);
CREATE INDEX asset_faces_person ON asset_faces(library_id, person_record);

-- The version of the face analysis, which version of the picture it ran on
-- ('UNADJUSTED' or the fingerprint of an edit), and the fingerprint of the
-- current edit: boxes are drawn only on the version they belong to.
ALTER TABLE assets ADD COLUMN faces_version INTEGER;
ALTER TABLE assets ADD COLUMN faces_fingerprint TEXT;
ALTER TABLE assets ADD COLUMN adjustments_fingerprint TEXT;

-- The person this one was merged into (a record name), and the person it
-- stands for after following merges: itself unless merged. The catalog
-- keeps canonical after every write of people.
ALTER TABLE people ADD COLUMN merge_target TEXT;
ALTER TABLE people ADD COLUMN canonical TEXT;
UPDATE people SET canonical = record_name;
CREATE INDEX people_canonical ON people(library_id, canonical);

-- A face crop of a face the user said is not that person; and its image in
-- the cache, the avatar of a named person. image_state: NULL not wanted,
-- 'pending', 'ready', 'failed' (gave up until its image changes).
ALTER TABLE face_crops ADD COLUMN rejected_person TEXT;
ALTER TABLE face_crops ADD COLUMN image_state TEXT;
-- Relative to the cache root.
ALTER TABLE face_crops ADD COLUMN image_path TEXT;
-- The start of the image's SHA-256 (hex), for URLs cached for good.
ALTER TABLE face_crops ADD COLUMN image_hash TEXT;
ALTER TABLE face_crops ADD COLUMN image_attempts INTEGER NOT NULL DEFAULT 0;
ALTER TABLE face_crops ADD COLUMN image_next_at INTEGER;

-- Reading the kept records again with a newer parsing: the version a
-- library's records were last read again with, and how far a pass got (a
-- record name). Only libraries with rows of an older parsing are read.
ALTER TABLE libraries ADD COLUMN reread_version INTEGER NOT NULL DEFAULT 0;
ALTER TABLE libraries ADD COLUMN reread_after TEXT;

-- The contact details iCloud keeps with a person are not kept.
UPDATE raw_records SET record = json_remove(record, '$.fields.contactDescriptor')
 WHERE record_type = 'CPLPerson'
   AND json_extract(record, '$.fields.contactDescriptor') IS NOT NULL;

-- The search index gets the names of the people in each item. FTS5 tables
-- take no new column: a new one takes the prepared text of the old one,
-- and the names fill in as the faces are read.
DROP TRIGGER assets_fts_delete;
CREATE VIRTUAL TABLE assets_fts_new USING fts5(
    title, description, keywords, filename, albums, places, annotations, people,
    tokenize = 'unicode61 remove_diacritics 2'
);
INSERT INTO assets_fts_new (rowid, title, description, keywords, filename, albums, places,
                            annotations, people)
    SELECT rowid, title, description, keywords, filename, albums, places, annotations, ''
    FROM assets_fts;
DROP TABLE assets_fts;
ALTER TABLE assets_fts_new RENAME TO assets_fts;
CREATE TRIGGER assets_fts_delete AFTER DELETE ON assets BEGIN
    DELETE FROM assets_fts WHERE rowid = old.id;
END;
