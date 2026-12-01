-- Serves the lookup that refuses a backfilled event whose item the issue's transcript already holds.
CREATE INDEX transcript_event_item_idx ON transcript_event (issue_id, item_id) WHERE item_id <> '';
