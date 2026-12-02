ALTER TABLE hold
    DROP CONSTRAINT hold_no_progress_runs_reason_check,
    DROP COLUMN no_progress_runs;

UPDATE run SET blocked_reason = 'capacity' WHERE blocked_reason = 'backoff';
ALTER TABLE run DROP CONSTRAINT run_blocked_reason_check;
ALTER TABLE run ADD CONSTRAINT run_blocked_reason_check CHECK (blocked_reason IN (
    'no_worker', 'worker_offline', 'account_missing', 'account_limited', 'capacity',
    'disk_pressure', 'workspace_limit', 'checkout_busy', 'checkout_dirty', 'checkout_unfinished',
    'harness_missing', 'host_runtime_shared', 'container_runtime_missing',
    'container_login_unsupported',
    'provider_key_missing', 'provider_login_only',
    'login_provider_mismatch'
));

ALTER TABLE run
    DROP CONSTRAINT run_made_progress_check,
    DROP COLUMN made_progress,
    DROP COLUMN failed_attempts,
    DROP COLUMN not_before;
