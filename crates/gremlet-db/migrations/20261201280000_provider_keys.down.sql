UPDATE run SET blocked_reason = 'account_missing'
    WHERE blocked_reason IN ('provider_key_missing', 'provider_login_only');
ALTER TABLE run DROP CONSTRAINT run_blocked_reason_check;
ALTER TABLE run ADD CONSTRAINT run_blocked_reason_check CHECK (blocked_reason IN (
    'no_worker', 'worker_offline', 'account_missing', 'account_limited', 'capacity',
    'disk_pressure', 'workspace_limit', 'checkout_busy', 'checkout_dirty', 'checkout_unfinished',
    'harness_missing', 'host_runtime_shared', 'container_runtime_missing',
    'container_login_unsupported'
));

-- One key per harness again: the newest of an organization's oh-my-pi keys stays.
CREATE TEMPORARY TABLE dropped_key ON COMMIT DROP AS
    SELECT id, secret_id FROM (
        SELECT id, secret_id,
            row_number() OVER (PARTITION BY org_id, harness ORDER BY created_at DESC, id DESC) AS n
        FROM organization_harness_key
    ) ranked
    WHERE n > 1;
DELETE FROM organization_harness_key WHERE id IN (SELECT id FROM dropped_key);
DELETE FROM secret WHERE id IN (SELECT secret_id FROM dropped_key);
DROP INDEX organization_harness_key_one_per_harness;
ALTER TABLE organization_harness_key
    DROP CONSTRAINT organization_harness_key_org_id_harness_provider_key;
ALTER TABLE organization_harness_key
    ADD CONSTRAINT organization_harness_key_org_id_harness_key UNIQUE (org_id, harness);
