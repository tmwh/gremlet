-- The workspace policy (architecture section 7.7, ADR-0035): set on a project, with
-- overrides per worker and per team. A team's setting wins over a worker's, and a
-- worker's over the project's; null fields inherit. Sparse paths add up instead.
ALTER TABLE worker ADD CONSTRAINT worker_org_id_id_key UNIQUE (org_id, id);

CREATE TABLE workspace_policy (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    project_id uuid NOT NULL,
    team_id uuid,
    worker_id uuid,
    mode text CHECK (mode IN ('worktree', 'clone', 'shared', 'existing')),
    fetch_shape text CHECK (fetch_shape IN ('full', 'blobless', 'shallow')),
    fetch_depth integer CHECK (fetch_depth BETWEEN 1 AND 1000000),
    sparse_paths text[] NOT NULL DEFAULT '{}' CHECK (cardinality(sparse_paths) <= 200),
    repositories jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(repositories) = 'array'),
    max_workspaces integer CHECK (max_workspaces BETWEEN 1 AND 10000),
    disk_budget_bytes bigint CHECK (disk_budget_bytes >= 1),
    after_issue text CHECK (after_issue IN ('remove', 'keep_warm')),
    keep_warm integer CHECK (keep_warm BETWEEN 0 AND 100),
    ignored_files text CHECK (ignored_files IN ('keep', 'clean')),
    max_cold_wait_seconds integer CHECK (max_cold_wait_seconds BETWEEN 0 AND 86400),
    set_by_member_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    CHECK (team_id IS NULL OR worker_id IS NULL),
    FOREIGN KEY (org_id, project_id) REFERENCES project (org_id, id),
    FOREIGN KEY (team_id, project_id) REFERENCES team (id, project_id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, worker_id) REFERENCES worker (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, set_by_member_id) REFERENCES member (org_id, id)
);

CREATE UNIQUE INDEX workspace_policy_project_key ON workspace_policy (project_id)
    WHERE team_id IS NULL AND worker_id IS NULL;
CREATE UNIQUE INDEX workspace_policy_team_key ON workspace_policy (project_id, team_id)
    WHERE team_id IS NOT NULL;
CREATE UNIQUE INDEX workspace_policy_worker_key ON workspace_policy (project_id, worker_id)
    WHERE worker_id IS NOT NULL;

ALTER TABLE workspace_policy ENABLE ROW LEVEL SECURITY;
ALTER TABLE workspace_policy FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON workspace_policy USING (org_id = current_org_id());

-- What each worker holds, from its heartbeats, so placement can prefer a worker that
-- already has a project's repository (section 7.7). Matched to project_repository by URL.
CREATE TABLE worker_repository (
    org_id uuid NOT NULL REFERENCES organization (id),
    worker_id uuid NOT NULL,
    remote_url text NOT NULL CHECK (length(remote_url) BETWEEN 1 AND 2000),
    fetch_shape text NOT NULL CHECK (fetch_shape IN ('full', 'blobless', 'shallow')),
    size_bytes bigint NOT NULL CHECK (size_bytes >= 0),
    last_fetch_at timestamptz,
    clone_millis bigint NOT NULL DEFAULT 0 CHECK (clone_millis >= 0),
    warm_checkout boolean NOT NULL DEFAULT false,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (worker_id, remote_url),
    FOREIGN KEY (org_id, worker_id) REFERENCES worker (org_id, id) ON DELETE CASCADE
);

CREATE INDEX worker_repository_remote_url ON worker_repository (org_id, remote_url);

ALTER TABLE worker_repository ENABLE ROW LEVEL SECURITY;
ALTER TABLE worker_repository FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON worker_repository USING (org_id = current_org_id());

GRANT SELECT, INSERT, UPDATE, DELETE ON workspace_policy, worker_repository TO gremlet_app;
