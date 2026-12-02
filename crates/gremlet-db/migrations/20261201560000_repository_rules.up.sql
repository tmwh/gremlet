-- Repository rules (architecture section 20.3, WP-23): a project's rules in its repository's
-- .gremlet/rules/*.md, read from the default branch's head. Each file is a context_item owned by
-- the project with the source repository, the repository, and the file's path; each version
-- names the commit it was read at. repository_rule_sync keeps the commit the rules come from and
-- the files that were rejected, with the reason.

ALTER TABLE context_item DROP CONSTRAINT context_item_source_check;
ALTER TABLE context_item
    ADD COLUMN project_repository_id uuid,
    ADD COLUMN path text CHECK (length(path) BETWEEN 1 AND 1000),
    ADD CONSTRAINT context_item_source_check CHECK (source IN ('platform', 'repository')),
    ADD CONSTRAINT context_item_repository_check CHECK (
        (source = 'repository') = (project_repository_id IS NOT NULL AND path IS NOT NULL)
        AND (source <> 'repository' OR (owner_type = 'project' AND kind = 'rule'))
    );

-- A repository's rules are archived when the repository is removed from its project, and keep
-- naming it: there is no foreign key, so their versions stay.

-- A repository's rule may share its key with a platform rule of the project or with another
-- repository's rule: the key is unique per owner, kind, source, and repository.
DROP INDEX context_item_owner_key;
CREATE UNIQUE INDEX context_item_owner_key ON context_item
    (org_id, owner_type, coalesce(project_id, team_id, member_id, org_id), kind, source,
     coalesce(project_repository_id, org_id), key);
CREATE INDEX context_item_project_repository_id_idx ON context_item (project_repository_id)
    WHERE project_repository_id IS NOT NULL;

ALTER TABLE context_item_version
    ADD COLUMN source_commit text CHECK (source_commit ~ '^[0-9a-f]{40,64}$');

CREATE TABLE repository_rule_sync (
    org_id uuid NOT NULL REFERENCES organization (id),
    project_repository_id uuid NOT NULL,
    branch text CHECK (length(branch) BETWEEN 1 AND 255),
    commit text CHECK (commit ~ '^[0-9a-f]{40,64}$'),
    note text CHECK (length(note) BETWEEN 1 AND 500),
    synced_at timestamptz NOT NULL DEFAULT now(),
    rejected jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(rejected) = 'array'),
    CHECK ((commit IS NULL) = (note IS NOT NULL)),
    PRIMARY KEY (org_id, project_repository_id),
    FOREIGN KEY (org_id, project_repository_id) REFERENCES project_repository (org_id, id)
        ON DELETE CASCADE
);

ALTER TABLE repository_rule_sync ENABLE ROW LEVEL SECURITY;
ALTER TABLE repository_rule_sync FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON repository_rule_sync USING (org_id = current_org_id());

GRANT SELECT, INSERT, UPDATE ON repository_rule_sync TO gremlet_app;
