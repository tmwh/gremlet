-- The guards on wakes and retries (architecture section 5.9, RUN-16, G2 and G3).
--
-- run.not_before: a run returned to the queue after a failed start or a transient harness error
-- is not placed before this time (exponential backoff). run.failed_attempts counts those
-- returns toward the attempt limit. run.made_progress is set when the run ends: whether it
-- changed anything (a status, a comment, a deliverable, a new issue, ask, or approval, or the
-- workspace); null until then. A queued run waiting out its backoff has blocked_reason backoff.
ALTER TABLE run
    ADD COLUMN not_before timestamptz,
    ADD COLUMN failed_attempts integer NOT NULL DEFAULT 0 CHECK (failed_attempts >= 0),
    ADD COLUMN made_progress boolean,
    ADD CONSTRAINT run_made_progress_check CHECK (made_progress IS NULL OR state = 'ended');

ALTER TABLE run DROP CONSTRAINT run_blocked_reason_check;
ALTER TABLE run ADD CONSTRAINT run_blocked_reason_check CHECK (blocked_reason IN (
    'no_worker', 'worker_offline', 'account_missing', 'account_limited', 'capacity',
    'disk_pressure', 'workspace_limit', 'checkout_busy', 'checkout_dirty', 'checkout_unfinished',
    'harness_missing', 'host_runtime_shared', 'container_runtime_missing',
    'container_login_unsupported',
    'provider_key_missing', 'provider_login_only',
    'login_provider_mismatch',
    'backoff'
));

-- The runs without progress an issue may make after a person released its no-progress hold,
-- when they gave a count other than the guard's setting ("resume it with a higher count").
ALTER TABLE hold
    ADD COLUMN no_progress_runs integer CHECK (no_progress_runs BETWEEN 1 AND 1000),
    ADD CONSTRAINT hold_no_progress_runs_reason_check CHECK (no_progress_runs IS NULL OR reason = 'no_progress');
