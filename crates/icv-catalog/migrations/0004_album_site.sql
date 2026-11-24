-- What the album site's lists need beyond the timeline index
-- (assets_timeline): the vault's trash in the order its items went there,
-- and what left iCloud in the order it left. Both are partial, holding only
-- the rows that have the time, and end in the id, so a page is a range of
-- the index at any depth, also when walked backwards.
CREATE INDEX assets_removed_order ON assets(library_id, area, trashed_at, id)
    WHERE trashed_at IS NOT NULL;
CREATE INDEX assets_left_order ON assets(library_id, area, left_icloud_at, id)
    WHERE left_icloud_at IS NOT NULL;
-- Albums join their members to the items by record name: this index
-- answers the join (and the item's area and date) without the table.
CREATE INDEX assets_record_area ON assets(library_id, record_name, area, sort_key, id);
-- The places of the day groups: only the rows that have one.
CREATE INDEX assets_place ON assets(library_id, area, sort_key, place, hidden)
    WHERE place IS NOT NULL;
