-- Shared and existing checkouts (architecture section 7.7, WRK-26): the lease that gives one
-- writing run at a time the single checkout of a project on a worker, the reasons a run waits
-- for it, what a worker reports about a member's checkout, and the features it supports.

CREATE TABLE checkout_lease (
    org_id uuid NOT NULL REFERENCES organization (id),
    worker_id uuid NOT NULL,
    project_id uuid NOT NULL,
    issue_id uuid NOT NULL,
    run_id uuid NOT NULL,
    acquired_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (worker_id, project_id),
    UNIQUE (run_id),
    FOREIGN KEY (org_id, worker_id) REFERENCES worker (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, project_id) REFERENCES project (org_id, id),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, run_id) REFERENCES run (org_id, id) ON DELETE CASCADE
);

ALTER TABLE checkout_lease ENABLE ROW LEVEL SECURITY;
ALTER TABLE checkout_lease FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON checkout_lease USING (org_id = current_org_id());
GRANT SELECT, INSERT, UPDATE, DELETE ON checkout_lease TO gremlet_app;

ALTER TABLE run DROP CONSTRAINT run_blocked_reason_check;
ALTER TABLE run ADD CONSTRAINT run_blocked_reason_check CHECK (blocked_reason IN (
    'no_worker', 'worker_offline', 'account_missing', 'account_limited', 'capacity',
    'disk_pressure', 'workspace_limit', 'checkout_busy', 'checkout_dirty', 'checkout_unfinished'
));

-- With checkout_busy: the issue whose run holds the checkout.
ALTER TABLE run
    ADD COLUMN blocked_by_issue_id uuid,
    ADD FOREIGN KEY (org_id, blocked_by_issue_id) REFERENCES issue (org_id, id);

-- A run that leaves its worker, by ending, by a refusal, or by an attempt taken back, gives the
-- checkout up whatever code path moved it, and the dispatcher looks again at once.
CREATE FUNCTION checkout_lease_release() RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    DELETE FROM checkout_lease WHERE run_id = NEW.id;
    IF FOUND THEN
        PERFORM orchestration_wake(NEW.org_id, now());
    END IF;
    RETURN NULL;
END
$$;

CREATE TRIGGER checkout_lease_release AFTER UPDATE OF state ON run
    FOR EACH ROW WHEN (NEW.state IN ('queued', 'ended') AND OLD.state IS DISTINCT FROM NEW.state)
    EXECUTE FUNCTION checkout_lease_release();

-- A member's existing checkout that the machine's owner registered on the worker.
ALTER TABLE worker_repository
    ADD COLUMN checkout_path text CHECK (length(checkout_path) BETWEEN 1 AND 4096);

-- The features of the worker's last Hello that the platform accepted, for example
-- workspace.shared.v1.
ALTER TABLE worker
    ADD COLUMN features text[] NOT NULL DEFAULT '{}' CHECK (cardinality(features) <= 100);
