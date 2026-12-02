-- Back to grants on members only: a team's grants are dropped first, because a grant needs a
-- subject.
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
            OR EXISTS (SELECT 1 FROM team_reach() r WHERE r.id = t.id)))
$$;

DELETE FROM access_grant WHERE member_id IS NULL;
DROP INDEX access_grant_subject_team_id_idx;
DROP INDEX access_grant_team_subject_team_key;
DROP INDEX access_grant_project_subject_team_key;
ALTER TABLE access_grant DROP CONSTRAINT access_grant_subject_team_fkey;
ALTER TABLE access_grant DROP CONSTRAINT access_grant_subject;
ALTER TABLE access_grant ALTER COLUMN member_id SET NOT NULL;
ALTER TABLE access_grant DROP COLUMN subject_team_id;
