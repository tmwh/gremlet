-- Harness accounts, their presence on workers, provider notices, and sign-in terminals
-- (architecture section 10.4, AGT-4, AGT-17, GOV-11).
--
-- harness_account is one way a member pays for one harness: a subscription login that
-- exists only in an account home on the workers where the member signed in, or an API key
-- kept as a member secret that the row references. account_presence is what each worker
-- last reported about each account home. account_acknowledgement records that the owner
-- accepted the provider notice of a subscription account, before it can be signed in or
-- used. sign_in_terminal is a terminal restricted to an account's sign-in command: a
-- single-use ticket, stored hashed, opens it once for the member who owns the account.
--
-- organization.settings gains unofficial_client_logins ('allowed' when absent, or
-- 'forbidden'); only owners and admins change it.

CREATE TABLE harness_account (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    member_id uuid NOT NULL,
    harness text NOT NULL CHECK (harness IN ('claude_code', 'codex', 'oh_my_pi')),
    provider text NOT NULL CHECK (provider ~ '^[a-z][a-z0-9-]{0,39}$'),
    kind text NOT NULL CHECK (kind IN ('subscription', 'api_key')),
    label text NOT NULL CHECK (length(label) BETWEEN 1 AND 100),
    secret_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id),
    UNIQUE (org_id, member_id, label),
    CHECK ((kind = 'api_key') = (secret_id IS NOT NULL)),
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, secret_id) REFERENCES secret (org_id, id)
);

CREATE UNIQUE INDEX harness_account_secret_id_key ON harness_account (secret_id)
    WHERE secret_id IS NOT NULL;

CREATE TABLE account_presence (
    org_id uuid NOT NULL REFERENCES organization (id),
    account_id uuid NOT NULL,
    worker_id uuid NOT NULL,
    state text NOT NULL CHECK (state IN ('signed_in', 'signed_out', 'expired', 'unknown')),
    verified_at timestamptz NOT NULL,
    PRIMARY KEY (account_id, worker_id),
    FOREIGN KEY (org_id, account_id) REFERENCES harness_account (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, worker_id) REFERENCES worker (org_id, id) ON DELETE CASCADE
);

CREATE INDEX account_presence_worker_id_idx ON account_presence (worker_id);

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
    PRIMARY KEY (account_id, notice_version),
    FOREIGN KEY (org_id, account_id) REFERENCES harness_account (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id) ON DELETE CASCADE
);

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

ALTER TABLE harness_account ENABLE ROW LEVEL SECURITY;
ALTER TABLE harness_account FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON harness_account USING (org_id = current_org_id());

ALTER TABLE account_presence ENABLE ROW LEVEL SECURITY;
ALTER TABLE account_presence FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON account_presence USING (org_id = current_org_id());

ALTER TABLE account_acknowledgement ENABLE ROW LEVEL SECURITY;
ALTER TABLE account_acknowledgement FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON account_acknowledgement USING (org_id = current_org_id());

ALTER TABLE sign_in_terminal ENABLE ROW LEVEL SECURITY;
ALTER TABLE sign_in_terminal FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON sign_in_terminal USING (org_id = current_org_id());

GRANT SELECT, INSERT, DELETE ON harness_account TO gremlet_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON account_presence TO gremlet_app;
GRANT SELECT, INSERT ON account_acknowledgement TO gremlet_app;
GRANT SELECT, INSERT ON sign_in_terminal TO gremlet_app;
GRANT UPDATE (opened_at) ON sign_in_terminal TO gremlet_app;
GRANT UPDATE (settings) ON organization TO gremlet_app;
