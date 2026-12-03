DROP TABLE agent_repository_access;
DROP TABLE team_repository_access;

ALTER TABLE project_repository DROP CONSTRAINT project_repository_org_id_project_id_id_key;
ALTER TABLE agent DROP CONSTRAINT agent_org_id_team_id_id_key;
ALTER TABLE team DROP CONSTRAINT team_org_id_project_id_id_key;
