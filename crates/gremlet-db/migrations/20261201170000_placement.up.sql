-- Placement (architecture sections 5.5, 7.4 and 7.5): what each worker can run and how many
-- attempts it takes at once, from its inventory; the cause a run waits with when no worker
-- offers the team's harness; the account an attempt uses; and the pool settings that decide
-- what happens to a run whose worker is lost.

CREATE TABLE worker_harness (
    org_id uuid NOT NULL REFERENCES organization (id),
    worker_id uuid NOT NULL,
    harness text NOT NULL CHECK (harness IN ('claude_code', 'codex', 'oh_my_pi')),
    version text NOT NULL CHECK (length(version) BETWEEN 1 AND 100),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (worker_id, harness, version),
    FOREIGN KEY (org_id, worker_id) REFERENCES worker (org_id, id) ON DELETE CASCADE
);

ALTER TABLE worker_harness ENABLE ROW LEVEL SECURITY;
ALTER TABLE worker_harness FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON worker_harness USING (org_id = current_org_id());

GRANT SELECT, INSERT, DELETE ON worker_harness TO gremlet_app;

-- The worker's configured maximum of concurrent attempts (WRK-7); null until a worker
-- that reports it connects.
ALTER TABLE worker ADD COLUMN max_attempts integer CHECK (max_attempts BETWEEN 0 AND 1000);

ALTER TABLE run DROP CONSTRAINT run_blocked_reason_check;
ALTER TABLE run ADD CONSTRAINT run_blocked_reason_check CHECK (blocked_reason IN (
    'no_worker', 'worker_offline', 'account_missing', 'account_limited', 'capacity',
    'disk_pressure', 'workspace_limit', 'checkout_busy', 'checkout_dirty', 'checkout_unfinished',
    'harness_missing'
));

-- The account an attempt uses (section 10.4); kept when the account is removed later.
ALTER TABLE run_attempt ADD COLUMN account_id uuid REFERENCES harness_account (id) ON DELETE SET NULL;

-- A pool's settings. A pool without a row is not replaceable: its runs wait for their worker.
CREATE TABLE worker_pool (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    -- Whether a run whose worker has been away longer than grace_seconds starts again on
    -- another worker of the pool.
    replaceable boolean NOT NULL DEFAULT false,
    grace_seconds integer NOT NULL DEFAULT 600 CHECK (grace_seconds BETWEEN 0 AND 604800),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, name)
);

ALTER TABLE worker_pool ENABLE ROW LEVEL SECURITY;
ALTER TABLE worker_pool FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON worker_pool USING (org_id = current_org_id());

GRANT SELECT, INSERT, UPDATE ON worker_pool TO gremlet_app;
