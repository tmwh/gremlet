-- Company structure (architecture section 8.4): projects with their keys and
-- repositories, the tree of teams, and each team's agents, grants, and revisions.
--
-- Every table is tenant data under the forced tenant policy. Composite foreign keys
-- on (org_id, id) keep every reference inside one organization. The issue counter
-- stays on organization until the migration that gives issues a project (WP-02).

CREATE TABLE project (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    key text NOT NULL CHECK (key ~ '^[A-Z][A-Z0-9]{0,9}$'),
    next_issue_number bigint NOT NULL DEFAULT 1 CHECK (next_issue_number > 0),
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    instructions text NOT NULL DEFAULT '',
    default_pool text CHECK (length(default_pool) BETWEEN 1 AND 100),
    visibility text NOT NULL DEFAULT 'organization' CHECK (visibility IN ('organization', 'private')),
    settings jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(settings) = 'object'),
    created_by_member_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    UNIQUE (org_id, id),
    UNIQUE (org_id, key),
    FOREIGN KEY (org_id, created_by_member_id) REFERENCES member (org_id, id)
);

-- Every key a project has had: a key is never reused in the organization, and an
-- issue key with a former prefix keeps resolving (ISS-1).
CREATE TABLE project_key (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    project_id uuid NOT NULL,
    key text NOT NULL CHECK (key ~ '^[A-Z][A-Z0-9]{0,9}$'),
    created_at timestamptz NOT NULL DEFAULT now(),
    retired_at timestamptz,
    UNIQUE (org_id, key),
    FOREIGN KEY (org_id, project_id) REFERENCES project (org_id, id)
);

CREATE INDEX project_key_project_id_idx ON project_key (project_id);
CREATE UNIQUE INDEX project_key_current_key ON project_key (project_id) WHERE retired_at IS NULL;

CREATE TABLE project_repository (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    project_id uuid NOT NULL,
    provider text NOT NULL CHECK (provider IN ('github', 'git')),
    remote_url text NOT NULL CHECK (length(remote_url) BETWEEN 1 AND 2000),
    github_repository_id bigint,
    default_branch text NOT NULL DEFAULT 'main' CHECK (length(default_branch) BETWEEN 1 AND 255),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (project_id, remote_url),
    FOREIGN KEY (org_id, project_id) REFERENCES project (org_id, id)
);

CREATE TABLE team (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    project_id uuid NOT NULL,
    parent_team_id uuid,
    reports_to_member_id uuid,
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    slug text NOT NULL CHECK (slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND length(slug) <= 60),
    purpose text NOT NULL DEFAULT '',
    harness text NOT NULL CHECK (harness IN ('claude_code', 'codex', 'oh_my_pi')),
    harness_version_pin text CHECK (length(harness_version_pin) BETWEEN 1 AND 100),
    disciplines text[] NOT NULL DEFAULT '{}',
    instructions text NOT NULL DEFAULT '',
    repo_access text NOT NULL DEFAULT 'none' CHECK (repo_access IN ('write', 'read', 'none')),
    origin text NOT NULL DEFAULT 'standing' CHECK (origin IN ('standing', 'on_demand')),
    target_worker_id uuid REFERENCES worker (id),
    target_pool text CHECK (length(target_pool) BETWEEN 1 AND 100),
    responsible_member_id uuid NOT NULL,
    visibility text NOT NULL DEFAULT 'organization' CHECK (visibility IN ('organization', 'private')),
    settings jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(settings) = 'object'),
    config_revision bigint NOT NULL DEFAULT 1 CHECK (config_revision > 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    dismissed_at timestamptz,
    archived_at timestamptz,
    UNIQUE (org_id, id),
    UNIQUE (id, project_id),
    UNIQUE (project_id, slug),
    CHECK ((parent_team_id IS NULL) <> (reports_to_member_id IS NULL)),
    CHECK (target_worker_id IS NULL OR target_pool IS NULL),
    FOREIGN KEY (org_id, project_id) REFERENCES project (org_id, id),
    FOREIGN KEY (org_id, parent_team_id) REFERENCES team (org_id, id),
    FOREIGN KEY (org_id, reports_to_member_id) REFERENCES member (org_id, id),
    FOREIGN KEY (org_id, responsible_member_id) REFERENCES member (org_id, id)
);

CREATE INDEX team_parent_team_id_idx ON team (parent_team_id);

-- The org chart is a tree no deeper than 16 levels (architecture section 8.4). The
-- operations that change a parent lock the team and its new ancestors in id order, so
-- two concurrent moves cannot each pass this check and still form a cycle together.
CREATE FUNCTION team_check_tree() RETURNS trigger
LANGUAGE plpgsql
AS $$
DECLARE
    above int;
    below int := 0;
