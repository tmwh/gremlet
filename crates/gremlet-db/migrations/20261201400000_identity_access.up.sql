-- Identity: invitations, and who sees a private project or team (architecture sections
-- 8.3 and 10.2; IAM-2, IAM-4).

-- An invitation is a link with a role. Its token is stored only as a SHA-256 hash, works
-- once, and expires. An invitation that names an email can be accepted only with that email.
CREATE TABLE invitation (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    role text NOT NULL CHECK (role IN ('owner', 'admin', 'member')),
    email text CHECK (length(email) BETWEEN 3 AND 320),
    token_hash bytea NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    invited_by_member_id uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL,
    accepted_at timestamptz,
    accepted_by_member_id uuid,
    revoked_at timestamptz,
    UNIQUE (org_id, id),
    FOREIGN KEY (org_id, invited_by_member_id) REFERENCES member (org_id, id),
    FOREIGN KEY (org_id, accepted_by_member_id) REFERENCES member (org_id, id),
    CHECK ((accepted_at IS NULL) = (accepted_by_member_id IS NULL)),
    CHECK (accepted_at IS NULL OR revoked_at IS NULL),
    CHECK (expires_at > created_at)
);

CREATE INDEX invitation_org_id_created_at_idx ON invitation (org_id, created_at DESC, id DESC);

ALTER TABLE invitation ENABLE ROW LEVEL SECURITY;
ALTER TABLE invitation FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON invitation USING (org_id = current_org_id());

GRANT SELECT, INSERT, UPDATE (revoked_at, accepted_at, accepted_by_member_id) ON invitation TO gremlet_app;

-- Which organization an invitation's token belongs to, read when the invited person opens
-- the link and before the organization is known. Written only by the trigger below, so a
-- request can neither read nor write it.
CREATE TABLE invitation_route (
    token_hash bytea PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE
);

CREATE FUNCTION invitation_route_on_insert() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp
AS $$
BEGIN
    INSERT INTO invitation_route (token_hash, org_id) VALUES (NEW.token_hash, NEW.org_id);
    RETURN NULL;
END
$$;
REVOKE ALL ON FUNCTION invitation_route_on_insert() FROM PUBLIC;

CREATE TRIGGER invitation_route AFTER INSERT ON invitation
    FOR EACH ROW EXECUTE FUNCTION invitation_route_on_insert();

-- Changing a member's role (IAM-2).
GRANT UPDATE (role) ON member TO gremlet_app;

-- Who may see a private project or team besides the owners and admins. A grant on a team
-- counts only for a member who can see its project, so a team is never visible more widely
-- than its project (D58).
CREATE TABLE access_grant (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    resource_type text NOT NULL CHECK (resource_type IN ('project', 'team')),
    project_id uuid,
    team_id uuid,
    member_id uuid NOT NULL,
    granted_by_member_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (org_id, project_id) REFERENCES project (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, team_id) REFERENCES team (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, granted_by_member_id) REFERENCES member (org_id, id),
    CHECK ((resource_type = 'project') = (project_id IS NOT NULL)),
    CHECK ((resource_type = 'team') = (team_id IS NOT NULL))
);

CREATE UNIQUE INDEX access_grant_project_member_key ON access_grant (org_id, project_id, member_id)
    WHERE project_id IS NOT NULL;
CREATE UNIQUE INDEX access_grant_team_member_key ON access_grant (org_id, team_id, member_id)
    WHERE team_id IS NOT NULL;
CREATE INDEX access_grant_member_id_idx ON access_grant (org_id, member_id);

ALTER TABLE access_grant ENABLE ROW LEVEL SECURITY;
ALTER TABLE access_grant FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON access_grant USING (org_id = current_org_id());

GRANT SELECT, INSERT, DELETE ON access_grant TO gremlet_app;

-- The member a request reads for: the calling member, or the member a team's run acts for.
-- Set with set_config('gremlet.member_id', ..., true) next to the organization; a
-- transaction without it sees no private project or team through a grant.
CREATE FUNCTION current_member_id() RETURNS uuid
LANGUAGE sql STABLE
AS $$ SELECT nullif(current_setting('gremlet.member_id', true), '')::uuid $$;

-- The one visibility rule (section 10.2). $1 is whether the reader sees every private
-- project and team by role; otherwise a project is visible when it is shared or the reader
-- holds a grant on it, a team when its project is visible and the team is shared or granted,
-- and an issue when its project is visible and, when it is assigned to a team, that team is.
CREATE FUNCTION project_visible(boolean, uuid) RETURNS boolean
LANGUAGE sql STABLE
AS $$
    SELECT $1 OR EXISTS (
        SELECT 1 FROM project p
        WHERE p.id = $2
          AND (p.visibility = 'organization' OR EXISTS (
              SELECT 1 FROM access_grant g
              WHERE g.project_id = p.id AND g.member_id = current_member_id())))
$$;

CREATE FUNCTION team_visible(boolean, uuid) RETURNS boolean
LANGUAGE sql STABLE
AS $$
    SELECT $1 OR EXISTS (
        SELECT 1 FROM team t
        WHERE t.id = $2
          AND project_visible(false, t.project_id)
          AND (t.visibility = 'organization' OR EXISTS (
              SELECT 1 FROM access_grant g
              WHERE g.team_id = t.id AND g.member_id = current_member_id())))
$$;

CREATE FUNCTION issue_visible(boolean, uuid, uuid) RETURNS boolean
LANGUAGE sql STABLE
AS $$ SELECT $1 OR (project_visible(false, $2) AND ($3 IS NULL OR team_visible(false, $3))) $$;

GRANT EXECUTE ON FUNCTION current_member_id(), project_visible(boolean, uuid),
    team_visible(boolean, uuid), issue_visible(boolean, uuid, uuid) TO gremlet_app;
