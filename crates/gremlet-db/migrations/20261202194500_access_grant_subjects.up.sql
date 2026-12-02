-- A grant is given to a member or to a team (D58, section 10.2). A member's grant opens the
-- project or team to that member; a team's grant opens it to the runs of that team and of the
-- teams above it, and to no member on its own. Exactly one subject is set.
ALTER TABLE access_grant ADD COLUMN subject_team_id uuid;
ALTER TABLE access_grant ALTER COLUMN member_id DROP NOT NULL;
ALTER TABLE access_grant ADD CONSTRAINT access_grant_subject
    CHECK ((member_id IS NULL) <> (subject_team_id IS NULL));
ALTER TABLE access_grant ADD CONSTRAINT access_grant_subject_team_fkey
    FOREIGN KEY (org_id, subject_team_id) REFERENCES team (org_id, id) ON DELETE CASCADE;

CREATE UNIQUE INDEX access_grant_project_subject_team_key
    ON access_grant (org_id, project_id, subject_team_id)
    WHERE project_id IS NOT NULL AND subject_team_id IS NOT NULL;
CREATE UNIQUE INDEX access_grant_team_subject_team_key
    ON access_grant (org_id, team_id, subject_team_id)
    WHERE team_id IS NOT NULL AND subject_team_id IS NOT NULL;
CREATE INDEX access_grant_subject_team_id_idx
    ON access_grant (org_id, subject_team_id) WHERE subject_team_id IS NOT NULL;

-- The one visibility rule, for people and teams alike, now with a team's grants. A team's run
-- sees a private project or team granted to its own team or to a team above it, the same reach
-- team_reach() gives it.
CREATE OR REPLACE FUNCTION project_visible(boolean, uuid) RETURNS boolean
LANGUAGE sql STABLE
AS $$
    SELECT $1 OR EXISTS (
        SELECT 1 FROM project p
        WHERE p.id = $2
          AND (p.visibility = 'organization'
            OR EXISTS (
                SELECT 1 FROM access_grant g
                WHERE g.project_id = p.id AND g.member_id = current_member_id())
            OR EXISTS (
                SELECT 1 FROM access_grant g
                WHERE g.project_id = p.id AND g.subject_team_id IN (SELECT r.id FROM team_reach() r))
            OR EXISTS (
                SELECT 1 FROM team_reach() r JOIN team t ON t.id = r.id
                WHERE t.project_id = p.id)))
$$;

CREATE OR REPLACE FUNCTION team_visible(boolean, uuid) RETURNS boolean
LANGUAGE sql STABLE
AS $$
    SELECT $1 OR EXISTS (
        SELECT 1 FROM team t
        WHERE t.id = $2
          AND project_visible(false, t.project_id)
          AND (t.visibility = 'organization'
            OR EXISTS (
                SELECT 1 FROM access_grant g
                WHERE g.team_id = t.id AND g.member_id = current_member_id())
            OR EXISTS (
                SELECT 1 FROM access_grant g
                WHERE g.team_id = t.id AND g.subject_team_id IN (SELECT r.id FROM team_reach() r))
            OR EXISTS (SELECT 1 FROM team_reach() r WHERE r.id = t.id)))
$$;
