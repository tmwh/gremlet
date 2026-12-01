DROP INDEX notification_updates_unread_idx;

ALTER TABLE notification
    DROP CONSTRAINT notification_resolved_by_check,
    DROP COLUMN moved_to_member_id,
    DROP COLUMN resolved_by_team_id,
    DROP COLUMN resolved_by_member_id,
    DROP COLUMN parts,
    DROP COLUMN team_id;
