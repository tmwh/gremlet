REVOKE DELETE ON blob_upload FROM gremlet_app;
REVOKE UPDATE, DELETE ON blob FROM gremlet_app;
DROP TABLE workspace_checkpoint;
DROP TABLE workspace;
DROP TABLE session_manifest;
ALTER TABLE session
    DROP CONSTRAINT session_divergent_worker_fkey,
    DROP COLUMN updated_at,
    DROP COLUMN bundle_deleted_at,
    DROP COLUMN divergent_at,
    DROP COLUMN divergent_version,
    DROP COLUMN divergent_worker_id,
    DROP COLUMN manifest_version,
    DROP COLUMN recorded_root;
DROP VIEW attempt_holder;
