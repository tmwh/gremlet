-- The injected toolset (architecture sections 9.3 and 9.5, WP-18): every writing call a team's
-- run makes, keyed by the worker's call id, with the first result it returned. The row is
-- written in the transaction that did the work, so a call sent again after a reconnect or a
-- platform restart returns that result instead of doing the work twice; the write limits per
-- run and per team count these rows.
CREATE TABLE tool_write (
    org_id uuid NOT NULL REFERENCES organization (id),
    run_id uuid NOT NULL,
    call_id text NOT NULL CHECK (length(call_id) BETWEEN 1 AND 200),
    team_id uuid NOT NULL,
    operation text NOT NULL CHECK (length(operation) BETWEEN 1 AND 200),
    output jsonb,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (run_id, call_id),
    FOREIGN KEY (org_id, run_id) REFERENCES run (org_id, id),
    FOREIGN KEY (org_id, team_id) REFERENCES team (org_id, id)
);

CREATE INDEX tool_write_team_idx ON tool_write (team_id, created_at);

ALTER TABLE tool_write ENABLE ROW LEVEL SECURITY;
ALTER TABLE tool_write FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON tool_write USING (org_id = current_org_id());

GRANT SELECT, INSERT, UPDATE ON tool_write TO gremlet_app;

-- The outcome the lead declared with run.report (RUN-8). The orchestrator weighs it when the
-- turn ends; the note goes to run.note at once.
ALTER TABLE run
    ADD COLUMN reported_outcome text CHECK (reported_outcome IN ('finished', 'waiting', 'needs_you', 'failed'));
