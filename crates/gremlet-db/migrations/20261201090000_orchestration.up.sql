-- Orchestration (architecture sections 5.1 to 5.4, 5.7, 5.8, and 8.6): runs, the triggers that
-- start them, the waits that park an issue, and the holds a person places. There is no queue
-- table: a team's queue is a query over pending triggers (ADR-0014).

CREATE TABLE run (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    team_id uuid NOT NULL,
    responsible_member_id uuid NOT NULL,
    state text NOT NULL DEFAULT 'queued' CHECK (state IN ('queued', 'starting', 'running', 'ending', 'ended')),
    blocked_reason text CHECK (blocked_reason IN (
        'no_worker', 'worker_offline', 'account_missing', 'account_limited', 'capacity',
        'disk_pressure', 'workspace_limit'
    )),
    stop_reason text CHECK (stop_reason IN ('stopped', 'held', 'reassigned', 'closed')),
    stopped_by_hold_id uuid,
    cancel_sent_at timestamptz,
    current_attempt integer NOT NULL DEFAULT 0 CHECK (current_attempt >= 0),
    outcome text CHECK (outcome IN ('finished', 'waiting', 'needs_you', 'failed', 'stopped')),
    outcome_detail text CHECK (length(outcome_detail) <= 2000),
    note text CHECK (length(note) <= 500),
    started_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    ended_at timestamptz,
    UNIQUE (org_id, id),
    CHECK ((state = 'ended') = (outcome IS NOT NULL)),
    CHECK ((state = 'ended') = (ended_at IS NOT NULL)),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, team_id) REFERENCES team (org_id, id),
    FOREIGN KEY (org_id, responsible_member_id) REFERENCES member (org_id, id)
);

-- The two locks of D22, enforced by the database (section 5.3).
CREATE UNIQUE INDEX run_one_active_per_team ON run (team_id) WHERE state <> 'ended';
CREATE UNIQUE INDEX run_one_active_per_issue ON run (issue_id) WHERE state <> 'ended';
CREATE INDEX run_issue_id_started_at_idx ON run (issue_id, started_at);
CREATE INDEX run_team_id_started_at_idx ON run (team_id, started_at);

CREATE TABLE trigger (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN (
        'assignment', 'comment', 'ask_answered', 'approval_decided', 'review_decided', 'sub_issue',
        'timer', 'command_exit', 'resume'
    )),
    payload jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(payload) = 'object'),
    actor_member_id uuid,
    comment_id uuid,
    wait_id uuid,
    dedupe_key text NOT NULL CHECK (length(dedupe_key) BETWEEN 1 AND 200),
    consumed_by_run_id uuid,
    consumed_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (org_id, dedupe_key),
    CHECK ((consumed_by_run_id IS NULL) = (consumed_at IS NULL)),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, actor_member_id) REFERENCES member (org_id, id),
    FOREIGN KEY (org_id, comment_id) REFERENCES comment (org_id, id),
    FOREIGN KEY (org_id, consumed_by_run_id) REFERENCES run (org_id, id)
);

-- The pending triggers per issue: this index is the team queue.
CREATE INDEX trigger_pending_idx ON trigger (issue_id, created_at) WHERE consumed_by_run_id IS NULL;
CREATE INDEX trigger_consumed_by_run_id_idx ON trigger (consumed_by_run_id) WHERE consumed_by_run_id IS NOT NULL;

CREATE TABLE wait (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    created_by_run_id uuid,
    kind text NOT NULL CHECK (kind IN ('timer', 'issue', 'ask', 'approval', 'deliverable', 'command')),
    waited_issue_id uuid,
    reference text CHECK (length(reference) BETWEEN 1 AND 200),
    note text CHECK (length(note) <= 500),
    due_at timestamptz,
    expires_at timestamptz NOT NULL,
    resolved_at timestamptz,
    resolution text CHECK (resolution IN ('done', 'timed_out', 'canceled')),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (org_id, id),
    CHECK ((kind = 'timer') = (due_at IS NOT NULL)),
    CHECK ((kind = 'issue') = (waited_issue_id IS NOT NULL)),
    CHECK (kind IN ('timer', 'issue') OR reference IS NOT NULL),
    CHECK ((resolved_at IS NULL) = (resolution IS NULL)),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, waited_issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, created_by_run_id) REFERENCES run (org_id, id)
);

CREATE INDEX wait_open_issue_id_idx ON wait (issue_id) WHERE resolved_at IS NULL;
CREATE INDEX wait_open_waited_issue_id_idx ON wait (waited_issue_id) WHERE resolved_at IS NULL AND waited_issue_id IS NOT NULL;
CREATE INDEX wait_open_reference_idx ON wait (kind, reference) WHERE resolved_at IS NULL AND reference IS NOT NULL;
CREATE INDEX wait_open_due_idx ON wait (least(due_at, expires_at)) WHERE resolved_at IS NULL;

ALTER TABLE trigger ADD FOREIGN KEY (org_id, wait_id) REFERENCES wait (org_id, id);