BEGIN
    IF NEW.parent_team_id IS NULL THEN
        RETURN NEW;
    END IF;
    IF NEW.parent_team_id = NEW.id THEN
        RAISE EXCEPTION 'team tree: a team cannot report to itself' USING ERRCODE = 'check_violation';
    END IF;
    WITH RECURSIVE up AS (
        SELECT id, parent_team_id, 1 AS n FROM team WHERE id = NEW.parent_team_id
        UNION ALL
        SELECT t.id, t.parent_team_id, up.n + 1 FROM team t JOIN up ON t.id = up.parent_team_id WHERE up.n < 32
    )
    SELECT coalesce(max(n), 0) INTO above FROM up;
    IF EXISTS (
        WITH RECURSIVE up AS (
            SELECT id, parent_team_id, 1 AS n FROM team WHERE id = NEW.parent_team_id
            UNION ALL
            SELECT t.id, t.parent_team_id, up.n + 1 FROM team t JOIN up ON t.id = up.parent_team_id WHERE up.n < 32
        )
        SELECT 1 FROM up WHERE id = NEW.id
    ) THEN
        RAISE EXCEPTION 'team tree: this move would make a team report to its own subordinate'
            USING ERRCODE = 'check_violation';
    END IF;
    IF TG_OP = 'UPDATE' THEN
        WITH RECURSIVE down AS (
            SELECT id, 1 AS n FROM team WHERE parent_team_id = NEW.id
            UNION ALL
            SELECT t.id, down.n + 1 FROM team t JOIN down ON t.parent_team_id = down.id WHERE down.n < 32
        )
        SELECT coalesce(max(n), 0) INTO below FROM down;
    END IF;
    IF above + 1 + below > 16 THEN
        RAISE EXCEPTION 'team tree: the tree would be % levels deep; the limit is 16', above + 1 + below
            USING ERRCODE = 'check_violation';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER team_check_tree
    BEFORE INSERT OR UPDATE OF parent_team_id ON team
    FOR EACH ROW EXECUTE FUNCTION team_check_tree();

CREATE TABLE agent (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    team_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('lead', 'subagent')),
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    handle text NOT NULL CHECK (handle ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND length(handle) <= 60),
    avatar_seed text NOT NULL CHECK (length(avatar_seed) BETWEEN 1 AND 64),
    role_description text NOT NULL DEFAULT '',
    instructions text NOT NULL DEFAULT '',
    model text CHECK (length(model) BETWEEN 1 AND 200),
    effort text CHECK (length(effort) BETWEEN 1 AND 32),
    tools text[],
    repo_access text CHECK (repo_access IN ('write', 'read', 'none')),
    position integer NOT NULL DEFAULT 0 CHECK (position >= 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    UNIQUE (team_id, handle),
    FOREIGN KEY (org_id, team_id) REFERENCES team (org_id, id)
);

CREATE UNIQUE INDEX agent_team_lead_key ON agent (team_id) WHERE kind = 'lead' AND archived_at IS NULL;

CREATE TABLE team_grant (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    team_id uuid NOT NULL,
    capability text NOT NULL CHECK (capability ~ '^[a-z_]+(\.[a-z_]+)?$'),
    scope text NOT NULL DEFAULT '' CHECK (length(scope) <= 200),
    UNIQUE (team_id, capability, scope),
    FOREIGN KEY (org_id, team_id) REFERENCES team (org_id, id)
);

CREATE TABLE team_revision (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    team_id uuid NOT NULL,
    revision bigint NOT NULL CHECK (revision > 0),
    snapshot jsonb NOT NULL,
    author_member_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (team_id, revision),
    FOREIGN KEY (org_id, team_id) REFERENCES team (org_id, id),
    FOREIGN KEY (org_id, author_member_id) REFERENCES member (org_id, id)
);

ALTER TABLE project ENABLE ROW LEVEL SECURITY;
ALTER TABLE project FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON project USING (org_id = current_org_id());

ALTER TABLE project_key ENABLE ROW LEVEL SECURITY;
ALTER TABLE project_key FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON project_key USING (org_id = current_org_id());

ALTER TABLE project_repository ENABLE ROW LEVEL SECURITY;
ALTER TABLE project_repository FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON project_repository USING (org_id = current_org_id());

ALTER TABLE team ENABLE ROW LEVEL SECURITY;
ALTER TABLE team FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON team USING (org_id = current_org_id());

ALTER TABLE agent ENABLE ROW LEVEL SECURITY;
ALTER TABLE agent FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON agent USING (org_id = current_org_id());

ALTER TABLE team_grant ENABLE ROW LEVEL SECURITY;
ALTER TABLE team_grant FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON team_grant USING (org_id = current_org_id());

ALTER TABLE team_revision ENABLE ROW LEVEL SECURITY;
ALTER TABLE team_revision FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON team_revision USING (org_id = current_org_id());

GRANT SELECT, INSERT, UPDATE ON project, team, agent TO gremlet_app;
GRANT SELECT, INSERT, UPDATE ON project_key TO gremlet_app;
GRANT SELECT, INSERT, DELETE ON project_repository, team_grant TO gremlet_app;
GRANT SELECT, INSERT ON team_revision TO gremlet_app;
