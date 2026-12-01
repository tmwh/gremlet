-- Run frames on the gateway (architecture sections 4.4 to 4.6, 6.1 and 11): the team's session
-- of an issue and its agents, the attempts of a run on workers, the outbox of commands to
-- workers, the transcript, and what a worker reports that needs an answer (signals, toolset
-- calls, permission prompts). Runs themselves, and when and where they start, belong to the
-- orchestration tables; these tables record what happened on the worker.

-- The harness's memory of an issue, one per team that ever worked it (section 6.1).
CREATE TABLE session (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    team_id uuid NOT NULL,
    harness text NOT NULL CHECK (harness IN ('claude_code', 'codex', 'oh_my_pi')),
    harness_session_id text,
    state text NOT NULL DEFAULT 'active' CHECK (state IN ('active', 'moving', 'archived')),
    home_worker_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id),
    UNIQUE (issue_id, team_id),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, team_id) REFERENCES team (org_id, id),
    FOREIGN KEY (org_id, home_worker_id) REFERENCES worker (org_id, id)
);

-- One placement of a run on a worker. The attempt number is the fencing token (section 5.6).
CREATE TABLE run_attempt (
    org_id uuid NOT NULL REFERENCES organization (id),
    run_id uuid NOT NULL,
    attempt integer NOT NULL CHECK (attempt >= 1),
    worker_id uuid NOT NULL,
    session_id uuid NOT NULL,
    workspace_id text NOT NULL CHECK (length(workspace_id) BETWEEN 1 AND 200),
    phase text NOT NULL DEFAULT 'assigned' CHECK (phase IN (
        'assigned', 'preparing', 'restoring_session', 'launching', 'running', 'ending',
        'ended', 'rejected', 'fenced', 'lost'
    )),
    -- The highest event sequence number of this attempt stored without a gap.
    acked_seq bigint NOT NULL DEFAULT 0 CHECK (acked_seq >= 0),
    harness_session_id text,
    end_reason text,
    end_report jsonb,
    reject_reason text,
    -- The secrets the assignment carried the last time it was sent, by id; never their values.
    secret_ids uuid[] NOT NULL DEFAULT '{}',
    -- Whether the attempt's worker is connected. An attempt whose worker went away keeps its
    -- phase with the link offline; the scheduler decides when to move the run (section 5.5).
    worker_link text NOT NULL DEFAULT 'online' CHECK (worker_link IN ('online', 'offline')),
    worker_offline_since timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    ended_at timestamptz,
    PRIMARY KEY (run_id, attempt),
    CHECK ((worker_link = 'offline') = (worker_offline_since IS NOT NULL)),
    FOREIGN KEY (org_id, run_id) REFERENCES run (org_id, id),
    FOREIGN KEY (org_id, session_id) REFERENCES session (org_id, id),
    FOREIGN KEY (org_id, worker_id) REFERENCES worker (org_id, id)
);

CREATE INDEX run_attempt_live_worker_idx ON run_attempt (worker_id)
    WHERE phase NOT IN ('ended', 'rejected', 'fenced', 'lost');

-- One row for the lead and one for each subagent instance the harness started.
CREATE TABLE session_agent (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    session_id uuid NOT NULL,
    agent_id uuid REFERENCES agent (id),
    kind text NOT NULL CHECK (kind IN ('lead', 'subagent')),
    -- The worker's name for it: "lead", or "subagent:" and the harness's reference.
    native_ref text NOT NULL CHECK (length(native_ref) BETWEEN 1 AND 300),
    parent_id uuid REFERENCES session_agent (id),
    label text NOT NULL DEFAULT '',
    first_run_id uuid NOT NULL,
    UNIQUE (org_id, id),
    UNIQUE (session_id, native_ref),
    FOREIGN KEY (org_id, session_id) REFERENCES session (org_id, id),
    FOREIGN KEY (org_id, first_run_id) REFERENCES run (org_id, id)
);

-- The outbox of commands to workers (section 4.5). A command is sent on every connection of
-- its worker until the worker acknowledges it by id.
CREATE TABLE worker_command (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    worker_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN (
        'assign', 'deliver', 'cancel', 'permission_decision', 'tool_result', 'workspace_command'
    )),
    run_id uuid,
    attempt integer,
    comment_id uuid,
    -- What to send, as gremlet-ops describes it; the gateway encodes it as a frame.
    payload jsonb NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    delivered_at timestamptz,
    acked_at timestamptz,
    CHECK ((run_id IS NULL) = (attempt IS NULL)),
    FOREIGN KEY (org_id, worker_id) REFERENCES worker (org_id, id),
    FOREIGN KEY (run_id, attempt) REFERENCES run_attempt (run_id, attempt),
    FOREIGN KEY (org_id, comment_id) REFERENCES comment (org_id, id)
);

CREATE INDEX worker_command_outbox_idx ON worker_command (worker_id, id) WHERE acked_at IS NULL;
CREATE INDEX worker_command_comment_id_idx ON worker_command (comment_id) WHERE comment_id IS NOT NULL;

-- The issue's transcript counter: sequence numbers are assigned under a lock on this row, so
-- commit order is sequence order (section 11.2).
CREATE TABLE transcript_stream (
    issue_id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    last_seq bigint NOT NULL DEFAULT 0 CHECK (last_seq >= 0),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id)
);

