-- Planning an item's media work waits for Apple's renditions that are
-- still to be downloaded (so that nothing is made here that Apple's file
-- will replace). A file that stops coming (it failed for good, is no
-- longer wanted, or left iCloud before it was downloaded) makes its items'
-- media work due again, to be planned without it.
CREATE TRIGGER asset_files_stopped_coming AFTER UPDATE OF state ON asset_files
WHEN OLD.state IN ('pending', 'downloading') AND NEW.state IN ('failed', 'skipped', 'removed')
BEGIN
    UPDATE assets SET media_planned_at = NULL
     WHERE id = NEW.asset_id AND media_planned_at IS NOT NULL;
    UPDATE assets SET media_planned_at = NULL
     WHERE NEW.master_id IS NOT NULL AND library_id = NEW.library_id
       AND master_record = (SELECT record_name FROM masters WHERE id = NEW.master_id)
       AND media_planned_at IS NOT NULL;
END;
