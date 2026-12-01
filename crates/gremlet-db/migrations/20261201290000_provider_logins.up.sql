-- oh-my-pi keeps one login per provider in one database, and a worker reports every provider
-- it is signed in to (D28 with D67, architecture section 10.4). Gremlet keeps what it learns per
-- worker, harness, and provider, and uses one of a worker's oh-my-pi logins at a time: the
-- chosen one. Each provider's login has its own notice and acknowledgement. Claude Code and
-- Codex have one provider each, whose login is always the chosen one.
--
-- oh-my-pi's provider names are its own: the subscription login a worker had acknowledged as
-- openai is oh-my-pi's openai-codex, and keeps its acknowledgements and its limits.
--
-- A run whose team names a model of another provider than the chosen login waits with
-- login_provider_mismatch when no organization key serves it instead.

ALTER TABLE harness_account ADD COLUMN chosen boolean NOT NULL DEFAULT false;
UPDATE harness_account SET chosen = true;
UPDATE harness_account SET provider = 'openai-codex'
    WHERE harness = 'oh_my_pi' AND provider = 'openai';
UPDATE account_acknowledgement SET provider = 'openai-codex'
    WHERE harness = 'oh_my_pi' AND provider = 'openai';
ALTER TABLE harness_account DROP CONSTRAINT harness_account_worker_id_harness_key;
ALTER TABLE harness_account ADD CONSTRAINT harness_account_worker_id_harness_provider_key
    UNIQUE (worker_id, harness, provider);
CREATE UNIQUE INDEX harness_account_one_chosen
    ON harness_account (worker_id, harness) WHERE chosen;

-- What a worker reports is kept per provider too. A Claude Code or Codex report is for the
-- harness's one provider; an oh-my-pi report without a login Gremlet uses names no provider and
-- is dropped: the worker's next report gives one row per provider.
ALTER TABLE worker_login_state ADD COLUMN provider text
    CHECK (provider ~ '^[a-z][a-z0-9-]{0,39}$');
UPDATE worker_login_state s SET provider = a.provider
    FROM harness_account a
    WHERE a.worker_id = s.worker_id AND a.harness = s.harness;
UPDATE worker_login_state SET provider = 'anthropic'
    WHERE provider IS NULL AND harness = 'claude_code';
UPDATE worker_login_state SET provider = 'openai'
    WHERE provider IS NULL AND harness = 'codex';
DELETE FROM worker_login_state WHERE provider IS NULL;
ALTER TABLE worker_login_state ALTER COLUMN provider SET NOT NULL;
ALTER TABLE worker_login_state DROP CONSTRAINT worker_login_state_pkey;
ALTER TABLE worker_login_state ADD PRIMARY KEY (worker_id, harness, provider);

GRANT UPDATE (chosen) ON harness_account TO gremlet_app;

ALTER TABLE run DROP CONSTRAINT run_blocked_reason_check;
ALTER TABLE run ADD CONSTRAINT run_blocked_reason_check CHECK (blocked_reason IN (
    'no_worker', 'worker_offline', 'account_missing', 'account_limited', 'capacity',
    'disk_pressure', 'workspace_limit', 'checkout_busy', 'checkout_dirty', 'checkout_unfinished',
    'harness_missing', 'host_runtime_shared', 'container_runtime_missing',
    'container_login_unsupported',
    'provider_key_missing', 'provider_login_only',
    'login_provider_mismatch'
));
