-- When a run's attempt ends, the records of content it uploaded for its Drive write-back that
-- no Drive version uses are deleted (architecture section 8.8), and their content is handed to
-- the retention pass, which deletes it once nothing references it. Retention never collects
-- content an attempt still holds an upload record for.
CREATE INDEX drive_file_version_blob_idx ON drive_file_version (org_id, blob_hash);
CREATE INDEX drive_upload_hash_idx ON drive_upload (org_id, hash);

GRANT DELETE ON drive_upload TO gremlet_app;

CREATE TABLE drive_upload_released (
    org_id uuid NOT NULL REFERENCES organization (id),
    hash bytea NOT NULL,
    released_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (org_id, hash),
    FOREIGN KEY (org_id, hash) REFERENCES blob (org_id, hash) ON DELETE CASCADE
);

ALTER TABLE drive_upload_released ENABLE ROW LEVEL SECURITY;
ALTER TABLE drive_upload_released FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON drive_upload_released USING (org_id = current_org_id());

GRANT SELECT, INSERT, DELETE ON drive_upload_released TO gremlet_app;

CREATE FUNCTION drive_upload_release() RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    WITH gone AS (
        DELETE FROM drive_upload u
        WHERE u.run_id = NEW.run_id AND u.attempt = NEW.attempt
          AND NOT EXISTS (
              SELECT 1 FROM drive_file_version v WHERE v.org_id = u.org_id AND v.blob_hash = u.hash
          )
        RETURNING u.org_id, u.hash
    )
    INSERT INTO drive_upload_released (org_id, hash)
    SELECT DISTINCT org_id, hash FROM gone
    ON CONFLICT DO NOTHING;
    RETURN NULL;
END
$$;

CREATE TRIGGER run_attempt_release_drive_uploads
AFTER UPDATE OF ended_at ON run_attempt
FOR EACH ROW
WHEN (OLD.ended_at IS NULL AND NEW.ended_at IS NOT NULL)
EXECUTE FUNCTION drive_upload_release();

-- Attempts that ended before this migration release their uploads now.
WITH gone AS (
    DELETE FROM drive_upload u
    USING run_attempt a
    WHERE a.run_id = u.run_id AND a.attempt = u.attempt AND a.ended_at IS NOT NULL
      AND NOT EXISTS (
          SELECT 1 FROM drive_file_version v WHERE v.org_id = u.org_id AND v.blob_hash = u.hash
      )
    RETURNING u.org_id, u.hash
)
INSERT INTO drive_upload_released (org_id, hash)
SELECT DISTINCT org_id, hash FROM gone
ON CONFLICT DO NOTHING;
