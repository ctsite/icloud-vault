-- Place names, found from the coordinates by the program's offline place
-- data. One row per place, shared by the items taken there: its names in
-- English and Traditional Chinese, the labels the website shows (the two
-- most specific names; all of them with the country), and every form of
-- the names to search by (both languages, other spellings, both ways of
-- writing "Tai"), in lower case, one per line. The version is that of the
-- place data that wrote the row.
CREATE TABLE places (
    id         INTEGER PRIMARY KEY,
    -- The place data's stable name of the place.
    key        TEXT NOT NULL UNIQUE,
    -- ISO 3166-1 alpha-2.
    country    TEXT NOT NULL,
    -- JSON: {"country": {"en", "zh_hant"}, "region": ... or null, "locality": ... or null}.
    names      TEXT NOT NULL,
    short_en   TEXT NOT NULL,
    short_zh   TEXT NOT NULL,
    full_en    TEXT NOT NULL,
    full_zh    TEXT NOT NULL,
    search     TEXT NOT NULL,
    version    INTEGER NOT NULL
);

-- An item's place, and the version of the place data that found it from
-- its coordinates (with no place when there is none near, at sea). NULL:
-- not looked for yet, or the coordinates changed since. No foreign key:
-- places no item uses are dropped only once every item is named.
ALTER TABLE assets ADD COLUMN place_id INTEGER;
ALTER TABLE assets ADD COLUMN place_version INTEGER;

-- The address text of earlier versions was never filled (iCloud gives
-- coordinates only); the places take its role.
DROP INDEX assets_place;
ALTER TABLE assets DROP COLUMN place;

-- The places of the day groups: only the rows that have one.
CREATE INDEX assets_place ON assets(library_id, area, sort_key, place_id, hidden)
    WHERE place_id IS NOT NULL;
-- Items to name: with coordinates, by the version that named them.
CREATE INDEX assets_place_due ON assets(place_version) WHERE latitude IS NOT NULL;
