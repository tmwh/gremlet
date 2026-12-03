-- Repository access per repository (TEAM-20): a team's level for one of its project's
-- repositories over the level set on the team, and an agent's for one of them, only narrower than
-- its team's. A repository with no row takes the level above it.
ALTER TABLE team ADD UNIQUE (org_id, project_id, id);
ALTER TABLE agent ADD UNIQUE (org_id, team_id, id);
ALTER TABLE project_repository ADD UNIQUE (org_id, project_id, id);

CREATE TABLE team_repository_access (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    project_id uuid NOT NULL,
    team_id uuid NOT NULL,
    repository_id uuid NOT NULL,
    repo_access text NOT NULL CHECK (repo_access IN ('write', 'read', 'none')),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (team_id, repository_id),
    FOREIGN KEY (org_id, project_id, team_id) REFERENCES team (org_id, project_id, id),
    FOREIGN KEY (org_id, project_id, repository_id)
        REFERENCES project_repository (org_id, project_id, id)
);

CREATE TABLE agent_repository_access (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    project_id uuid NOT NULL,
    team_id uuid NOT NULL,
    agent_id uuid NOT NULL,
    repository_id uuid NOT NULL,
    repo_access text NOT NULL CHECK (repo_access IN ('write', 'read', 'none')),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (agent_id, repository_id),
    FOREIGN KEY (org_id, team_id, agent_id) REFERENCES agent (org_id, team_id, id),
    FOREIGN KEY (org_id, project_id, repository_id)
        REFERENCES project_repository (org_id, project_id, id)
);

ALTER TABLE team_repository_access ENABLE ROW LEVEL SECURITY;
ALTER TABLE team_repository_access FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON team_repository_access USING (org_id = current_org_id());

ALTER TABLE agent_repository_access ENABLE ROW LEVEL SECURITY;
ALTER TABLE agent_repository_access FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON agent_repository_access USING (org_id = current_org_id());

GRANT SELECT, INSERT, DELETE ON team_repository_access, agent_repository_access TO gremlet_app;
