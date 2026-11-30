DROP TABLE member;
DROP TABLE organization;
DROP TABLE client_session;
DROP TABLE app_user;
DROP FUNCTION current_org_id();
REVOKE USAGE ON SCHEMA public FROM gremlet_app;
