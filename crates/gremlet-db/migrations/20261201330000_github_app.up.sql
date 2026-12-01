-- The instance's GitHub App and its installations (GIT-1; architecture sections 10.5 and 14.2).
--
-- instance_secret holds the instance's own secrets, sealed under a key derived from the master
-- key: the App's private key, webhook secret, and OAuth client secret. Only the platform's own
-- connection reads it; no operation returns a value.
--
-- github_app is the one App of the instance, created through GitHub's manifest flow.
-- github_setup_state holds the hash of a single-use state for that flow and for an
-- installation, which the browser carries through GitHub and back; it is read before any
-- organization is known, like instance.
--
-- github_installation records an installation of the App and the one organization that
-- connected it. git_credential_grant records each installation token minted for a run attempt,
-- without the token.

CREATE TABLE instance_secret (
    name text PRIMARY KEY CHECK (name ~ '^[a-z][a-z_.]{0,99}$'),
    ciphertext bytea NOT NULL CHECK (length(ciphertext) >= 16),
    nonce bytea NOT NULL CHECK (length(nonce) = 24),
    master_key_id bytea NOT NULL CHECK (length(master_key_id) = 32),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE github_app (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    app_id bigint NOT NULL CHECK (app_id > 0),
    slug text NOT NULL CHECK (length(slug) BETWEEN 1 AND 100),
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    client_id text NOT NULL CHECK (length(client_id) BETWEEN 1 AND 100),
    html_url text NOT NULL CHECK (length(html_url) BETWEEN 1 AND 2000),
    owner_login text NOT NULL CHECK (length(owner_login) BETWEEN 1 AND 100),
    created_by_user_id uuid REFERENCES app_user (id),
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE github_setup_state (
    state_hash bytea PRIMARY KEY CHECK (length(state_hash) = 32),
    purpose text NOT NULL CHECK (purpose IN ('manifest', 'install')),
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    member_id uuid NOT NULL,
    user_id uuid NOT NULL REFERENCES app_user (id) ON DELETE CASCADE,
    expires_at timestamptz NOT NULL,
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id) ON DELETE CASCADE
);
CREATE INDEX github_setup_state_expires_at_idx ON github_setup_state (expires_at);

CREATE TABLE github_installation (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    installation_id bigint NOT NULL UNIQUE CHECK (installation_id > 0),
    account_login text NOT NULL CHECK (length(account_login) BETWEEN 1 AND 100),
    account_type text NOT NULL CHECK (length(account_type) BETWEEN 1 AND 40),
    repository_selection text NOT NULL CHECK (repository_selection IN ('all', 'selected')),
    connected_by_member_id uuid,
    suspended_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id),
    FOREIGN KEY (org_id, connected_by_member_id) REFERENCES member (org_id, id)
);
CREATE UNIQUE INDEX github_installation_org_account_key
    ON github_installation (org_id, lower(account_login));

CREATE TABLE git_credential_grant (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    run_id uuid NOT NULL,
    attempt integer NOT NULL CHECK (attempt >= 1),
    repository_id uuid NOT NULL,
    installation_id uuid NOT NULL,
    permission text NOT NULL CHECK (permission IN ('read', 'write')),
    expires_at timestamptz NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (org_id, run_id) REFERENCES run (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, installation_id) REFERENCES github_installation (org_id, id)
        ON DELETE CASCADE
);
CREATE INDEX git_credential_grant_run_idx ON git_credential_grant (run_id, attempt);

ALTER TABLE github_installation ENABLE ROW LEVEL SECURITY;
ALTER TABLE github_installation FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON github_installation USING (org_id = current_org_id());

ALTER TABLE git_credential_grant ENABLE ROW LEVEL SECURITY;
ALTER TABLE git_credential_grant FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON git_credential_grant USING (org_id = current_org_id());

GRANT SELECT ON github_app TO gremlet_app;
GRANT SELECT, INSERT ON github_installation TO gremlet_app;
GRANT UPDATE (account_login, account_type, repository_selection, suspended_at, updated_at)
    ON github_installation TO gremlet_app;
GRANT SELECT, INSERT ON git_credential_grant TO gremlet_app;
