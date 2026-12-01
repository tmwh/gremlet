-- An organization's API keys per harness and provider (D67, AGT-4; architecture section 10.4):
-- oh-my-pi may hold one key for each provider it can give a key to, Claude Code and Codex one
-- each. Existing keys stay under the provider they name. A run whose lead's model has no key
-- waits with a cause that names whether a key would serve it.
ALTER TABLE organization_harness_key DROP CONSTRAINT organization_harness_key_org_id_harness_key;
ALTER TABLE organization_harness_key
    ADD CONSTRAINT organization_harness_key_org_id_harness_provider_key
    UNIQUE (org_id, harness, provider);
CREATE UNIQUE INDEX organization_harness_key_one_per_harness
    ON organization_harness_key (org_id, harness) WHERE harness <> 'oh_my_pi';

ALTER TABLE run DROP CONSTRAINT run_blocked_reason_check;
ALTER TABLE run ADD CONSTRAINT run_blocked_reason_check CHECK (blocked_reason IN (
    'no_worker', 'worker_offline', 'account_missing', 'account_limited', 'capacity',
    'disk_pressure', 'workspace_limit', 'checkout_busy', 'checkout_dirty', 'checkout_unfinished',
    'harness_missing', 'host_runtime_shared', 'container_runtime_missing',
    'container_login_unsupported',
    'provider_key_missing', 'provider_login_only'
));
