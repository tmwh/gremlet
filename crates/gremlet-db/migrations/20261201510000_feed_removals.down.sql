DELETE FROM change_event WHERE operation = 'removed';
ALTER TABLE change_event DROP CONSTRAINT change_event_operation_check;
ALTER TABLE change_event ADD CONSTRAINT change_event_operation_check
    CHECK (operation IN ('created', 'updated', 'deleted'));
