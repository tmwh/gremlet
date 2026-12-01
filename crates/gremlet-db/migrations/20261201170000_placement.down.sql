DROP TABLE worker_pool;

ALTER TABLE run_attempt DROP COLUMN account_id;

UPDATE run SET blocked_reason = 'no_worker' WHERE blocked_reason = 'harness_missing';
ALTER TABLE run DROP CONSTRAINT run_blocked_reason_check;
ALTER TABLE run ADD CONSTRAINT run_blocked_reason_check CHECK (blocked_reason IN (
    'no_worker', 'worker_offline', 'account_missing', 'account_limited', 'capacity',
    'disk_pressure', 'workspace_limit', 'checkout_busy', 'checkout_dirty', 'checkout_unfinished'
));

ALTER TABLE worker DROP COLUMN max_attempts;

DROP TABLE worker_harness;
