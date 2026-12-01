-- A change can tell a reader they no longer see an entity (architecture section 11.5).
ALTER TABLE change_event DROP CONSTRAINT change_event_operation_check;
ALTER TABLE change_event ADD CONSTRAINT change_event_operation_check
    CHECK (operation IN ('created', 'updated', 'deleted', 'removed'));
