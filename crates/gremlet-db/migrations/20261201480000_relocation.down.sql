UPDATE run SET stop_reason = 'held' WHERE stop_reason = 'moving';
ALTER TABLE run DROP CONSTRAINT run_stop_reason_check;
ALTER TABLE run ADD CONSTRAINT run_stop_reason_check
    CHECK (stop_reason IN ('stopped', 'held', 'reassigned', 'closed'));

UPDATE hold SET reason = 'paused' WHERE reason = 'moving';
ALTER TABLE hold DROP CONSTRAINT hold_reason_check;
ALTER TABLE hold ADD CONSTRAINT hold_reason_check
    CHECK (reason IN ('stopped', 'paused', 'budget', 'no_progress'));

ALTER TABLE worker DROP COLUMN protocol_minor;

ALTER TABLE workspace_checkpoint DROP COLUMN git_operation;

ALTER TABLE issue
    DROP CONSTRAINT issue_target_check,
    DROP COLUMN target_pool,
    DROP COLUMN target_worker_id;

DROP TABLE relocation_issue;
DROP TABLE relocation;
