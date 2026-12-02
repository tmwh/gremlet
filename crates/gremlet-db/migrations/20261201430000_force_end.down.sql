UPDATE workspace_checkpoint SET kind = 'manual' WHERE kind = 'leftover';
ALTER TABLE workspace_checkpoint DROP CONSTRAINT workspace_checkpoint_kind_check;
ALTER TABLE workspace_checkpoint ADD CONSTRAINT workspace_checkpoint_kind_check
    CHECK (kind IN ('auto', 'run_end', 'move', 'manual'));

DROP INDEX run_needs_recovery_idx;
DROP TRIGGER run_state_changed ON run;
DROP FUNCTION run_state_changed();
ALTER TABLE run
    DROP COLUMN needs_recovery_since,
    DROP COLUMN state_changed_at;
