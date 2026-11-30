-- Workers (architecture sections 4.2, 4.6, and 8.7).
--
-- The instance id, pairings, worker keys, authentication nonces, and access
-- tokens are instance-level, like client_session: the gateway reads them before
-- it knows which organization a worker belongs to. They are listed as
-- NOT_TENANT_DATA in the tenancy tests. A worker's description and liveness are
-- tenant data in the worker table, under the forced tenant policy.

CREATE TABLE instance (
    id uuid PRIMARY KEY,
    singleton boolean NOT NULL DEFAULT true UNIQUE CHECK (singleton),
    created_at timestamptz NOT NULL DEFAULT now()
);

-- Bound into every worker's authentication signature (section 4.2).
INSERT INTO instance (id) VALUES (gen_random_uuid());

CREATE TABLE worker_key (
    worker_id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    public_key bytea NOT NULL UNIQUE CHECK (length(public_key) = 32),
    created_at timestamptz NOT NULL DEFAULT now(),
    revoked_at timestamptz
);

CREATE TABLE worker_pairing (
    id uuid PRIMARY KEY,
    code text NOT NULL CHECK (code ~ '^[2-9A-HJ-NP-Z]{8}$'),
    poll_secret_hash bytea NOT NULL CHECK (length(poll_secret_hash) = 32),
    public_key bytea NOT NULL CHECK (length(public_key) = 32),
    hostname text NOT NULL CHECK (length(hostname) <= 255),
    os text NOT NULL CHECK (length(os) <= 255),
    arch text NOT NULL CHECK (length(arch) <= 255),
    worker_version text NOT NULL CHECK (length(worker_version) <= 255),
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL,
    worker_id uuid REFERENCES worker_key (worker_id) ON DELETE CASCADE,
    confirmed_at timestamptz
);

-- A code identifies one unconfirmed pairing; expired ones are deleted before a
-- new pairing is stored.
CREATE UNIQUE INDEX worker_pairing_open_code_key ON worker_pairing (code) WHERE worker_id IS NULL;

CREATE TABLE worker_challenge (
    worker_id uuid NOT NULL REFERENCES worker_key (worker_id) ON DELETE CASCADE,
    nonce bytea NOT NULL CHECK (length(nonce) = 32),
    expires_at timestamptz NOT NULL,
    PRIMARY KEY (worker_id, nonce)
);

CREATE TABLE worker_token (
    token_hash bytea PRIMARY KEY CHECK (length(token_hash) = 32),
    worker_id uuid NOT NULL REFERENCES worker_key (worker_id) ON DELETE CASCADE,
    expires_at timestamptz NOT NULL
);

CREATE INDEX worker_token_worker_id_idx ON worker_token (worker_id);

CREATE TABLE worker (
    id uuid PRIMARY KEY REFERENCES worker_key (worker_id) ON DELETE CASCADE,
    org_id uuid NOT NULL REFERENCES organization (id),
    owner_member_id uuid,
    pool text CHECK (length(pool) BETWEEN 1 AND 100),
    labels jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(labels) = 'object'),
    hostname text NOT NULL,
    os text NOT NULL,
    arch text NOT NULL,
    created_by_member_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    status text NOT NULL DEFAULT 'offline' CHECK (status IN ('online', 'offline')),
    connection_id uuid,
    gateway_replica text,
    worker_version text,
    connected_at timestamptz,
    last_seen_at timestamptz,
    disconnected_at timestamptz,
    FOREIGN KEY (org_id, owner_member_id) REFERENCES member (org_id, id),
    FOREIGN KEY (org_id, created_by_member_id) REFERENCES member (org_id, id)
);

ALTER TABLE worker ENABLE ROW LEVEL SECURITY;
ALTER TABLE worker FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON worker USING (org_id = current_org_id());

GRANT SELECT ON instance TO gremlet_app;
GRANT SELECT, INSERT, UPDATE ON worker_key TO gremlet_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON worker_pairing, worker_challenge, worker_token TO gremlet_app;
GRANT SELECT, INSERT, UPDATE ON worker TO gremlet_app;