CREATE TABLE hold (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    scope_type text NOT NULL CHECK (scope_type IN ('organization', 'project', 'team', 'issue', 'budget')),
    scope_id uuid NOT NULL,
    reason text NOT NULL CHECK (reason IN ('stopped', 'paused', 'budget', 'no_progress')),
    note text CHECK (length(note) <= 500),
    set_by_member_id uuid,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    released_by_member_id uuid,
    released_at timestamptz,
    UNIQUE (org_id, id),
    CHECK (scope_type <> 'organization' OR scope_id = org_id),
    CHECK (released_by_member_id IS NULL OR released_at IS NOT NULL),
    FOREIGN KEY (org_id, set_by_member_id) REFERENCES member (org_id, id),
    FOREIGN KEY (org_id, released_by_member_id) REFERENCES member (org_id, id)
);

CREATE INDEX hold_active_idx ON hold (scope_type, scope_id) WHERE released_at IS NULL;

ALTER TABLE run ADD FOREIGN KEY (org_id, stopped_by_hold_id) REFERENCES hold (org_id, id);

-- The run that took a comment (section 8.5).
ALTER TABLE comment
    ADD COLUMN run_id uuid,
    ADD FOREIGN KEY (org_id, run_id) REFERENCES run (org_id, id);

ALTER TABLE run ENABLE ROW LEVEL SECURITY;
ALTER TABLE run FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON run USING (org_id = current_org_id());

ALTER TABLE trigger ENABLE ROW LEVEL SECURITY;
ALTER TABLE trigger FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON trigger USING (org_id = current_org_id());

ALTER TABLE wait ENABLE ROW LEVEL SECURITY;
ALTER TABLE wait FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON wait USING (org_id = current_org_id());

ALTER TABLE hold ENABLE ROW LEVEL SECURITY;
ALTER TABLE hold FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON hold USING (org_id = current_org_id());

GRANT SELECT, INSERT, UPDATE ON run, wait, hold TO gremlet_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON trigger TO gremlet_app;

-- When each organization next needs the orchestrator (ADR-0013's job table). It holds no
-- organization data, only a time per organization, so the orchestrator can find work across
-- organizations without reading tenant tables. The application role cannot touch it; it moves
-- the time earlier only through orchestration_wake, for its own organization.
CREATE TABLE orchestration_due (
    org_id uuid PRIMARY KEY REFERENCES organization (id),
    due_at timestamptz NOT NULL
);

CREATE INDEX orchestration_due_due_at_idx ON orchestration_due (due_at);

CREATE FUNCTION orchestration_wake(org uuid, due timestamptz) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp
AS $$
BEGIN
    IF org IS DISTINCT FROM current_org_id() THEN
        RETURN;
    END IF;
    INSERT INTO orchestration_due (org_id, due_at) VALUES (org, due)
    ON CONFLICT (org_id) DO UPDATE SET due_at = least(orchestration_due.due_at, excluded.due_at)
    WHERE orchestration_due.due_at > excluded.due_at;
    IF due <= now() THEN
        PERFORM pg_notify('gremlet_orchestration', '');
    END IF;
END
$$;

REVOKE ALL ON FUNCTION orchestration_wake(uuid, timestamptz) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION orchestration_wake(uuid, timestamptz) TO gremlet_app;

-- A new trigger, an ended run, a released hold, and a new wait all wake the dispatcher, whatever
-- code path wrote them (section 5.3).
CREATE FUNCTION orchestration_wake_on_change() RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF TG_TABLE_NAME = 'wait' THEN
        PERFORM orchestration_wake(NEW.org_id, least(NEW.due_at, NEW.expires_at));
    ELSE
        PERFORM orchestration_wake(NEW.org_id, now());
    END IF;
    RETURN NULL;
END
$$;

CREATE TRIGGER orchestration_wake AFTER INSERT ON trigger
    FOR EACH ROW EXECUTE FUNCTION orchestration_wake_on_change();
CREATE TRIGGER orchestration_wake AFTER INSERT ON wait
    FOR EACH ROW EXECUTE FUNCTION orchestration_wake_on_change();
CREATE TRIGGER orchestration_wake AFTER UPDATE OF state ON run
    FOR EACH ROW WHEN (NEW.state = 'ended' AND OLD.state <> 'ended')
    EXECUTE FUNCTION orchestration_wake_on_change();
CREATE TRIGGER orchestration_wake_on_stop AFTER UPDATE OF stop_reason ON run
    FOR EACH ROW WHEN (NEW.stop_reason IS NOT NULL AND OLD.stop_reason IS NULL)
    EXECUTE FUNCTION orchestration_wake_on_change();
CREATE TRIGGER orchestration_wake AFTER UPDATE OF released_at ON hold
    FOR EACH ROW WHEN (NEW.released_at IS NOT NULL AND OLD.released_at IS NULL)
    EXECUTE FUNCTION orchestration_wake_on_change();
