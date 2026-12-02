DROP INDEX issue_stuck_idx;
ALTER TABLE issue
    DROP CONSTRAINT issue_stuck_source_fkey,
    DROP CONSTRAINT issue_stuck_check,
    DROP COLUMN stuck_source_issue_id,
    DROP COLUMN stuck_cause;
