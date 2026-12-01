ALTER TABLE worker DROP COLUMN features;
ALTER TABLE worker_repository DROP COLUMN checkout_path;
DROP TRIGGER checkout_lease_release ON run;
DROP FUNCTION checkout_lease_release();
ALTER TABLE run DROP COLUMN blocked_by_issue_id;
UPDATE run SET blocked_reason = NULL
    WHERE blocked_reason IN ('checkout_busy', 'checkout_dirty', 'checkout_unfinished');
ALTER TABLE run DROP CONSTRAINT run_blocked_reason_check;
ALTER TABLE run ADD CONSTRAINT run_blocked_reason_check CHECK (blocked_reason IN (
    'no_worker', 'worker_offline', 'account_missing', 'account_limited', 'capacity',
    'disk_pressure', 'workspace_limit'
));
DROP TABLE checkout_lease;
