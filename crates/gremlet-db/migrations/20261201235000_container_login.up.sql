-- oh-my-pi's login cannot serve an attempt in a container (architecture section 7.3): a run that
-- would use it on a worker in containers waits with its own cause unless the organization has a
-- key for oh-my-pi.
ALTER TABLE run DROP CONSTRAINT run_blocked_reason_check;
ALTER TABLE run ADD CONSTRAINT run_blocked_reason_check CHECK (blocked_reason IN (
    'no_worker', 'worker_offline', 'account_missing', 'account_limited', 'capacity',
    'disk_pressure', 'workspace_limit', 'checkout_busy', 'checkout_dirty', 'checkout_unfinished',
    'harness_missing', 'host_runtime_shared', 'container_runtime_missing',
    'container_login_unsupported'
));
