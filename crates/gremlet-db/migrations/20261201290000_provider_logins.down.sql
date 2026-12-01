UPDATE run SET blocked_reason = 'account_missing'
    WHERE blocked_reason = 'login_provider_mismatch';
ALTER TABLE run DROP CONSTRAINT run_blocked_reason_check;
ALTER TABLE run ADD CONSTRAINT run_blocked_reason_check CHECK (blocked_reason IN (
    'no_worker', 'worker_offline', 'account_missing', 'account_limited', 'capacity',
    'disk_pressure', 'workspace_limit', 'checkout_busy', 'checkout_dirty', 'checkout_unfinished',
    'harness_missing', 'host_runtime_shared', 'container_runtime_missing',
    'container_login_unsupported',
    'provider_key_missing', 'provider_login_only'
));

REVOKE UPDATE (chosen) ON harness_account FROM gremlet_app;

-- One login per worker and harness again: the chosen one stays, with what the worker reported
-- about its provider; for a harness Gremlet uses no login of, the best report stays.
DELETE FROM harness_account WHERE NOT chosen;
DELETE FROM worker_login_state s
    WHERE EXISTS (
        SELECT 1 FROM harness_account a
        WHERE a.worker_id = s.worker_id AND a.harness = s.harness AND a.provider <> s.provider
    );
DELETE FROM worker_login_state WHERE (worker_id, harness, provider) IN (
    SELECT worker_id, harness, provider FROM (
        SELECT worker_id, harness, provider,
            row_number() OVER (
                PARTITION BY worker_id, harness
                ORDER BY CASE state WHEN 'signed_in' THEN 0 WHEN 'unknown' THEN 1 ELSE 2 END,
                    verified_at DESC, provider
            ) AS n
        FROM worker_login_state
    ) ranked
    WHERE n > 1
);
ALTER TABLE worker_login_state DROP CONSTRAINT worker_login_state_pkey;
ALTER TABLE worker_login_state ADD PRIMARY KEY (worker_id, harness);
ALTER TABLE worker_login_state DROP COLUMN provider;

UPDATE harness_account SET provider = 'openai'
    WHERE harness = 'oh_my_pi' AND provider = 'openai-codex';
UPDATE account_acknowledgement SET provider = 'openai'
    WHERE harness = 'oh_my_pi' AND provider = 'openai-codex';
DROP INDEX harness_account_one_chosen;
ALTER TABLE harness_account DROP CONSTRAINT harness_account_worker_id_harness_provider_key;
ALTER TABLE harness_account ADD CONSTRAINT harness_account_worker_id_harness_key
    UNIQUE (worker_id, harness);
ALTER TABLE harness_account DROP COLUMN chosen;
