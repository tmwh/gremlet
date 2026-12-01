-- Content a run's attempt uploaded for its Drive write-back (architecture section 8.8): the
-- write-back takes content only by this record, never by what the content store held before.
CREATE TABLE drive_upload (
    org_id uuid NOT NULL REFERENCES organization (id),
    run_id uuid NOT NULL,
    attempt integer NOT NULL,
    hash bytea NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (run_id, attempt, hash),
    FOREIGN KEY (run_id, attempt) REFERENCES run_attempt (run_id, attempt) ON DELETE CASCADE,
    FOREIGN KEY (org_id, hash) REFERENCES blob (org_id, hash) ON DELETE CASCADE
);

CREATE INDEX drive_upload_org_idx ON drive_upload (org_id);

ALTER TABLE drive_upload ENABLE ROW LEVEL SECURITY;
ALTER TABLE drive_upload FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON drive_upload USING (org_id = current_org_id());

GRANT SELECT, INSERT ON drive_upload TO gremlet_app;
