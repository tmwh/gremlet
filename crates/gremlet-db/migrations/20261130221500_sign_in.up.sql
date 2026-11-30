-- Sign-in, first-run setup, and the change feed stream (architecture sections
-- 10.1, 11.3, and 11.5; INS-2).

-- The one-time code that creating the first administrator requires. One row at
-- most, and none once a user exists. Only the platform's own connection reads it.
CREATE TABLE instance_setup (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    code_hash bytea NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);

-- A signed-in person's own memberships, readable before an organization is chosen:
-- a transaction that sets gremlet.user_id (and no gremlet.org_id) sees that
-- person's member rows and the organizations they belong to, and nothing else.
CREATE FUNCTION current_user_id() RETURNS uuid
LANGUAGE sql STABLE
AS $$ SELECT nullif(current_setting('gremlet.user_id', true), '')::uuid $$;

GRANT EXECUTE ON FUNCTION current_user_id() TO gremlet_app;

CREATE POLICY own_membership ON member FOR SELECT USING (user_id = current_user_id());
CREATE POLICY member_of ON organization FOR SELECT
    USING (id IN (SELECT org_id FROM member WHERE user_id = current_user_id()));

GRANT INSERT, UPDATE (revoked_at) ON client_session TO gremlet_app;

-- The change feed is read in transaction order (architecture section 11.3).
CREATE INDEX change_event_org_id_txid_idx ON change_event (org_id, txid);
