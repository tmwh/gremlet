DROP TABLE password_reset;

REVOKE UPDATE (deactivated_at, deactivated_by_member_id) ON member FROM gremlet_app;

ALTER TABLE member
    DROP CONSTRAINT member_deactivated_by_fkey,
    DROP CONSTRAINT member_deactivated_check,
    DROP COLUMN deactivated_by_member_id,
    DROP COLUMN deactivated_at;
