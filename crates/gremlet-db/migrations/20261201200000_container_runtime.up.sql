-- A shared worker runs attempts only in containers (architecture section 7.2): the worker
-- refuses a run it would have to start on the host, and placement names the cause when no
-- shared worker runs containers.
ALTER TABLE run DROP CONSTRAINT run_blocked_reason_check;
ALTER TABLE run ADD CONSTRAINT run_blocked_reason_check CHECK (blocked_reason IN (
    'no_worker', 'worker_offline', 'account_missing', 'account_limited', 'capacity',
    'disk_pressure', 'workspace_limit', 'checkout_busy', 'checkout_dirty', 'checkout_unfinished',
    'harness_missing', 'host_runtime_shared', 'container_runtime_missing'
));
