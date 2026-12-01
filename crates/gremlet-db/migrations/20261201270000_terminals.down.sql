DELETE FROM terminal WHERE kind = 'workspace';

REVOKE UPDATE (ticket_hash, expires_at, detached_at, closed_at, close_reason) ON terminal
    FROM gremlet_app;
DROP INDEX terminal_open_issue_idx;
DROP INDEX terminal_open_worker_idx;
DROP INDEX terminal_open_member_idx;

ALTER TABLE terminal
    DROP COLUMN close_reason,
    DROP COLUMN closed_at,
    DROP COLUMN detached_at,
    DROP COLUMN workspace_id,
    DROP COLUMN issue_id,
    DROP COLUMN kind,
    ALTER COLUMN account_id SET NOT NULL;

ALTER INDEX terminal_account_id_idx RENAME TO sign_in_terminal_account_id_idx;
ALTER INDEX terminal_ticket_hash_key RENAME TO sign_in_terminal_ticket_hash_key;
ALTER INDEX terminal_pkey RENAME TO sign_in_terminal_pkey;
ALTER TABLE terminal RENAME TO sign_in_terminal;
