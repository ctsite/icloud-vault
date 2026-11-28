-- How long videos play. iCloud sends a CPLAsset's `duration` in
-- milliseconds; earlier versions took it for seconds and stored it a
-- thousand times too long. Each item's duration is read again from the
-- record kept for it (in the same unit as a sync now reads it: the value
-- in milliseconds, rounded); an item without a usable record, which is not
-- expected, has the stored value divided back.

UPDATE assets SET duration_ms = (
    SELECT CASE WHEN round(json_extract(r.record, '$.fields.duration.value')) > 0
                THEN CAST(round(json_extract(r.record, '$.fields.duration.value')) AS INTEGER)
           END
    FROM raw_records r
    WHERE r.library_id = assets.library_id AND r.record_name = assets.record_name
)
WHERE duration_ms IS NOT NULL
  AND EXISTS (
      SELECT 1 FROM raw_records r
      WHERE r.library_id = assets.library_id AND r.record_name = assets.record_name
        AND CASE WHEN json_valid(r.record)
                 THEN json_type(r.record, '$.fields.duration.value') IN ('integer', 'real')
                 ELSE 0
            END
  );

UPDATE assets SET duration_ms = CASE WHEN round(duration_ms / 1000.0) > 0
                                     THEN CAST(round(duration_ms / 1000.0) AS INTEGER)
                                END
WHERE duration_ms IS NOT NULL
  AND NOT EXISTS (
      SELECT 1 FROM raw_records r
      WHERE r.library_id = assets.library_id AND r.record_name = assets.record_name
        AND CASE WHEN json_valid(r.record)
                 THEN json_type(r.record, '$.fields.duration.value') IN ('integer', 'real')
                 ELSE 0
            END
  );
