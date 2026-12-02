-- What a run of a writing team changed in its issue's workspace, as the worker reported it at
-- the run's end (architecture section 6.5, WP-21): per checkout the branch, its base, the
-- commits since the base, and the committed and uncommitted files. The platform keeps it so
-- that an issue's changes are readable while the worker is offline, the workspace is parked,
-- or it was released. A report for the same attempt replaces the earlier one.
CREATE TABLE workspace_change (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    run_id uuid NOT NULL,
    attempt integer NOT NULL CHECK (attempt > 0),
    worker_id uuid,
    -- The checkouts as the issue.changes operation returns them, without the diff text.
    repositories jsonb NOT NULL CHECK (jsonb_typeof(repositories) = 'array'),
    reported_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id),
    UNIQUE (run_id, attempt),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (run_id, attempt) REFERENCES run_attempt (run_id, attempt),
    FOREIGN KEY (org_id, worker_id) REFERENCES worker (org_id, id) ON DELETE SET NULL (worker_id)
);

CREATE INDEX workspace_change_issue_idx ON workspace_change (issue_id, reported_at DESC);

-- The diff of one file of a report, bounded at 256 KiB.
CREATE TABLE workspace_change_diff (
    org_id uuid NOT NULL,
    change_id uuid NOT NULL,
    repository_id text NOT NULL,
    scope text NOT NULL CHECK (scope IN ('committed', 'uncommitted')),
    path text NOT NULL,
    diff text NOT NULL CHECK (octet_length(diff) <= 262144),
    PRIMARY KEY (change_id, repository_id, scope, path),
    FOREIGN KEY (org_id, change_id) REFERENCES workspace_change (org_id, id) ON DELETE CASCADE
);

ALTER TABLE workspace_change ENABLE ROW LEVEL SECURITY;
ALTER TABLE workspace_change FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON workspace_change USING (org_id = current_org_id());

ALTER TABLE workspace_change_diff ENABLE ROW LEVEL SECURITY;
ALTER TABLE workspace_change_diff FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON workspace_change_diff USING (org_id = current_org_id());

GRANT SELECT, INSERT, DELETE ON workspace_change, workspace_change_diff TO gremlet_app;
