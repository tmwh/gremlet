CREATE TABLE blob (
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    hash bytea NOT NULL CHECK (length(hash) = 32),
    size bigint NOT NULL CHECK (size >= 0),
    key_version integer NOT NULL CHECK (key_version >= 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    last_referenced_at timestamptz,
    PRIMARY KEY (org_id, hash)
);

ALTER TABLE worker ADD CONSTRAINT worker_org_id_id_key UNIQUE (org_id, id);

CREATE TABLE blob_upload (
    org_id uuid NOT NULL,
    hash bytea NOT NULL,
    worker_id uuid NOT NULL,
    PRIMARY KEY (org_id, hash, worker_id),
    FOREIGN KEY (org_id, hash) REFERENCES blob (org_id, hash) ON DELETE CASCADE,
    FOREIGN KEY (org_id, worker_id) REFERENCES worker (org_id, id) ON DELETE CASCADE
);

CREATE INDEX blob_upload_worker_idx ON blob_upload (org_id, worker_id);

ALTER TABLE blob ENABLE ROW LEVEL SECURITY;
ALTER TABLE blob FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON blob USING (org_id = current_org_id());

ALTER TABLE blob_upload ENABLE ROW LEVEL SECURITY;
ALTER TABLE blob_upload FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON blob_upload USING (org_id = current_org_id());

GRANT SELECT, INSERT ON blob TO gremlet_app;
GRANT SELECT, INSERT ON blob_upload TO gremlet_app;
