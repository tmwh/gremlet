-- Drives (architecture section 8.8, DRV-1): one Drive per organization, project, team, and
-- member, made on its first write. A file keeps every version it ever had; deleting a file
-- marks it, and a later write or restore brings it back. The bytes are in the blob store,
-- addressed by hash, like attachments.

CREATE TABLE drive (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    scope_type text NOT NULL CHECK (scope_type IN ('organization', 'project', 'team', 'member')),
    project_id uuid,
    team_id uuid,
    member_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id),
    CHECK (
        (scope_type = 'organization' AND project_id IS NULL AND team_id IS NULL AND member_id IS NULL)
        OR (scope_type = 'project' AND project_id IS NOT NULL AND team_id IS NULL AND member_id IS NULL)
        OR (scope_type = 'team' AND project_id IS NULL AND team_id IS NOT NULL AND member_id IS NULL)
        OR (scope_type = 'member' AND project_id IS NULL AND team_id IS NULL AND member_id IS NOT NULL)
    ),
    FOREIGN KEY (org_id, project_id) REFERENCES project (org_id, id),
    FOREIGN KEY (org_id, team_id) REFERENCES team (org_id, id),
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id)
);

-- One Drive per scope.
CREATE UNIQUE INDEX drive_scope ON drive
    (org_id, scope_type, (coalesce(project_id, team_id, member_id, org_id)));

CREATE TABLE drive_file (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    drive_id uuid NOT NULL,
    path text NOT NULL CHECK (length(path) BETWEEN 1 AND 1024),
    current_version integer NOT NULL DEFAULT 1 CHECK (current_version > 0),
    deleted_at timestamptz,
    -- Who deleted it, as a version names its author; null while the file is kept.
    deleted_by_member_id uuid,
    deleted_by_team_id uuid,
    deleted_by_agent text CHECK (length(deleted_by_agent) BETWEEN 1 AND 255),
    deleted_by_run_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id),
    UNIQUE (drive_id, path),
    CHECK ((deleted_at IS NULL) = (deleted_by_member_id IS NULL)),
    CHECK ((deleted_by_team_id IS NULL) = (deleted_by_run_id IS NULL)
        AND (deleted_by_team_id IS NULL) = (deleted_by_agent IS NULL)),
    FOREIGN KEY (org_id, drive_id) REFERENCES drive (org_id, id),
    FOREIGN KEY (org_id, deleted_by_member_id) REFERENCES member (org_id, id),
    FOREIGN KEY (org_id, deleted_by_team_id) REFERENCES team (org_id, id),
    FOREIGN KEY (org_id, deleted_by_run_id) REFERENCES run (org_id, id)
);

-- A version never changes. A person's write names the person; a team's names the team, the
-- agent, and the run, with the run's responsible member. A restore names the version whose
-- content it copied. A run's write-back names the version the run started from, and when the
-- file had moved on since, the newer version it replaced.
CREATE TABLE drive_file_version (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    file_id uuid NOT NULL,
    version integer NOT NULL CHECK (version > 0),
    blob_hash bytea NOT NULL,
    size bigint NOT NULL CHECK (size > 0),
    media_type text NOT NULL CHECK (length(media_type) BETWEEN 1 AND 255),
    written_by_member_id uuid NOT NULL,
    written_by_team_id uuid,
    written_by_agent text CHECK (length(written_by_agent) BETWEEN 1 AND 255),
    written_by_run_id uuid,
    -- The team whose agent wrote the content, for its provenance: the writer's team, or for a
    -- restore the restored version's. Null for a member's content.
    content_team_id uuid,
    restored_from_version integer CHECK (restored_from_version > 0),
    replaced_version integer CHECK (replaced_version > 0),
    started_from_version integer CHECK (started_from_version >= 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (file_id, version),
    CHECK ((written_by_team_id IS NULL) = (written_by_run_id IS NULL)
        AND (written_by_team_id IS NULL) = (written_by_agent IS NULL)),
    FOREIGN KEY (org_id, file_id) REFERENCES drive_file (org_id, id),
    FOREIGN KEY (org_id, blob_hash) REFERENCES blob (org_id, hash),
    FOREIGN KEY (org_id, written_by_member_id) REFERENCES member (org_id, id),
    FOREIGN KEY (org_id, written_by_team_id) REFERENCES team (org_id, id),
    FOREIGN KEY (org_id, written_by_run_id) REFERENCES run (org_id, id),
    FOREIGN KEY (org_id, content_team_id) REFERENCES team (org_id, id)
);

-- Whether a reader may see a Drive: the read rule for people and for teams alike. A person
-- ($4 null) reads the organization's Drive, a project's and a team's as the project and the
-- team are visible to them, and their own member Drive only; an owner or admin ($3) sees
-- private projects and teams, and no other member's Drive. A team ($4) reads only the three
-- Drives of its run: the organization's, its project's, and its own. No team reads a member's
-- Drive: the run's responsible member is whoever the issue was handed to, without their
-- consent.
CREATE FUNCTION drive_readable(drive_id uuid, viewer_member_id uuid, see_private boolean,
    reader_team_id uuid)
RETURNS boolean
LANGUAGE sql STABLE
AS $$
    SELECT EXISTS (
        SELECT 1 FROM drive d
        WHERE d.id = $1
          AND CASE WHEN $4 IS NOT NULL THEN
                d.scope_type = 'organization'
                OR (d.scope_type = 'project'
                    AND d.project_id = (SELECT t.project_id FROM team t WHERE t.id = $4))
                OR (d.scope_type = 'team' AND d.team_id = $4)
            ELSE
                d.scope_type = 'organization'
                OR (d.scope_type = 'project' AND ($3 OR EXISTS (
                    SELECT 1 FROM project p
                    WHERE p.id = d.project_id AND p.visibility = 'organization')))
                OR (d.scope_type = 'team' AND ($3 OR EXISTS (
                    SELECT 1 FROM team t JOIN project p ON p.id = t.project_id
                    WHERE t.id = d.team_id AND t.visibility = 'organization'
                      AND p.visibility = 'organization')))
                OR (d.scope_type = 'member' AND d.member_id = $2)
            END
    )
$$;

CREATE INDEX drive_file_version_file_idx ON drive_file_version (file_id, version DESC);

ALTER TABLE drive ENABLE ROW LEVEL SECURITY;
ALTER TABLE drive FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON drive USING (org_id = current_org_id());

ALTER TABLE drive_file ENABLE ROW LEVEL SECURITY;
ALTER TABLE drive_file FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON drive_file USING (org_id = current_org_id());

ALTER TABLE drive_file_version ENABLE ROW LEVEL SECURITY;
ALTER TABLE drive_file_version FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON drive_file_version USING (org_id = current_org_id());

GRANT SELECT, INSERT ON drive, drive_file_version TO gremlet_app;
GRANT SELECT, INSERT, UPDATE ON drive_file TO gremlet_app;
