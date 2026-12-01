-- Envelope encryption and secrets (architecture section 10.5, ADR-0020, ADR-0038).
--
-- master_key_check records which master key this database was set up with, so a server
-- started with another key stops at once instead of failing on the first decryption.
-- It is instance data, read before any organization is known, like instance.
--
-- organization_key holds every version of each organization's data key, wrapped under
-- the master key; the newest version seals, every version opens. secret holds named
-- values scoped to the organization, a project, a member, or an issue, sealed under the
-- organization's data key. Both are tenant data under the forced tenant policy.

CREATE TABLE master_key_check (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    key_id bytea NOT NULL CHECK (length(key_id) = 32),
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE organization_key (
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    version integer NOT NULL CHECK (version >= 1),
    wrapped_key bytea NOT NULL CHECK (length(wrapped_key) = 48),
    nonce bytea NOT NULL CHECK (length(nonce) = 24),
    master_key_id bytea NOT NULL CHECK (length(master_key_id) = 32),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (org_id, version)
);

CREATE TABLE secret (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    scope text NOT NULL CHECK (scope IN ('organization', 'project', 'member', 'issue')),
    project_id uuid,
    member_id uuid,
    issue_id uuid,
    name text NOT NULL CHECK (name ~ '^[A-Za-z_][A-Za-z0-9_]{0,127}$'),
    ciphertext bytea NOT NULL CHECK (length(ciphertext) >= 16),
    nonce bytea NOT NULL CHECK (length(nonce) = 24),
    key_version integer NOT NULL CHECK (key_version >= 1),
    created_by_member_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    last_used_at timestamptz,
    UNIQUE (org_id, id),
    CHECK (
        (scope = 'organization' AND project_id IS NULL AND member_id IS NULL AND issue_id IS NULL)
        OR (scope = 'project' AND project_id IS NOT NULL AND member_id IS NULL AND issue_id IS NULL)
        OR (scope = 'member' AND member_id IS NOT NULL AND project_id IS NULL AND issue_id IS NULL)
        OR (scope = 'issue' AND issue_id IS NOT NULL AND project_id IS NULL AND member_id IS NULL)
    ),
    FOREIGN KEY (org_id, project_id) REFERENCES project (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, key_version) REFERENCES organization_key (org_id, version),
    FOREIGN KEY (org_id, created_by_member_id) REFERENCES member (org_id, id)
);

-- One value per name in each scope.
CREATE UNIQUE INDEX secret_scope_name_key
    ON secret (org_id, scope, (coalesce(project_id, member_id, issue_id)), name) NULLS NOT DISTINCT;
CREATE INDEX secret_project_id_idx ON secret (project_id) WHERE project_id IS NOT NULL;
CREATE INDEX secret_member_id_idx ON secret (member_id) WHERE member_id IS NOT NULL;
CREATE INDEX secret_issue_id_idx ON secret (issue_id) WHERE issue_id IS NOT NULL;

ALTER TABLE organization_key ENABLE ROW LEVEL SECURITY;
ALTER TABLE organization_key FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON organization_key USING (org_id = current_org_id());

ALTER TABLE secret ENABLE ROW LEVEL SECURITY;
ALTER TABLE secret FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON secret USING (org_id = current_org_id());

-- Data keys are never changed or removed while an organization exists: a lost version
-- would make what it sealed unreadable.
GRANT SELECT, INSERT ON organization_key TO gremlet_app;
GRANT SELECT, INSERT, DELETE ON secret TO gremlet_app;
GRANT UPDATE (ciphertext, nonce, key_version, updated_at, last_used_at) ON secret TO gremlet_app;
