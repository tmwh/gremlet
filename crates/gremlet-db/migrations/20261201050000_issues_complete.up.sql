-- Issues complete (architecture section 8.5): every issue belongs to a project, which numbers
-- it; assignees, parents, labels, relations, comments with their delivery, mentions, and each
-- member's read state.
--
-- The data steps below run as the table owner, so row-level security is switched off for
-- the three tables they touch and forced again after them.

ALTER TABLE project NO FORCE ROW LEVEL SECURITY;
ALTER TABLE project_key NO FORCE ROW LEVEL SECURITY;
ALTER TABLE issue NO FORCE ROW LEVEL SECURITY;

-- Every organization gets a project with its issue prefix as the key, which holds the issues
-- numbered so far and continues their numbering.
INSERT INTO project (id, org_id, key, name, next_issue_number)
SELECT gen_random_uuid(), o.id, o.issue_prefix, o.name, o.next_issue_number
FROM organization o
WHERE NOT EXISTS (SELECT 1 FROM project_key k WHERE k.org_id = o.id AND k.key = o.issue_prefix);

INSERT INTO project_key (id, org_id, project_id, key)
SELECT gen_random_uuid(), p.org_id, p.id, p.key
FROM project p
WHERE NOT EXISTS (SELECT 1 FROM project_key k WHERE k.project_id = p.id);

UPDATE project p
SET next_issue_number = greatest(p.next_issue_number, o.next_issue_number)
FROM organization o
JOIN project_key k ON k.org_id = o.id AND k.key = o.issue_prefix
WHERE p.id = k.project_id;

ALTER TABLE issue
    ADD COLUMN project_id uuid,
    ADD COLUMN assignee_team_id uuid,
    ADD COLUMN assignee_member_id uuid,
    ADD COLUMN parent_issue_id uuid,
    ADD COLUMN due_date date;

UPDATE issue i
SET project_id = k.project_id
FROM organization o
JOIN project_key k ON k.org_id = o.id AND k.key = o.issue_prefix
WHERE o.id = i.org_id;

ALTER TABLE issue ALTER COLUMN project_id SET NOT NULL;

-- Numbers are per project now. Moving an issue gives it a new number in the target project.
ALTER TABLE issue DROP CONSTRAINT issue_org_id_number_key;
ALTER TABLE issue
    ADD CONSTRAINT issue_project_id_number_key UNIQUE (project_id, number),
    ADD CONSTRAINT issue_org_id_id_key UNIQUE (org_id, id),
    ADD CONSTRAINT issue_one_assignee CHECK (assignee_team_id IS NULL OR assignee_member_id IS NULL),
    ADD FOREIGN KEY (org_id, project_id) REFERENCES project (org_id, id),
    ADD FOREIGN KEY (assignee_team_id, project_id) REFERENCES team (id, project_id),
    ADD FOREIGN KEY (org_id, assignee_member_id) REFERENCES member (org_id, id),
    ADD FOREIGN KEY (org_id, parent_issue_id) REFERENCES issue (org_id, id);

CREATE INDEX issue_project_id_idx ON issue (project_id);
CREATE INDEX issue_assignee_team_id_idx ON issue (assignee_team_id) WHERE assignee_team_id IS NOT NULL;
CREATE INDEX issue_assignee_member_id_idx ON issue (assignee_member_id) WHERE assignee_member_id IS NOT NULL;
CREATE INDEX issue_parent_issue_id_idx ON issue (parent_issue_id) WHERE parent_issue_id IS NOT NULL;

-- Sub-issues form a tree: a trigger refuses an issue that would be its own ancestor.
CREATE FUNCTION issue_check_parent() RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF NEW.parent_issue_id IS NULL THEN
        RETURN NEW;
    END IF;
    IF NEW.parent_issue_id = NEW.id OR EXISTS (
        WITH RECURSIVE up AS (
            SELECT id, parent_issue_id, 1 AS n FROM issue WHERE id = NEW.parent_issue_id
            UNION ALL
            SELECT i.id, i.parent_issue_id, up.n + 1 FROM issue i JOIN up ON i.id = up.parent_issue_id WHERE up.n < 64
        )
        SELECT 1 FROM up WHERE id = NEW.id
    ) THEN
        RAISE EXCEPTION 'issue tree: an issue cannot be a sub-issue of itself or of its own sub-issue'
            USING ERRCODE = 'check_violation';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER issue_check_parent
    BEFORE INSERT OR UPDATE OF parent_issue_id ON issue
    FOR EACH ROW EXECUTE FUNCTION issue_check_parent();

-- Every key an issue has had; the current one is (issue.project_id, issue.number).
CREATE TABLE issue_key (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    project_id uuid NOT NULL,
    number bigint NOT NULL CHECK (number > 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (project_id, number),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, project_id) REFERENCES project (org_id, id)
);

