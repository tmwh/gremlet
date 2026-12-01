-- Asks, approvals, and gates (architecture sections 3.8, 9.5, and 9.12, ADR-0037, WP-20).
--
-- An ask is a question, a secret, or a manual step a team's run puts to the issue's responsible
-- member; it holds an ask wait on the issue, so the run ends needing a person and the answer
-- wakes the issue. An approval stores one exact call a team made while its gate was on, or a
-- harness permission prompt: the arguments, a hash of their canonical form, the definition
-- hash of the tool, and an expiry the server sets. Approved, the stored call runs once,
-- unchanged, as the team; refused or expired, it never runs. Gate settings are rows per
-- organization, project, and team; the most specific wins, and a gate without a row is on.
CREATE TABLE ask (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    run_id uuid,
    team_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('question', 'secret', 'manual_step')),
    prompt text NOT NULL CHECK (length(prompt) BETWEEN 1 AND 4000),
    options jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(options) = 'array'),
    secret_name text CHECK (secret_name ~ '^[A-Za-z_][A-Za-z0-9_]{0,127}$'),
    command text CHECK (length(command) BETWEEN 1 AND 4000),
    state text NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'answered', 'withdrawn')),
    answer jsonb,
    answered_by_member_id uuid,
    answered_at timestamptz,
    replaced_by_ask_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    closed_at timestamptz,
    UNIQUE (org_id, id),
    CHECK ((kind = 'secret') = (secret_name IS NOT NULL)),
    CHECK ((state = 'answered') = (answered_at IS NOT NULL)),
    CHECK ((state = 'open') = (closed_at IS NULL)),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, run_id) REFERENCES run (org_id, id),
    FOREIGN KEY (org_id, team_id) REFERENCES team (org_id, id),
    FOREIGN KEY (org_id, answered_by_member_id) REFERENCES member (org_id, id),
    FOREIGN KEY (org_id, replaced_by_ask_id) REFERENCES ask (org_id, id)
);

CREATE INDEX ask_issue_idx ON ask (issue_id, created_at DESC);
CREATE INDEX ask_open_idx ON ask (org_id, created_at DESC) WHERE state = 'open';

CREATE TABLE approval (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    run_id uuid,
    requested_by_team_id uuid NOT NULL,
    requested_by_agent_id uuid,
    requested_by_agent text NOT NULL CHECK (length(requested_by_agent) BETWEEN 1 AND 200),
    gate text CHECK (gate IN (
        'hire', 'permission_change', 'delete', 'spend', 'merge', 'publish', 'external_message',
        'deploy', 'harness_permission'
    )),
    operation text NOT NULL CHECK (length(operation) BETWEEN 1 AND 200),
    arguments jsonb NOT NULL,
    arguments_hash text NOT NULL CHECK (arguments_hash ~ '^[0-9a-f]{64}$'),
    definition_hash text NOT NULL CHECK (definition_hash ~ '^[0-9a-f]{64}$'),
    summary text NOT NULL CHECK (length(summary) BETWEEN 1 AND 1000),
    state text NOT NULL DEFAULT 'pending' CHECK (state IN (
        'pending', 'approved', 'rejected', 'expired', 'executed', 'failed'
    )),
    expires_at timestamptz NOT NULL,
    decided_by_member_id uuid,
    decided_at timestamptz,
    note text CHECK (length(note) <= 2000),
    result jsonb,
    finished_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id),
    CHECK ((state IN ('pending', 'expired')) = (decided_at IS NULL)),
    CHECK ((decided_at IS NULL) = (decided_by_member_id IS NULL)),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, run_id) REFERENCES run (org_id, id),
    FOREIGN KEY (org_id, requested_by_team_id) REFERENCES team (org_id, id),
    FOREIGN KEY (org_id, decided_by_member_id) REFERENCES member (org_id, id)
);

-- The same call on the same issue is one card while it is pending.
CREATE UNIQUE INDEX approval_pending_call_idx ON approval (issue_id, operation, arguments_hash)
    WHERE state = 'pending';
CREATE INDEX approval_issue_idx ON approval (issue_id, created_at DESC);
CREATE INDEX approval_open_idx ON approval (org_id, expires_at) WHERE state IN ('pending', 'approved');

CREATE TABLE gate_policy (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    scope text NOT NULL CHECK (scope IN ('organization', 'project', 'team')),
    project_id uuid,
    team_id uuid,
    gate text NOT NULL CHECK (gate IN (
        'hire', 'permission_change', 'delete', 'spend', 'merge', 'publish', 'external_message',
        'deploy', 'harness_permission'
    )),
    mode text NOT NULL CHECK (mode IN ('on', 'off')),
    updated_by_member_id uuid,
    updated_at timestamptz NOT NULL DEFAULT now(),
    CHECK (
        (scope = 'organization' AND project_id IS NULL AND team_id IS NULL)
        OR (scope = 'project' AND project_id IS NOT NULL AND team_id IS NULL)
        OR (scope = 'team' AND team_id IS NOT NULL AND project_id IS NULL)
    ),
    FOREIGN KEY (org_id, project_id) REFERENCES project (org_id, id),
    FOREIGN KEY (org_id, team_id) REFERENCES team (org_id, id),
    FOREIGN KEY (org_id, updated_by_member_id) REFERENCES member (org_id, id)
);

CREATE UNIQUE INDEX gate_policy_scope_idx
    ON gate_policy (org_id, scope, (coalesce(project_id, team_id, org_id)), gate);

DO $$
DECLARE
    name text;
BEGIN
    FOREACH name IN ARRAY ARRAY['ask', 'approval', 'gate_policy'] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', name);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', name);
        EXECUTE format('CREATE POLICY tenant ON %I USING (org_id = current_org_id())', name);
        EXECUTE format('GRANT SELECT, INSERT, UPDATE ON %I TO gremlet_app', name);
    END LOOP;
END
$$;
