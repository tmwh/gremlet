-- Moving an issue or a team to another worker (architecture section 6.6, WRK-12, TEAM-10, WP-14).
--
-- A relocation moves a team's open issues, or one issue, to a target worker or pool. It waits
-- for a credential on the target, fetches the repositories there, then cuts over: a hold with
-- reason moving stops the team's or the issue's runs, each issue's workspace is checkpointed on
-- its source worker, and the target is set. The run that next starts on the target restores
-- the session and the workspace from the platform's copies. The source keeps its copy until the
-- target has restored the issue, or for a fixed time after the cut-over; it is never read again.
-- Once a run of the issue goes back to the source, the copy there is the issue's ordinary
-- workspace on that worker, and closing the issue deletes it.
--
-- issue.target_worker_id and issue.target_pool: an issue's own target, set by an issue move,
-- which placement prefers to its team's. A later move or a reassignment to another team clears
-- it. workspace_checkpoint.git_operation: a merge, rebase, cherry-pick, or revert a checkout of
-- the workspace was in the middle of when the checkpoint was taken, or unknown when its worker
-- speaks protocol 1.0, which does not report it.
CREATE TABLE relocation (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    team_id uuid NOT NULL,
    issue_id uuid,
    target_worker_id uuid,
    target_pool text CHECK (length(target_pool) BETWEEN 1 AND 100),
    requested_by_member_id uuid NOT NULL,
    state text NOT NULL CHECK (state IN (
        'waiting_credential', 'prefetching', 'cutting', 'done', 'failed', 'cancelled'
    )),
    detail text CHECK (length(detail) <= 2000),
    ask_id uuid,
    hold_id uuid,
    missing text CHECK (length(missing) <= 2000),
    created_at timestamptz NOT NULL DEFAULT now(),
    cut_at timestamptz,
    finished_at timestamptz,
    UNIQUE (org_id, id),
    CHECK ((target_worker_id IS NULL) <> (target_pool IS NULL)),
    CHECK ((state IN ('done', 'failed', 'cancelled')) = (finished_at IS NOT NULL)),
    FOREIGN KEY (org_id, team_id) REFERENCES team (org_id, id),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, target_worker_id) REFERENCES worker (org_id, id),
    FOREIGN KEY (org_id, requested_by_member_id) REFERENCES member (org_id, id),
    FOREIGN KEY (org_id, ask_id) REFERENCES ask (org_id, id),
    FOREIGN KEY (org_id, hold_id) REFERENCES hold (org_id, id)
);

-- One move at a time per team, whether of the team or of one of its issues, and one move of an
-- issue alone at a time, whichever team asked for it.
CREATE UNIQUE INDEX relocation_one_per_team_idx ON relocation (team_id) WHERE finished_at IS NULL;
CREATE UNIQUE INDEX relocation_one_per_issue_idx ON relocation (issue_id)
    WHERE finished_at IS NULL AND issue_id IS NOT NULL;
CREATE INDEX relocation_unfinished_idx ON relocation (org_id) WHERE finished_at IS NULL;
CREATE INDEX relocation_issue_lookup_idx ON relocation (issue_id, created_at DESC);
CREATE INDEX relocation_team_lookup_idx ON relocation (team_id, created_at DESC);

CREATE TABLE relocation_issue (
    relocation_id uuid NOT NULL,
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    -- The worker that held the issue's workspace at the cut-over; null when none did.
    source_worker_id uuid,
    -- The run the cut-over stopped.
    run_id uuid,
    -- The checkpoint command sent to the source, and the checkpoint the issue moved with.
    command_id uuid,
    checkpoint_id uuid,
    state text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'checkpointed', 'moved', 'failed')),
    detail text CHECK (length(detail) <= 2000),
    -- A run of the issue reached running on a worker other than the source after the cut-over.
    restored_at timestamptz,
    -- The source was told to delete its copy.
    source_released_at timestamptz,
    -- The issue moved with its last checkpoint because the source was away or did not
    -- checkpoint in time, so the source may hold newer work: its copy stays for the whole
    -- retention, and a late checkpoint from it is kept as a leftover.
    source_newer boolean NOT NULL DEFAULT false,
    -- The move has not finished. An issue is taken by at most one live move, whichever team
    -- has it, and no team runs it until that move is done or failed.
    live boolean NOT NULL DEFAULT true,
    PRIMARY KEY (relocation_id, issue_id),
    FOREIGN KEY (org_id, relocation_id) REFERENCES relocation (org_id, id),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, source_worker_id) REFERENCES worker (org_id, id),
    FOREIGN KEY (org_id, run_id) REFERENCES run (org_id, id)
);

CREATE INDEX relocation_issue_issue_idx ON relocation_issue (issue_id);
CREATE UNIQUE INDEX relocation_issue_one_live_idx ON relocation_issue (issue_id) WHERE live;
CREATE INDEX relocation_issue_source_kept_idx ON relocation_issue (org_id)
    WHERE state = 'moved' AND source_released_at IS NULL AND source_worker_id IS NOT NULL;

ALTER TABLE relocation ENABLE ROW LEVEL SECURITY;
ALTER TABLE relocation FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON relocation USING (org_id = current_org_id());

ALTER TABLE relocation_issue ENABLE ROW LEVEL SECURITY;
ALTER TABLE relocation_issue FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON relocation_issue USING (org_id = current_org_id());

GRANT SELECT, INSERT, UPDATE ON relocation TO gremlet_app;
GRANT SELECT, INSERT, UPDATE ON relocation_issue TO gremlet_app;

ALTER TABLE issue
    ADD COLUMN target_worker_id uuid,
    ADD COLUMN target_pool text CHECK (length(target_pool) BETWEEN 1 AND 100),
    ADD CONSTRAINT issue_target_check CHECK (target_worker_id IS NULL OR target_pool IS NULL),
    ADD FOREIGN KEY (org_id, target_worker_id) REFERENCES worker (org_id, id);

ALTER TABLE workspace_checkpoint
    ADD COLUMN git_operation text
        CHECK (git_operation IN ('merge', 'rebase', 'cherry_pick', 'revert', 'unknown'));

-- worker.protocol_minor: the minor of the protocol version its connection negotiated.
ALTER TABLE worker ADD COLUMN protocol_minor integer CHECK (protocol_minor >= 0);

ALTER TABLE hold DROP CONSTRAINT hold_reason_check;
ALTER TABLE hold ADD CONSTRAINT hold_reason_check
    CHECK (reason IN ('stopped', 'paused', 'budget', 'no_progress', 'moving'));

ALTER TABLE run DROP CONSTRAINT run_stop_reason_check;
ALTER TABLE run ADD CONSTRAINT run_stop_reason_check
    CHECK (stop_reason IN ('stopped', 'held', 'reassigned', 'closed', 'moving'));
