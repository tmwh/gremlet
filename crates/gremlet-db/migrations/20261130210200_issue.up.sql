-- Issues (architecture section 8.5). Assignees, projects, goals, and relations
-- arrive with the tables they reference.

CREATE TABLE issue (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    number bigint NOT NULL CHECK (number > 0),
    title text NOT NULL CHECK (length(title) BETWEEN 1 AND 500),
    description text NOT NULL DEFAULT '',
    status text NOT NULL DEFAULT 'todo'
        CHECK (status IN ('backlog', 'todo', 'in_progress', 'in_review', 'needs_you', 'blocked', 'done', 'canceled')),
    priority text NOT NULL DEFAULT 'none' CHECK (priority IN ('none', 'low', 'medium', 'high', 'urgent')),
    responsible_member_id uuid NOT NULL,
    created_by_member_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    closed_at timestamptz,
    archived_at timestamptz,
    UNIQUE (org_id, number),
    FOREIGN KEY (org_id, responsible_member_id) REFERENCES member (org_id, id),
    FOREIGN KEY (org_id, created_by_member_id) REFERENCES member (org_id, id)
);

ALTER TABLE issue ENABLE ROW LEVEL SECURITY;
ALTER TABLE issue FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON issue USING (org_id = current_org_id());

GRANT SELECT, INSERT, UPDATE ON issue TO gremlet_app;
