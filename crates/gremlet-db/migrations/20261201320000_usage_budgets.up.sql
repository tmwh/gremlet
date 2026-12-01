-- The usage ledger and budgets (architecture section 13, WP-17).
--
-- Every usage report of a run becomes one append-only usage_record row that carries every
-- attribution dimension AGT-9 names, so a breakdown is a GROUP BY. A run's usage events are
-- rows keyed by their event sequence number; the end of an attempt adds one row, sequence 0,
-- with the attempt's run time and whatever tokens its end report counts beyond the events.
-- A budget is (scope, metric, period, limit); budget_usage holds its counter for each period,
-- updated in the transaction that inserts the usage. model_price is an organization's price
-- table for the estimated cost.
CREATE TABLE model_price (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    provider text NOT NULL CHECK (provider ~ '^[a-z0-9][a-z0-9._-]{0,63}$'),
    model text NOT NULL CHECK (length(model) BETWEEN 1 AND 200),
    effective_from timestamptz NOT NULL,
    input_per_mtok double precision NOT NULL CHECK (input_per_mtok >= 0),
    cached_input_per_mtok double precision NOT NULL CHECK (cached_input_per_mtok >= 0),
    output_per_mtok double precision NOT NULL CHECK (output_per_mtok >= 0),
    set_by_member_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id),
    UNIQUE (org_id, provider, model, effective_from),
    FOREIGN KEY (org_id, set_by_member_id) REFERENCES member (org_id, id)
);

CREATE TABLE usage_record (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    run_id uuid NOT NULL,
    attempt integer NOT NULL CHECK (attempt >= 1),
    -- The usage event's sequence number in the attempt, or 0 for the attempt's end.
    seq bigint NOT NULL CHECK (seq >= 0),
    issue_id uuid NOT NULL,
    team_id uuid NOT NULL,
    project_id uuid NOT NULL,
    agent_id uuid REFERENCES agent (id),
    session_agent_id uuid,
    member_id uuid NOT NULL,
    account_id uuid REFERENCES harness_account (id) ON DELETE SET NULL,
    organization_key_id uuid REFERENCES organization_harness_key (id) ON DELETE SET NULL,
    harness text NOT NULL,
    provider text,
    model text,
    input_tokens bigint NOT NULL DEFAULT 0 CHECK (input_tokens >= 0),
    cached_input_tokens bigint NOT NULL DEFAULT 0 CHECK (cached_input_tokens >= 0),
    output_tokens bigint NOT NULL DEFAULT 0 CHECK (output_tokens >= 0),
    duration_ms bigint NOT NULL DEFAULT 0 CHECK (duration_ms >= 0),
    cost_reported double precision CHECK (cost_reported >= 0),
    cost_estimated double precision CHECK (cost_estimated >= 0),
    price_source text NOT NULL CHECK (price_source IN ('reported', 'price_table', 'unknown')),
    model_price_id uuid,
    occurred_at timestamptz NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id),
    UNIQUE (run_id, attempt, seq),
    CHECK (account_id IS NULL OR organization_key_id IS NULL),
    CHECK (price_source <> 'price_table' OR model_price_id IS NOT NULL),
    CHECK (price_source <> 'reported' OR cost_reported IS NOT NULL),
    FOREIGN KEY (run_id, attempt) REFERENCES run_attempt (run_id, attempt),
    FOREIGN KEY (org_id, run_id) REFERENCES run (org_id, id),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, team_id) REFERENCES team (org_id, id),
    FOREIGN KEY (org_id, project_id) REFERENCES project (org_id, id),
    FOREIGN KEY (org_id, session_agent_id) REFERENCES session_agent (org_id, id),
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id),
    FOREIGN KEY (org_id, model_price_id) REFERENCES model_price (org_id, id)
);

CREATE INDEX usage_record_org_time_idx ON usage_record (org_id, occurred_at);
CREATE INDEX usage_record_issue_idx ON usage_record (issue_id);
CREATE INDEX usage_record_team_time_idx ON usage_record (team_id, occurred_at);
CREATE INDEX usage_record_project_time_idx ON usage_record (project_id, occurred_at);

CREATE TABLE budget (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    scope_type text NOT NULL CHECK (scope_type IN ('organization', 'project', 'team', 'issue')),
    scope_id uuid NOT NULL,
    metric text NOT NULL CHECK (metric IN ('tokens', 'run_seconds', 'runs', 'cost')),
    period text NOT NULL CHECK (period IN ('day', 'week', 'month', 'total')),
    limit_value double precision NOT NULL CHECK (limit_value > 0),
    -- Percentages of the limit at which the people who may raise it are told.
    thresholds integer[] NOT NULL DEFAULT '{50,80,100}',
    set_by_member_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    UNIQUE (org_id, id),
    CHECK (scope_type <> 'organization' OR scope_id = org_id),
    CHECK (cardinality(thresholds) BETWEEN 1 AND 10 AND 0 < ALL (thresholds) AND 100 >= ALL (thresholds)),
    FOREIGN KEY (org_id, set_by_member_id) REFERENCES member (org_id, id)
);

CREATE UNIQUE INDEX budget_one_per_scope_idx
    ON budget (org_id, scope_type, scope_id, metric, period) WHERE archived_at IS NULL;

CREATE TABLE budget_usage (
    budget_id uuid NOT NULL,
    org_id uuid NOT NULL REFERENCES organization (id),
    period_start timestamptz NOT NULL,
    used_value double precision NOT NULL DEFAULT 0 CHECK (used_value >= 0),
    alerted_thresholds integer[] NOT NULL DEFAULT '{}',
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (budget_id, period_start),
    FOREIGN KEY (org_id, budget_id) REFERENCES budget (org_id, id)
);

DO $$
DECLARE
    name text;
BEGIN
    FOREACH name IN ARRAY ARRAY['model_price', 'usage_record', 'budget', 'budget_usage'] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', name);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', name);
        EXECUTE format('CREATE POLICY tenant ON %I USING (org_id = current_org_id())', name);
    END LOOP;
END
$$;

GRANT SELECT, INSERT ON usage_record TO gremlet_app;
GRANT SELECT, INSERT, UPDATE ON model_price, budget, budget_usage TO gremlet_app;
