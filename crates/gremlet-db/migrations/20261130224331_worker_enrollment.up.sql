-- Enrollment tokens and worker availability (architecture sections 4.2, 8.7,
-- and 12.5).
--
-- Enrollment tokens are tenant data under the forced tenant policy. A token
-- names its organization in clear (gwe_<organization id>_<secret>), so the
-- gateway sets the organization before it looks the token up by its hash.

CREATE TABLE enrollment_token (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    token_hash bytea NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    description text NOT NULL DEFAULT '' CHECK (length(description) <= 200),
    pool text CHECK (length(pool) BETWEEN 1 AND 100),
    labels jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(labels) = 'object'),
    max_uses integer NOT NULL CHECK (max_uses BETWEEN 1 AND 10000),
    uses integer NOT NULL DEFAULT 0 CHECK (uses BETWEEN 0 AND max_uses),
    expires_at timestamptz NOT NULL,
    created_by_member_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    revoked_at timestamptz,
    FOREIGN KEY (org_id, created_by_member_id) REFERENCES member (org_id, id)
);

CREATE INDEX enrollment_token_org_id_idx ON enrollment_token (org_id, id);

-- Whether the worker takes new runs, as its host last reported it.
ALTER TABLE worker
    ADD COLUMN availability text NOT NULL DEFAULT 'accepting'
        CHECK (availability IN ('accepting', 'paused', 'draining'));

ALTER TABLE enrollment_token ENABLE ROW LEVEL SECURITY;
ALTER TABLE enrollment_token FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON enrollment_token USING (org_id = current_org_id());

GRANT SELECT, INSERT, UPDATE ON enrollment_token TO gremlet_app;
