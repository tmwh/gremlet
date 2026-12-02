-- Team templates as trees (architecture section 9.11; ORG-2, ORG-11, ORG-16). A template is
-- named by its slug in the organization, and its content is in versions that never change once
-- published. A version is one team: its node, and optionally a new project it works in. Its
-- child entries reference other templates at pinned versions, so a department template is used
-- inside a company template without being copied.
--
-- Every table is tenant data under the forced tenant policy. Versions and child entries are
-- written once and never updated. A trigger refuses a child entry whose closure reaches the
-- version that lists it, so the templates form no cycle.

CREATE TABLE team_template (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    slug text NOT NULL CHECK (slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND length(slug) <= 60),
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    description text NOT NULL DEFAULT '' CHECK (length(description) <= 2000),
    source text NOT NULL CHECK (source IN ('builtin', 'imported', 'authored')),
    current_version integer NOT NULL CHECK (current_version > 0),
    created_by_member_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    archived_at timestamptz,
    UNIQUE (org_id, id),
    UNIQUE (org_id, slug),
    FOREIGN KEY (org_id, created_by_member_id) REFERENCES member (org_id, id)
);

CREATE TABLE team_template_version (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    template_id uuid NOT NULL,
    version integer NOT NULL CHECK (version > 0),
    node jsonb NOT NULL CHECK (jsonb_typeof(node) = 'object'),
    project jsonb CHECK (jsonb_typeof(project) = 'object'),
    note text NOT NULL DEFAULT '' CHECK (length(note) <= 2000),
    published_by_member_id uuid,
    published_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id),
    UNIQUE (template_id, id),
    UNIQUE (template_id, version),
    FOREIGN KEY (org_id, template_id) REFERENCES team_template (org_id, id),
    FOREIGN KEY (org_id, published_by_member_id) REFERENCES member (org_id, id)
);

CREATE TABLE team_template_child (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    parent_version_id uuid NOT NULL,
    key text NOT NULL CHECK (key ~ '^[a-z0-9]+(-[a-z0-9]+)*$' AND length(key) <= 60),
    position integer NOT NULL CHECK (position >= 0),
    child_template_id uuid NOT NULL,
    child_version_id uuid NOT NULL,
    min_standing integer NOT NULL CHECK (min_standing >= 0),
    max_total integer NOT NULL CHECK (max_total >= 1 AND max_total >= min_standing),
    project text NOT NULL DEFAULT 'inherit' CHECK (project IN ('inherit', 'own')),
    UNIQUE (org_id, id),
    UNIQUE (parent_version_id, key),
    FOREIGN KEY (org_id, parent_version_id) REFERENCES team_template_version (org_id, id),
    FOREIGN KEY (org_id, child_template_id) REFERENCES team_template (org_id, id),
    FOREIGN KEY (child_template_id, child_version_id) REFERENCES team_template_version (template_id, id)
);

CREATE INDEX team_template_child_child_version_id_idx ON team_template_child (child_version_id);

CREATE FUNCTION team_template_check_cycle() RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF EXISTS (
        WITH RECURSIVE down AS (
            SELECT NEW.child_version_id AS version_id, 1 AS n
            UNION ALL
            SELECT c.child_version_id, down.n + 1
            FROM team_template_child c JOIN down ON c.parent_version_id = down.version_id
            WHERE down.n < 64
        )
        SELECT 1 FROM down WHERE version_id = NEW.parent_version_id
    ) THEN
        RAISE EXCEPTION 'template tree: a template cannot contain itself, directly or through others'
            USING ERRCODE = 'check_violation';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER team_template_check_cycle
    BEFORE INSERT ON team_template_child
    FOR EACH ROW EXECUTE FUNCTION team_template_check_cycle();

-- The template version a team was instantiated from, and the child entry of its parent's
-- template it fills. A later version is not applied to the team (D62).
ALTER TABLE team
    ADD COLUMN template_version_id uuid,
    ADD COLUMN template_child_id uuid,
    ADD FOREIGN KEY (org_id, template_version_id) REFERENCES team_template_version (org_id, id),
    ADD FOREIGN KEY (org_id, template_child_id) REFERENCES team_template_child (org_id, id);

ALTER TABLE team_template ENABLE ROW LEVEL SECURITY;
ALTER TABLE team_template FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON team_template USING (org_id = current_org_id());

ALTER TABLE team_template_version ENABLE ROW LEVEL SECURITY;
ALTER TABLE team_template_version FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON team_template_version USING (org_id = current_org_id());

ALTER TABLE team_template_child ENABLE ROW LEVEL SECURITY;
ALTER TABLE team_template_child FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON team_template_child USING (org_id = current_org_id());

GRANT SELECT, INSERT, UPDATE ON team_template TO gremlet_app;
GRANT SELECT, INSERT ON team_template_version, team_template_child TO gremlet_app;
