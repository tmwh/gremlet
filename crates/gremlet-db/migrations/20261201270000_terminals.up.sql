-- One record for every terminal a person opens through the relay (architecture section 7.8,
-- D71): the sign-in terminal of a worker's login and the workspace terminal of an issue. The
-- row is the terminal's audit record: who opened it, on which issue and worker, when it closed
-- and why. Nothing typed or printed is ever stored.
ALTER TABLE sign_in_terminal RENAME TO terminal;
ALTER INDEX sign_in_terminal_pkey RENAME TO terminal_pkey;
ALTER INDEX sign_in_terminal_ticket_hash_key RENAME TO terminal_ticket_hash_key;
ALTER INDEX sign_in_terminal_account_id_idx RENAME TO terminal_account_id_idx;

ALTER TABLE terminal
    ADD COLUMN kind text NOT NULL DEFAULT 'sign_in' CHECK (kind IN ('sign_in', 'workspace')),
    ALTER COLUMN account_id DROP NOT NULL,
    ADD COLUMN issue_id uuid,
    ADD COLUMN workspace_id uuid,
    -- A workspace terminal whose client went away, waiting for a reattach within the grace.
    ADD COLUMN detached_at timestamptz,
    ADD COLUMN closed_at timestamptz,
    ADD COLUMN close_reason text CHECK (close_reason IN (
        'closed', 'exited', 'idle', 'disconnected', 'issue_closed', 'workspace_released',
        'worker_gone'
    )),
    ADD CHECK ((closed_at IS NULL) = (close_reason IS NULL)),
    ADD CHECK ((kind = 'sign_in') = (account_id IS NOT NULL)),
    ADD CHECK ((kind = 'workspace') = (issue_id IS NOT NULL AND workspace_id IS NOT NULL)),
    ADD FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    ADD FOREIGN KEY (org_id, workspace_id) REFERENCES workspace (org_id, id) ON DELETE CASCADE;
ALTER TABLE terminal ALTER COLUMN kind DROP DEFAULT;

CREATE INDEX terminal_open_member_idx ON terminal (member_id) WHERE closed_at IS NULL;
CREATE INDEX terminal_open_worker_idx ON terminal (worker_id) WHERE closed_at IS NULL;
CREATE INDEX terminal_open_issue_idx ON terminal (issue_id) WHERE closed_at IS NULL;

GRANT UPDATE (ticket_hash, expires_at, detached_at, closed_at, close_reason) ON terminal
    TO gremlet_app;
