-- The rows the operation registry writes with every mutation (architecture
-- sections 8.8, 9.1, and 11.3): the audit log and the change feed.

CREATE TABLE audit_event (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    seq bigint NOT NULL CHECK (seq > 0),
    occurred_at timestamptz NOT NULL,
    principal_type text NOT NULL CHECK (principal_type IN ('member', 'team', 'system')),
    principal_id uuid NOT NULL,
    on_behalf_of_member_id uuid,
    via text NOT NULL CHECK (via IN ('ui', 'api', 'mcp_remote', 'mcp_injected', 'routine', 'system')),
    operation text NOT NULL,
    resource_type text,
    resource_id uuid,
    decision text NOT NULL CHECK (decision IN ('allowed', 'denied')),
    summary text NOT NULL,
    previous_hash bytea CHECK ((seq = 1) = (previous_hash IS NULL)),
    hash bytea NOT NULL,
    UNIQUE (org_id, seq)
);

CREATE TABLE change_event (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    txid xid8 NOT NULL DEFAULT pg_current_xact_id(),
    entity_type text NOT NULL,
    entity_id uuid NOT NULL,
    operation text NOT NULL CHECK (operation IN ('created', 'updated', 'deleted')),
    data jsonb NOT NULL,
    audience text NOT NULL,
    occurred_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX change_event_org_id_id_idx ON change_event (org_id, id);

ALTER TABLE audit_event ENABLE ROW LEVEL SECURITY;
ALTER TABLE audit_event FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON audit_event USING (org_id = current_org_id());

ALTER TABLE change_event ENABLE ROW LEVEL SECURITY;
ALTER TABLE change_event FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON change_event USING (org_id = current_org_id());

GRANT SELECT, INSERT ON audit_event, change_event TO gremlet_app;
