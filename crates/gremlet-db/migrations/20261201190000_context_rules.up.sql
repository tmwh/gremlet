-- Context rules (architecture section 20.3): every rule and memory entry is one context_item
-- owned by the organization, a project, a team, or a member, with immutable versions; the
-- compiled bundle of a run is stored once by its hash and named by the run's attempt.
--
-- A version keeps its body in the row, capped at 32 KiB (section 20.4), until owner Drives
-- exist to hold it. Rollback writes a new version with an earlier one's content.

CREATE TABLE context_item (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    kind text NOT NULL CHECK (kind IN ('rule', 'memory')),
    owner_type text NOT NULL CHECK (owner_type IN ('organization', 'project', 'team', 'member')),
    project_id uuid,
    team_id uuid,
    member_id uuid,
    key text NOT NULL CHECK (key ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND length(key) <= 60),
    source text NOT NULL DEFAULT 'platform' CHECK (source IN ('platform')),
    current_version integer NOT NULL DEFAULT 1 CHECK (current_version > 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    UNIQUE (org_id, id),
    CHECK (
        (owner_type = 'organization' AND project_id IS NULL AND team_id IS NULL AND member_id IS NULL)
        OR (owner_type = 'project' AND project_id IS NOT NULL AND team_id IS NULL AND member_id IS NULL)
        OR (owner_type = 'team' AND project_id IS NULL AND team_id IS NOT NULL AND member_id IS NULL)
        OR (owner_type = 'member' AND project_id IS NULL AND team_id IS NULL AND member_id IS NOT NULL)
    ),
    FOREIGN KEY (org_id, project_id) REFERENCES project (org_id, id),
    FOREIGN KEY (org_id, team_id) REFERENCES team (org_id, id),
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id)
);

-- One item per key, kind, and owner, archived or not: writing an archived key restores it.
CREATE UNIQUE INDEX context_item_owner_key ON context_item
    (org_id, owner_type, coalesce(project_id, team_id, member_id, org_id), kind, key);
CREATE INDEX context_item_project_id_idx ON context_item (project_id) WHERE project_id IS NOT NULL;
CREATE INDEX context_item_team_id_idx ON context_item (team_id) WHERE team_id IS NOT NULL;
CREATE INDEX context_item_member_id_idx ON context_item (member_id) WHERE member_id IS NOT NULL;

CREATE TABLE context_item_version (
    org_id uuid NOT NULL REFERENCES organization (id),
    item_id uuid NOT NULL,
    version integer NOT NULL CHECK (version > 0),
    description text NOT NULL CHECK (
        length(description) BETWEEN 1 AND 200 AND strpos(description, E'\n') = 0
    ),
    selector jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(selector) = 'object'),
    load_mode text NOT NULL CHECK (load_mode IN ('always', 'index', 'trigger')),
    enabled boolean NOT NULL DEFAULT true,
    body text NOT NULL CHECK (octet_length(body) <= 32768),
    restored_from_version integer CHECK (restored_from_version > 0),
    author_member_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (item_id, version),
    FOREIGN KEY (org_id, item_id) REFERENCES context_item (org_id, id),
    FOREIGN KEY (org_id, author_member_id) REFERENCES member (org_id, id)
);

CREATE TABLE context_bundle (
    org_id uuid NOT NULL REFERENCES organization (id),
    hash bytea NOT NULL CHECK (length(hash) = 32),
    team_id uuid NOT NULL,
    content jsonb NOT NULL,
    size_bytes integer NOT NULL CHECK (size_bytes >= 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (org_id, hash),
    FOREIGN KEY (org_id, team_id) REFERENCES team (org_id, id)
);

ALTER TABLE run_attempt
    ADD COLUMN context_bundle_hash bytea,
    ADD FOREIGN KEY (org_id, context_bundle_hash) REFERENCES context_bundle (org_id, hash);

ALTER TABLE context_item ENABLE ROW LEVEL SECURITY;
ALTER TABLE context_item FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON context_item USING (org_id = current_org_id());

ALTER TABLE context_item_version ENABLE ROW LEVEL SECURITY;
ALTER TABLE context_item_version FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON context_item_version USING (org_id = current_org_id());

ALTER TABLE context_bundle ENABLE ROW LEVEL SECURITY;
ALTER TABLE context_bundle FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON context_bundle USING (org_id = current_org_id());

GRANT SELECT, INSERT, UPDATE ON context_item TO gremlet_app;
GRANT SELECT, INSERT ON context_item_version, context_bundle TO gremlet_app;
