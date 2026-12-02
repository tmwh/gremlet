DROP TRIGGER run_attempt_release_drive_uploads ON run_attempt;
DROP FUNCTION drive_upload_release();
DROP TABLE drive_upload_released;
REVOKE DELETE ON drive_upload FROM gremlet_app;
DROP INDEX drive_upload_hash_idx;
DROP INDEX drive_file_version_blob_idx;
