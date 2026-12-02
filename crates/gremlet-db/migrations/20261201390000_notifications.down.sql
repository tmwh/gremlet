DROP TRIGGER orchestration_wake ON notification;
REVOKE UPDATE (push_kinds) ON member FROM gremlet_app;
ALTER TABLE member DROP COLUMN push_kinds;
DROP TABLE push_subscription;
DROP TABLE notification;