-- Durable transcript events of every run of an issue, gapless per issue (section 11). A
-- worker's event carries its attempt and sequence number; an event the platform writes
-- (run.started, run.ended) has neither. Hash-partitioned by issue from the start. The
-- partitions are reached only through this table, whose tenant policy applies.
CREATE TABLE transcript_event (
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    seq bigint NOT NULL CHECK (seq >= 1),
    run_id uuid NOT NULL,
    attempt integer,
    attempt_seq bigint,
    session_agent_id uuid,
    kind text NOT NULL CHECK (length(kind) BETWEEN 1 AND 100),
    item_id text NOT NULL DEFAULT '',
    payload jsonb NOT NULL,
    occurred_at timestamptz NOT NULL,
    backfilled boolean NOT NULL DEFAULT false,
    recorded_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (issue_id, seq),
    UNIQUE (issue_id, run_id, attempt, attempt_seq),
    CHECK ((attempt IS NULL) = (attempt_seq IS NULL)),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, run_id) REFERENCES run (org_id, id),
    FOREIGN KEY (org_id, session_agent_id) REFERENCES session_agent (org_id, id)
) PARTITION BY HASH (issue_id);

DO $$
BEGIN
    FOR remainder IN 0..15 LOOP
        EXECUTE format(
            'CREATE TABLE transcript_event_p%s PARTITION OF transcript_event FOR VALUES WITH (MODULUS 16, REMAINDER %s)',
            remainder, remainder
        );
    END LOOP;
END
$$;

CREATE INDEX transcript_event_run_id_idx ON transcript_event (run_id);

-- A worker's local event that is a trigger, such as a background command that exited
-- (section 5.8). Stored once by its id; turning it into a trigger is the dispatcher's.
CREATE TABLE run_signal (
    org_id uuid NOT NULL REFERENCES organization (id),
    run_id uuid NOT NULL,
    attempt integer NOT NULL,
    signal_id text NOT NULL CHECK (length(signal_id) BETWEEN 1 AND 200),
    kind text NOT NULL CHECK (length(kind) BETWEEN 1 AND 100),
    payload jsonb NOT NULL,
    occurred_at timestamptz NOT NULL,
    received_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (run_id, signal_id),
    FOREIGN KEY (run_id, attempt) REFERENCES run_attempt (run_id, attempt)
);

-- A toolset call from a run, pending until answered (section 9.3).
CREATE TABLE run_tool_call (
    org_id uuid NOT NULL REFERENCES organization (id),
    run_id uuid NOT NULL,
    attempt integer NOT NULL,
    call_id text NOT NULL CHECK (length(call_id) BETWEEN 1 AND 200),
    agent text NOT NULL,
    tool text NOT NULL CHECK (length(tool) BETWEEN 1 AND 200),
    arguments jsonb NOT NULL,
    state text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'answered')),
    is_error boolean,
    retryable boolean,
    result jsonb,
    created_at timestamptz NOT NULL DEFAULT now(),
    answered_at timestamptz,
    PRIMARY KEY (run_id, attempt, call_id),
    CHECK ((state = 'answered') = (answered_at IS NOT NULL)),
    FOREIGN KEY (run_id, attempt) REFERENCES run_attempt (run_id, attempt)
);

-- A harness permission prompt the worker's policy could not answer (section 3.8), pending
-- until decided.
CREATE TABLE run_permission_request (
    org_id uuid NOT NULL REFERENCES organization (id),
    run_id uuid NOT NULL,
    attempt integer NOT NULL,
    request_id text NOT NULL CHECK (length(request_id) BETWEEN 1 AND 200),
    agent text NOT NULL,
    tool text NOT NULL,
    input jsonb NOT NULL,
    state text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'decided')),
    allow boolean,
    message text,
    decided_by text,
    created_at timestamptz NOT NULL DEFAULT now(),
    decided_at timestamptz,
    PRIMARY KEY (run_id, attempt, request_id),
    CHECK ((state = 'decided') = (decided_at IS NOT NULL)),
    FOREIGN KEY (run_id, attempt) REFERENCES run_attempt (run_id, attempt)
);

DO $$
DECLARE
    name text;
BEGIN
    FOREACH name IN ARRAY ARRAY[
        'session', 'run_attempt', 'session_agent', 'worker_command', 'transcript_stream',
        'transcript_event', 'run_signal', 'run_tool_call', 'run_permission_request'
    ] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', name);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', name);
        EXECUTE format('CREATE POLICY tenant ON %I USING (org_id = current_org_id())', name);
    END LOOP;
    -- A partition read directly bypasses its parent's policy, so each has its own.
    FOR remainder IN 0..15 LOOP
        name := format('transcript_event_p%s', remainder);
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', name);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', name);
        EXECUTE format('CREATE POLICY tenant ON %I USING (org_id = current_org_id())', name);
    END LOOP;
END
$$;

GRANT SELECT, INSERT, UPDATE ON session, run_attempt, session_agent, transcript_stream,
    run_tool_call, run_permission_request TO gremlet_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON worker_command TO gremlet_app;
GRANT SELECT, INSERT ON transcript_event, run_signal TO gremlet_app;
