DROP TABLE access_grant;
REVOKE UPDATE (role) ON member FROM gremlet_app;
DROP TRIGGER invitation_route ON invitation;
DROP FUNCTION invitation_route_on_insert();
DROP TABLE invitation_route;
DROP TABLE invitation;
