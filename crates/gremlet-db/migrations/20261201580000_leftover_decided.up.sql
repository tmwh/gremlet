-- A person's decision on a leftover checkpoint (US-25.4). Taking or discarding a leftover sets
-- decided_at instead of deleting the row: another checkpoint may build on it, and retention
-- removes it, and frees the chunks only it held, once nothing it keeps builds on it.
ALTER TABLE workspace_checkpoint ADD COLUMN decided_at timestamptz;

GRANT UPDATE (decided_at) ON workspace_checkpoint TO gremlet_app;
