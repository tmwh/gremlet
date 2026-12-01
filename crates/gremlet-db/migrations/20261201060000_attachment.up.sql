-- A file attached to an issue or to one of its comments (ISS-3). The bytes live in the blob
-- store, addressed by hash; this row names them, says who attached them, and keeps the
-- filename and media type the uploader gave.
CREATE TABLE attachment (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    comment_id uuid,
    blob_hash bytea NOT NULL,
    filename text NOT NULL CHECK (length(filename) BETWEEN 1 AND 255),
    media_type text NOT NULL CHECK (length(media_type) BETWEEN 1 AND 255),
    size bigint NOT NULL CHECK (size >= 0),
    uploaded_by_member_id uuid,
    uploaded_by_agent_id uuid REFERENCES agent (id),
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK ((uploaded_by_member_id IS NULL) <> (uploaded_by_agent_id IS NULL)),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, comment_id) REFERENCES comment (org_id, id),
    FOREIGN KEY (org_id, blob_hash) REFERENCES blob (org_id, hash),
    FOREIGN KEY (org_id, uploaded_by_member_id) REFERENCES member (org_id, id)
);

CREATE INDEX attachment_issue_id_idx ON attachment (issue_id, id);
CREATE INDEX attachment_comment_id_idx ON attachment (comment_id) WHERE comment_id IS NOT NULL;

ALTER TABLE attachment ENABLE ROW LEVEL SECURITY;
ALTER TABLE attachment FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON attachment USING (org_id = current_org_id());

GRANT SELECT, INSERT ON attachment TO gremlet_app;
