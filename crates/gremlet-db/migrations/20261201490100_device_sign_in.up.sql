-- Device sign-in for the CLI (RFC 8628) and the OAuth tokens it gives (architecture section 10.1,
-- ADR-0041).
--
-- A device request is instance data, like a worker pairing: the CLI polls with its device code
-- before any organization is chosen, and a signed-in person approves it from the code it shows,
-- in the organization they pick. The request keeps only SHA-256 hashes of both codes.
--
-- An OAuth token row holds one access token and its refresh token, each stored only as its
-- SHA-256. Both tokens name their organization in clear, as personal access tokens do, so the
-- lookup runs inside that organization under the forced tenant policy. A refresh rotates the
-- pair into a new row of the same family; a rotated refresh token presented again ends the
-- family.

CREATE TABLE device_request (
    id uuid PRIMARY KEY,
    device_code_hash bytea NOT NULL UNIQUE CHECK (length(device_code_hash) = 32),
    user_code_hash bytea NOT NULL CHECK (length(user_code_hash) = 32),
    client_id text NOT NULL,
    scopes text[] NOT NULL CHECK (cardinality(scopes) > 0),
    requested_from text NOT NULL,
    interval_s integer NOT NULL CHECK (interval_s BETWEEN 1 AND 300),
    last_polled_at timestamptz,
    state text NOT NULL DEFAULT 'pending'
        CHECK (state IN ('pending', 'approved', 'denied', 'consumed')),
    user_id uuid REFERENCES app_user (id) ON DELETE CASCADE,
    org_id uuid REFERENCES organization (id) ON DELETE CASCADE,
    member_id uuid,
    granted_scopes text[],
    created_at timestamptz NOT NULL DEFAULT now(),
    decided_at timestamptz,
    expires_at timestamptz NOT NULL CHECK (expires_at > created_at),
    CHECK ((state = 'pending') = (decided_at IS NULL)),
    CHECK (
        (state IN ('approved', 'consumed'))
        = (org_id IS NOT NULL AND member_id IS NOT NULL AND granted_scopes IS NOT NULL)
    ),
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id) ON DELETE CASCADE
);

-- A user code names one pending request; codes of decided or expired requests may repeat.
CREATE UNIQUE INDEX device_request_pending_user_code_key ON device_request (user_code_hash)
    WHERE state = 'pending';
CREATE INDEX device_request_address_idx ON device_request (requested_from, expires_at);

GRANT SELECT, INSERT, UPDATE, DELETE ON device_request TO gremlet_app;

-- A pending or denied request names no organization: a person looks its code up from any
-- organization. Once approved, the request names the organization, the member and the scopes,
-- and only that organization sees it, besides the CLI's poll, which reads it by its device code
-- outside any organization to learn where its token is given.
ALTER TABLE device_request ENABLE ROW LEVEL SECURITY;
ALTER TABLE device_request FORCE ROW LEVEL SECURITY;
CREATE POLICY decided_in_one_organization ON device_request
    USING (org_id IS NULL OR current_org_id() IS NULL OR org_id = current_org_id());

CREATE TABLE oauth_token (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    member_id uuid NOT NULL,
    client_id text NOT NULL,
    family_id uuid NOT NULL,
    access_hash bytea NOT NULL UNIQUE CHECK (length(access_hash) = 32),
    refresh_hash bytea NOT NULL UNIQUE CHECK (length(refresh_hash) = 32),
    audiences text[] NOT NULL
        CHECK (cardinality(audiences) > 0 AND audiences <@ ARRAY['api', 'mcp']::text[]),
    scopes text[] NOT NULL CHECK (cardinality(scopes) > 0),
    signed_in_at timestamptz NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    access_expires_at timestamptz NOT NULL CHECK (access_expires_at > created_at),
    refresh_expires_at timestamptz NOT NULL CHECK (refresh_expires_at > created_at),
    family_expires_at timestamptz NOT NULL CHECK (family_expires_at > signed_in_at),
    last_used_at timestamptz,
    rotated_at timestamptz,
    revoked_at timestamptz,
    revoked_by_member_id uuid,
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, revoked_by_member_id) REFERENCES member (org_id, id)
);

CREATE INDEX oauth_token_family_idx ON oauth_token (org_id, family_id);
CREATE INDEX oauth_token_member_idx ON oauth_token (org_id, member_id, id);

ALTER TABLE oauth_token ENABLE ROW LEVEL SECURITY;
ALTER TABLE oauth_token FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON oauth_token USING (org_id = current_org_id());

GRANT SELECT, INSERT, DELETE ON oauth_token TO gremlet_app;
GRANT UPDATE (last_used_at, rotated_at, revoked_at, revoked_by_member_id) ON oauth_token
    TO gremlet_app;

-- The sweep deletes tokens seven days after they expire or are revoked.
GRANT DELETE ON api_token TO gremlet_app;
