-- Staffing (WP-25; architecture section 9.11, ORG-8 to ORG-15, TEAM-19): hiring policies at
-- organization, project, and team scope; budgets carved along the tree and the subtree ceiling
-- they are carved from; hire requests; and the one predicate for what a managing team may do
-- below itself.

CREATE TABLE hiring_policy (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    scope_type text NOT NULL CHECK (scope_type IN ('organization', 'project', 'team')),
    scope_id uuid NOT NULL,
    -- Every limit is nullable: null leaves it to the broader scopes.
    mode text CHECK (mode IN ('off', 'propose', 'automatic')),
    accepts_hires boolean,
    max_on_demand_teams integer CHECK (max_on_demand_teams >= 0),
    max_depth integer CHECK (max_depth BETWEEN 1 AND 16),
    max_hires_per_period integer CHECK (max_hires_per_period >= 0),
    hires_period text CHECK (hires_period IN ('day', 'week', 'month')),
    -- The largest budget one hire may carve, by metric: {"tokens": 1000000, "cost": 20}.
    max_budget_per_hire jsonb CHECK (jsonb_typeof(max_budget_per_hire) = 'object'),
    approver_member_id uuid,
    idle_dismiss_after_seconds integer CHECK (idle_dismiss_after_seconds > 0),
    updated_by_member_id uuid,
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, scope_type, scope_id),
    CHECK (scope_type <> 'organization' OR scope_id = org_id),
    -- The managing team's mode decides (D62); a project only says whether it takes hires.
    CHECK (scope_type = 'project' OR accepts_hires IS NULL),
    CHECK (scope_type <> 'project' OR (mode IS NULL AND idle_dismiss_after_seconds IS NULL)),
    CHECK ((max_hires_per_period IS NULL) = (hires_period IS NULL)),
    FOREIGN KEY (org_id, approver_member_id) REFERENCES member (org_id, id),
    FOREIGN KEY (org_id, updated_by_member_id) REFERENCES member (org_id, id)
);

-- A subtree budget is a ceiling on a team and every team below it; a hired team's budget is
-- carved from its managing team's ceiling, else from the project's budget (ORG-14, D62).
ALTER TABLE budget DROP CONSTRAINT budget_scope_type_check;
ALTER TABLE budget ADD CONSTRAINT budget_scope_type_check
    CHECK (scope_type IN ('organization', 'project', 'team', 'issue', 'subtree'));
ALTER TABLE budget ADD COLUMN carved_from_budget_id uuid;
ALTER TABLE budget ADD CONSTRAINT budget_carved_from_fk
    FOREIGN KEY (org_id, carved_from_budget_id) REFERENCES budget (org_id, id);
ALTER TABLE budget ADD CONSTRAINT budget_carved_team_only
    CHECK (carved_from_budget_id IS NULL OR scope_type = 'team');
CREATE INDEX budget_carved_from_idx ON budget (carved_from_budget_id)
    WHERE carved_from_budget_id IS NOT NULL AND archived_at IS NULL;

CREATE TABLE hire_request (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    managing_team_id uuid NOT NULL,
    -- The key of the child entry, in the managing team's template version, that the hire
    -- instantiates (WP-24); the template and version it names are resolved at submit.
    child_key text NOT NULL CHECK (child_key ~ '^[a-z0-9][a-z0-9-]{0,62}$'),
    issue_id uuid,
    state text NOT NULL DEFAULT 'draft'
        CHECK (state IN ('draft', 'pending', 'ready', 'denied', 'withdrawn', 'failed')),
    -- What the hire carves for the new team: [{"metric", "period", "limit"}].
    budgets jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(budgets) = 'array'),
    -- The caller, the child entry, and the issue: a retried draft is the same request.
    dedupe_key text NOT NULL,
    -- The resolved result of the hire, stored at submit and rendered unchanged on the card.
    preview jsonb,
    refusal jsonb,
    approval_id uuid,
    ask_id uuid,
    created_team_id uuid,
    revived boolean NOT NULL DEFAULT false,
    requested_by_member_id uuid,
    requested_by_agent text,
    submitted_at timestamptz,
    decided_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id),
    UNIQUE (org_id, dedupe_key),
    CHECK (state <> 'ready' OR created_team_id IS NOT NULL),
    FOREIGN KEY (org_id, managing_team_id) REFERENCES team (org_id, id),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, created_team_id) REFERENCES team (org_id, id),
    FOREIGN KEY (org_id, approval_id) REFERENCES approval (org_id, id),
    FOREIGN KEY (org_id, ask_id) REFERENCES ask (org_id, id),
    FOREIGN KEY (org_id, requested_by_member_id) REFERENCES member (org_id, id)
);

CREATE INDEX hire_request_managing_team_idx ON hire_request (managing_team_id, created_at);

ALTER TABLE team ADD COLUMN hire_request_id uuid;
ALTER TABLE team ADD CONSTRAINT team_hire_request_fk
    FOREIGN KEY (org_id, hire_request_id) REFERENCES hire_request (org_id, id);

-- A team and every team above it, with how far up each is (0 for the team itself), to the
-- depth cap.
CREATE FUNCTION team_lineage(team_id uuid)
RETURNS TABLE (id uuid, depth integer)
LANGUAGE sql STABLE
AS $$
    WITH RECURSIVE up AS (
        SELECT t.id, t.parent_team_id, 0 AS depth FROM team t WHERE t.id = team_id
        UNION ALL
        SELECT t.id, t.parent_team_id, up.depth + 1 FROM team t JOIN up ON t.id = up.parent_team_id
        WHERE up.depth < 16
    )
    SELECT up.id, up.depth FROM up
$$;

-- Whether a managing team may take this action on a team below it (TEAM-19). The list is fixed:
-- grants, harness, responsible member, and reporting line are not in it, so no ancestor can
-- change them. The walk follows parent_team_id across projects, to the depth cap.
CREATE FUNCTION subtree_allows(caller_team uuid, target_team uuid, action text)
RETURNS boolean
LANGUAGE sql STABLE
AS $$
    SELECT action IN ('issue.create', 'issue.assign', 'issue.read', 'session.read',
            'comment.create', 'run.pause', 'run.resume', 'team.dismiss', 'budget.carve',
            'budget.reclaim')
        AND caller_team IS DISTINCT FROM target_team
        AND (action <> 'team.dismiss'
            OR EXISTS (SELECT 1 FROM team WHERE id = target_team AND origin = 'on_demand'))
        AND EXISTS (
            SELECT 1 FROM team_lineage(target_team) l WHERE l.id = caller_team AND l.depth > 0
        )
$$;

DO $$
DECLARE
    name text;
BEGIN
    FOREACH name IN ARRAY ARRAY['hiring_policy', 'hire_request'] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', name);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', name);
        EXECUTE format('CREATE POLICY tenant ON %I USING (org_id = current_org_id())', name);
    END LOOP;
END
$$;

GRANT SELECT, INSERT, UPDATE, DELETE ON hiring_policy TO gremlet_app;
GRANT SELECT, INSERT, UPDATE ON hire_request TO gremlet_app;
GRANT EXECUTE ON FUNCTION team_lineage(uuid) TO gremlet_app;
GRANT EXECUTE ON FUNCTION subtree_allows(uuid, uuid, text) TO gremlet_app;
