-- The remote MCP server's OAuth clients and authorization requests (architecture sections 9.4
-- and 10.1, ADR-0041).
--
-- An OAuth client is instance data: a client registered dynamically (RFC 7591), or one named by
-- the https address of its Client ID Metadata Document, fetched and kept for a day. The CLI is
-- built in and has no row.
--
-- An authorization request is instance data, like a device request: an MCP client starts it
-- before any organization is chosen, and a signed-in person approves it in the organization the
-- consent page showed. Once approved, it names the organization, the member, the scopes and the
-- hash of its one-minute code, and only that organization sees it. Its code is exchanged once,
-- with the PKCE verifier, for the sign-in it starts.

CREATE TABLE oauth_client (
    id uuid PRIMARY KEY,
    client_id text NOT NULL UNIQUE,
    kind text NOT NULL CHECK (kind IN ('metadata_document', 'registered')),
    name text NOT NULL,
    redirect_uris text[] NOT NULL CHECK (cardinality(redirect_uris) > 0),
    registered_from text,
    created_at timestamptz NOT NULL DEFAULT now(),
    fetched_at timestamptz,
    last_used_at timestamptz,
    CHECK ((kind = 'metadata_document') = (fetched_at IS NOT NULL)),
    CHECK ((kind = 'registered') = (registered_from IS NOT NULL))
);

CREATE INDEX oauth_client_registered_idx ON oauth_client (registered_from, created_at)
    WHERE kind = 'registered';

GRANT SELECT, INSERT, UPDATE, DELETE ON oauth_client TO gremlet_app;

CREATE TABLE authorization_request (
    id uuid PRIMARY KEY,
    client_id text NOT NULL,
    redirect_uri text NOT NULL,
    code_challenge text NOT NULL CHECK (length(code_challenge) = 43),
    client_state text,
    resource text NOT NULL,
    scopes text[] NOT NULL CHECK (cardinality(scopes) > 0),
    requested_from text NOT NULL,
    state text NOT NULL DEFAULT 'pending'
        CHECK (state IN ('pending', 'approved', 'denied', 'consumed')),
    org_id uuid REFERENCES organization (id) ON DELETE CASCADE,
    member_id uuid,
    granted_scopes text[],
    code_hash bytea UNIQUE CHECK (length(code_hash) = 32),
    family_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    decided_at timestamptz,
    expires_at timestamptz NOT NULL CHECK (expires_at > created_at),
    CHECK ((state = 'pending') = (decided_at IS NULL)),
    CHECK (
        (state IN ('approved', 'consumed'))
        = (org_id IS NOT NULL AND member_id IS NOT NULL AND granted_scopes IS NOT NULL
           AND code_hash IS NOT NULL)
    ),
    CHECK ((state = 'consumed') = (family_id IS NOT NULL)),
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id) ON DELETE CASCADE
);

CREATE INDEX authorization_request_address_idx ON authorization_request (requested_from, expires_at);

ALTER TABLE authorization_request ENABLE ROW LEVEL SECURITY;
ALTER TABLE authorization_request FORCE ROW LEVEL SECURITY;
CREATE POLICY decided_in_one_organization ON authorization_request
    USING (org_id IS NULL OR current_org_id() IS NULL OR org_id = current_org_id());

GRANT SELECT, INSERT, UPDATE, DELETE ON authorization_request TO gremlet_app;

-- A denied device request kept the person who denied it while naming no organization, so every
-- organization could read it until it was deleted. A denial now records no person.
UPDATE device_request SET user_id = NULL WHERE state = 'denied';
