-- A key the client makes up for an issue it creates (API-4): creating again with the same key
-- returns the first issue instead of making another, so a send whose answer was lost can be
-- repeated. Unique within the organization, as a comment's is.
ALTER TABLE issue ADD COLUMN client_key text CHECK (length(client_key) BETWEEN 1 AND 100);
ALTER TABLE issue ADD CONSTRAINT issue_org_id_client_key_key UNIQUE (org_id, client_key);
