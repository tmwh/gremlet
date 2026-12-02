REVOKE UPDATE (decided_at) ON workspace_checkpoint FROM gremlet_app;
DELETE FROM workspace_checkpoint c
WHERE c.kind = 'leftover' AND c.decided_at IS NOT NULL
  AND NOT EXISTS (SELECT 1 FROM workspace_checkpoint d WHERE d.base_id = c.id);
ALTER TABLE workspace_checkpoint DROP COLUMN decided_at;
