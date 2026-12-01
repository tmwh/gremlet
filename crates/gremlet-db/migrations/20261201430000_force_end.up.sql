-- Ending a run without the worker (architecture section 5.9, RUN-17, G4).
--
-- run.state_changed_at: when the run entered its state, kept by a trigger, so a reconciler can
-- tell a run that has been starting or ending too long. run.needs_recovery_since: when the
-- reconciler found the run stuck in a state that should be brief (starting or ending past its
-- timeout, or running with its worker away past the pool's grace period); null otherwise. A
-- workspace checkpoint of kind leftover holds what a fenced attempt's worker still had when it
-- came back: it is kept beside the workspace's checkpoints and never becomes its latest.
ALTER TABLE run
    ADD COLUMN state_changed_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    ADD COLUMN needs_recovery_since timestamptz;

CREATE FUNCTION run_state_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    NEW.state_changed_at := clock_timestamp();
    RETURN NEW;
END
$$;

CREATE TRIGGER run_state_changed BEFORE UPDATE OF state ON run
    FOR EACH ROW WHEN (OLD.state IS DISTINCT FROM NEW.state)
    EXECUTE FUNCTION run_state_changed();

CREATE INDEX run_needs_recovery_idx ON run (issue_id) WHERE needs_recovery_since IS NOT NULL;

ALTER TABLE workspace_checkpoint DROP CONSTRAINT workspace_checkpoint_kind_check;
ALTER TABLE workspace_checkpoint ADD CONSTRAINT workspace_checkpoint_kind_check
    CHECK (kind IN ('auto', 'run_end', 'move', 'manual', 'leftover'));
