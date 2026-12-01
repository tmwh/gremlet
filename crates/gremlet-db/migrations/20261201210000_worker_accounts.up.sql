-- A harness account belongs to a worker (D67, D70, architecture sections 10.4 and 13.3): each
-- worker has at most one login per harness, the one its operating-system user has at the
-- harness's standard location, which Gremlet uses once someone acknowledged its notice; the
-- organization has at most one API key per harness, which a worker without a usable login uses.
-- What a worker reports about each harness's login is kept per worker and harness, so a login
-- already there shows as signed in as soon as it is acknowledged. Member-owned accounts and
-- member API keys for harnesses are gone. A login that reports a limit is marked limited until
-- its reset (account_limit).
--
-- Nothing is released, so the per-member tables are replaced rather than migrated: their rows,
-- and the member secrets that held their keys, are deleted.

ALTER TABLE run_attempt DROP COLUMN account_id;

CREATE TEMPORARY TABLE dropped_account_secret ON COMMIT DROP AS
    SELECT secret_id AS id FROM harness_account WHERE secret_id IS NOT NULL;

DROP TABLE sign_in_terminal;
DROP TABLE account_acknowledgement;
DROP TABLE account_presence;
DROP TABLE harness_account;

DELETE FROM secret WHERE id IN (SELECT id FROM dropped_account_secret);

-- What a worker last reported about its operating-system user's login to one harness. Its id is
-- the id of the worker's login for that harness, whether or not Gremlet uses it yet.
CREATE TABLE worker_login_state (
    id uuid NOT NULL UNIQUE,
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    worker_id uuid NOT NULL,
    harness text NOT NULL CHECK (harness IN ('claude_code', 'codex', 'oh_my_pi')),
    state text NOT NULL CHECK (state IN ('signed_in', 'signed_out', 'expired', 'unknown')),
    verified_at timestamptz NOT NULL,
    PRIMARY KEY (worker_id, harness),
    FOREIGN KEY (org_id, worker_id) REFERENCES worker (org_id, id) ON DELETE CASCADE
);

-- The login of one worker for one harness that Gremlet uses: created when someone acknowledges
-- its notice, removed when Gremlet stops using it. Its state is the worker's report.
CREATE TABLE harness_account (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    worker_id uuid NOT NULL,
    harness text NOT NULL CHECK (harness IN ('claude_code', 'codex', 'oh_my_pi')),
    provider text NOT NULL CHECK (provider ~ '^[a-z][a-z0-9-]{0,39}$'),
    created_by_member_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id),
    UNIQUE (worker_id, harness),
    FOREIGN KEY (org_id, worker_id) REFERENCES worker (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, created_by_member_id) REFERENCES member (org_id, id)
);

-- Who accepted which notice for a login: whoever signs it in, once per login (D28, D33).
CREATE TABLE account_acknowledgement (
    org_id uuid NOT NULL REFERENCES organization (id),
    account_id uuid NOT NULL,
    member_id uuid NOT NULL,
    harness text NOT NULL,
    provider text NOT NULL,
    notice_kind text NOT NULL CHECK (notice_kind IN ('terms', 'risk')),
    notice_version integer NOT NULL CHECK (notice_version >= 1),
    text_hash bytea NOT NULL CHECK (length(text_hash) = 32),
    acknowledged_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (account_id, member_id, notice_version),
    FOREIGN KEY (org_id, account_id) REFERENCES harness_account (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id) ON DELETE CASCADE
);

-- A terminal restricted to a login's sign-in command, opened once by the member who asked.
CREATE TABLE sign_in_terminal (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    account_id uuid NOT NULL,
    worker_id uuid NOT NULL,
    member_id uuid NOT NULL,
    ticket_hash bytea NOT NULL UNIQUE CHECK (length(ticket_hash) = 32),
    expires_at timestamptz NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    opened_at timestamptz,
    FOREIGN KEY (org_id, account_id) REFERENCES harness_account (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, worker_id) REFERENCES worker (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id) ON DELETE CASCADE
);

CREATE INDEX sign_in_terminal_account_id_idx ON sign_in_terminal (account_id);

-- The organization's API key for one harness, sealed in a secret of the organization.
CREATE TABLE organization_harness_key (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    harness text NOT NULL CHECK (harness IN ('claude_code', 'codex', 'oh_my_pi')),
    provider text NOT NULL CHECK (provider ~ '^[a-z][a-z0-9-]{0,39}$'),
    secret_id uuid NOT NULL UNIQUE,
    created_by_member_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, harness),
    FOREIGN KEY (org_id, secret_id) REFERENCES secret (org_id, id),
    FOREIGN KEY (org_id, created_by_member_id) REFERENCES member (org_id, id)
);

-- One row per login and limit window. A limit error that ends a turn names no window and is
-- kept as the window `turn`.
CREATE TABLE account_limit (
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    account_id uuid NOT NULL,
    "window" text NOT NULL CHECK (length("window") BETWEEN 1 AND 50),
    used_fraction real CHECK (used_fraction BETWEEN 0 AND 1),
    resets_at timestamptz,
    -- Until when the login is known to be exhausted in this window.
    limited_until timestamptz,
    observed_at timestamptz NOT NULL DEFAULT now(),
    source text NOT NULL CHECK (source IN ('limit_error', 'account_status')),
    PRIMARY KEY (account_id, "window"),
    FOREIGN KEY (org_id, account_id) REFERENCES harness_account (org_id, id) ON DELETE CASCADE
);

-- The credential an attempt used: a worker's login or the organization's key; kept when either
-- is removed later.
ALTER TABLE run_attempt
    ADD COLUMN account_id uuid REFERENCES harness_account (id) ON DELETE SET NULL,
    ADD COLUMN organization_key_id uuid REFERENCES organization_harness_key (id) ON DELETE SET NULL,
    ADD CHECK (account_id IS NULL OR organization_key_id IS NULL);

ALTER TABLE worker_login_state ENABLE ROW LEVEL SECURITY;
ALTER TABLE worker_login_state FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON worker_login_state USING (org_id = current_org_id());

ALTER TABLE harness_account ENABLE ROW LEVEL SECURITY;
ALTER TABLE harness_account FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON harness_account USING (org_id = current_org_id());

ALTER TABLE account_acknowledgement ENABLE ROW LEVEL SECURITY;
ALTER TABLE account_acknowledgement FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON account_acknowledgement USING (org_id = current_org_id());

ALTER TABLE sign_in_terminal ENABLE ROW LEVEL SECURITY;
ALTER TABLE sign_in_terminal FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON sign_in_terminal USING (org_id = current_org_id());

ALTER TABLE organization_harness_key ENABLE ROW LEVEL SECURITY;
ALTER TABLE organization_harness_key FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON organization_harness_key USING (org_id = current_org_id());

ALTER TABLE account_limit ENABLE ROW LEVEL SECURITY;
ALTER TABLE account_limit FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON account_limit USING (org_id = current_org_id());

GRANT SELECT, INSERT, UPDATE ON worker_login_state TO gremlet_app;
GRANT SELECT, INSERT, DELETE ON harness_account TO gremlet_app;
GRANT SELECT, INSERT ON account_acknowledgement TO gremlet_app;
GRANT SELECT, INSERT ON sign_in_terminal TO gremlet_app;
GRANT UPDATE (opened_at) ON sign_in_terminal TO gremlet_app;
GRANT SELECT, INSERT, DELETE ON organization_harness_key TO gremlet_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON account_limit TO gremlet_app;
