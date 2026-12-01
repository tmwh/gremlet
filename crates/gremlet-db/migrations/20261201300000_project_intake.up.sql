-- A project's intake (D68): the team that gets an unassigned issue no routing rule matches, and
-- the ordered rules that route an issue by its labels to a team of the project.
ALTER TABLE project ADD COLUMN intake_team_id uuid;
ALTER TABLE project
    ADD CONSTRAINT project_intake_team_id_fkey
    FOREIGN KEY (intake_team_id, id) REFERENCES team (id, project_id);

CREATE TABLE routing_rule (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    project_id uuid NOT NULL,
    position integer NOT NULL CHECK (position >= 1),
    labels text[] NOT NULL CHECK (cardinality(labels) BETWEEN 1 AND 20),
    team_id uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (project_id, position),
    FOREIGN KEY (org_id, project_id) REFERENCES project (org_id, id),
    FOREIGN KEY (team_id, project_id) REFERENCES team (id, project_id)
);

CREATE INDEX routing_rule_team_id_idx ON routing_rule (team_id);

-- Every change of an issue's assignee and how it was made. A rule is recorded by its position and
-- labels at the time, since setting the rules replaces them.
CREATE TABLE issue_assignment (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    team_id uuid,
    member_id uuid,
    how text NOT NULL CHECK (how IN ('person', 'team', 'rule', 'intake', 'send_back')),
    rule_position integer,
    rule_labels text[],
    actor_member_id uuid,
    actor_team_id uuid,
    comment_id uuid,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    CHECK (team_id IS NULL OR member_id IS NULL),
    CHECK ((how = 'rule') = (rule_position IS NOT NULL AND rule_labels IS NOT NULL)),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, team_id) REFERENCES team (org_id, id),
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id),
    FOREIGN KEY (org_id, actor_member_id) REFERENCES member (org_id, id),
    FOREIGN KEY (org_id, actor_team_id) REFERENCES team (org_id, id),
    FOREIGN KEY (org_id, comment_id) REFERENCES comment (org_id, id)
);

CREATE INDEX issue_assignment_issue_id_idx ON issue_assignment (issue_id, created_at);

ALTER TABLE routing_rule ENABLE ROW LEVEL SECURITY;
ALTER TABLE routing_rule FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON routing_rule USING (org_id = current_org_id());
ALTER TABLE issue_assignment ENABLE ROW LEVEL SECURITY;
ALTER TABLE issue_assignment FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON issue_assignment USING (org_id = current_org_id());

GRANT SELECT, INSERT, DELETE ON routing_rule TO gremlet_app;
GRANT SELECT, INSERT ON issue_assignment TO gremlet_app;