CREATE INDEX issue_key_issue_id_idx ON issue_key (issue_id);

INSERT INTO issue_key (id, org_id, issue_id, project_id, number)
SELECT gen_random_uuid(), org_id, id, project_id, number FROM issue;

CREATE TABLE label (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 50),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id)
);

CREATE UNIQUE INDEX label_org_id_lower_name_key ON label (org_id, lower(name));

CREATE TABLE issue_label (
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    label_id uuid NOT NULL,
    PRIMARY KEY (issue_id, label_id),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, label_id) REFERENCES label (org_id, id)
);

CREATE INDEX issue_label_label_id_idx ON issue_label (label_id);

-- A blocks relation says issue_id blocks related_issue_id. A relates relation is stored once,
-- with the smaller id first.
CREATE TABLE issue_relation (
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    related_issue_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('blocks', 'relates')),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (issue_id, related_issue_id, kind),
    CHECK (issue_id <> related_issue_id),
    CHECK (kind <> 'relates' OR issue_id < related_issue_id),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, related_issue_id) REFERENCES issue (org_id, id)
);

CREATE INDEX issue_relation_related_issue_id_idx ON issue_relation (related_issue_id);

-- The conversation of an issue, and the chat of its team (D24). delivery says how a message
-- reaches a working team; delivery_state is where it is. The run that took a message is
-- recorded when runs exist.
CREATE TABLE comment (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    author_member_id uuid,
    author_agent_id uuid REFERENCES agent (id),
    body text NOT NULL CHECK (length(body) BETWEEN 1 AND 100000),
    delivery text NOT NULL DEFAULT 'trigger' CHECK (delivery IN ('trigger', 'steer', 'interrupt', 'queue')),
    delivery_state text NOT NULL DEFAULT 'pending'
        CHECK (delivery_state IN ('pending', 'delivered', 'accepted', 'converted', 'canceled')),
    client_key text CHECK (length(client_key) BETWEEN 1 AND 100),
    created_at timestamptz NOT NULL DEFAULT now(),
    edited_at timestamptz,
    UNIQUE (org_id, id),
    UNIQUE (org_id, client_key),
    CHECK ((author_member_id IS NULL) <> (author_agent_id IS NULL)),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, author_member_id) REFERENCES member (org_id, id)
);

CREATE INDEX comment_issue_id_idx ON comment (issue_id, id);

CREATE TABLE comment_mention (
    org_id uuid NOT NULL REFERENCES organization (id),
    comment_id uuid NOT NULL,
    member_id uuid NOT NULL,
    PRIMARY KEY (comment_id, member_id),
    FOREIGN KEY (org_id, comment_id) REFERENCES comment (org_id, id),
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id)
);

CREATE INDEX comment_mention_member_id_idx ON comment_mention (member_id);

-- Read state lives on the server, per member and issue, so every client agrees (NTF-1).
CREATE TABLE issue_read_state (
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    member_id uuid NOT NULL,
    last_read_at timestamptz NOT NULL,
    PRIMARY KEY (issue_id, member_id),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id)
);

ALTER TABLE issue_key ENABLE ROW LEVEL SECURITY;
ALTER TABLE issue_key FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON issue_key USING (org_id = current_org_id());

ALTER TABLE label ENABLE ROW LEVEL SECURITY;
ALTER TABLE label FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON label USING (org_id = current_org_id());

ALTER TABLE issue_label ENABLE ROW LEVEL SECURITY;
ALTER TABLE issue_label FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON issue_label USING (org_id = current_org_id());

ALTER TABLE issue_relation ENABLE ROW LEVEL SECURITY;
ALTER TABLE issue_relation FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON issue_relation USING (org_id = current_org_id());

ALTER TABLE comment ENABLE ROW LEVEL SECURITY;
ALTER TABLE comment FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON comment USING (org_id = current_org_id());

ALTER TABLE comment_mention ENABLE ROW LEVEL SECURITY;
ALTER TABLE comment_mention FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON comment_mention USING (org_id = current_org_id());

ALTER TABLE issue_read_state ENABLE ROW LEVEL SECURITY;
ALTER TABLE issue_read_state FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON issue_read_state USING (org_id = current_org_id());

ALTER TABLE project FORCE ROW LEVEL SECURITY;
ALTER TABLE project_key FORCE ROW LEVEL SECURITY;
ALTER TABLE issue FORCE ROW LEVEL SECURITY;

-- The counter moved to the project.
ALTER TABLE organization DROP COLUMN next_issue_number;

GRANT SELECT, INSERT ON issue_key, comment_mention TO gremlet_app;
GRANT SELECT, INSERT, DELETE ON issue_label, issue_relation TO gremlet_app;
GRANT SELECT, INSERT ON label TO gremlet_app;
GRANT SELECT, INSERT, UPDATE ON comment, issue_read_state TO gremlet_app;
