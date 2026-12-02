-- When a run's attempt ends, the records of content it uploaded for its Drive write-back that
-- no Drive version uses are deleted (architecture section 8.8). The content itself stays in the
-- store.
CREATE INDEX drive_file_version_blob_idx ON drive_file_version (org_id, blob_hash);

GRANT DELETE ON drive_upload TO gremlet_app;

CREATE FUNCTION drive_upload_release() RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    DELETE FROM drive_upload u
    WHERE u.run_id = NEW.run_id AND u.attempt = NEW.attempt
      AND NOT EXISTS (
          SELECT 1 FROM drive_file_version v WHERE v.org_id = u.org_id AND v.blob_hash = u.hash
      );
    RETURN NULL;
END
$$;

CREATE TRIGGER run_attempt_release_drive_uploads
AFTER UPDATE OF ended_at ON run_attempt
FOR EACH ROW
WHEN (OLD.ended_at IS NULL AND NEW.ended_at IS NOT NULL)
EXECUTE FUNCTION drive_upload_release();
