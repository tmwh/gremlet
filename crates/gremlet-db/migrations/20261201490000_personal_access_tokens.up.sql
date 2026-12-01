-- Personal access tokens (architecture sections 8.3 and 10.1, ADR-0041).
--
-- A token belongs to one member, so to one organization, and names that
-- organization in clear (gremlet_pat_<organization id>_<secret>): the platform
-- sets the organization before it looks the token up by its hash, as the
-- gateway does for enrollment tokens. The table is tenant data under the forced
-- tenant policy, so the application role reads another organization's tokens in
-- no way. Only a token's SHA-256 is stored, and its last four characters for the
-- list.

CREATE TABLE api_token (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    member_id uuid NOT NULL,
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    token_hash bytea NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    last4 text NOT NULL CHECK (length(last4) = 4),
    audiences text[] NOT NULL
        CHECK (cardinality(audiences) > 0 AND audiences <@ ARRAY['api', 'mcp']::text[]),
    scopes text[] NOT NULL CHECK (cardinality(scopes) > 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL CHECK (expires_at > created_at),
    last_used_at timestamptz,
    revoked_at timestamptz,
    revoked_by_member_id uuid,
    CHECK ((revoked_at IS NULL) = (revoked_by_member_id IS NULL)),
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, revoked_by_member_id) REFERENCES member (org_id, id)
);

CREATE INDEX api_token_member_idx ON api_token (org_id, member_id, id);

ALTER TABLE api_token ENABLE ROW LEVEL SECURITY;
ALTER TABLE api_token FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON api_token USING (org_id = current_org_id());

GRANT SELECT, INSERT ON api_token TO gremlet_app;
GRANT UPDATE (last_used_at, revoked_at, revoked_by_member_id) ON api_token TO gremlet_app;
