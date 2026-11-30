DROP INDEX change_event_org_id_txid_idx;
REVOKE INSERT, UPDATE (revoked_at) ON client_session FROM gremlet_app;
DROP POLICY member_of ON organization;
DROP POLICY own_membership ON member;
DROP FUNCTION current_user_id();
DROP TABLE instance_setup;
