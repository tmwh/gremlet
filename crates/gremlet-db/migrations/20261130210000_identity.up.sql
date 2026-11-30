-- Identity and tenancy (architecture sections 8.1 and 8.3).
--
-- Tenant tables carry org_id and a row-level security policy on current_org_id(),
-- which every tenant transaction sets with set_config('gremlet.org_id', ..., true).
-- Requests run as the role gremlet_app, which does not own the tables and cannot
-- bypass the policies. The role is cluster-wide, so it is created only when missing
-- and survives the down migration.

DO $$
BEGIN
    CREATE ROLE gremlet_app NOLOGIN NOINHERIT;
EXCEPTION
    WHEN duplicate_object OR unique_violation THEN NULL;
END
$$;

DO $$
BEGIN
    IF NOT (SELECT rolsuper FROM pg_roles WHERE rolname = current_user)
        AND NOT pg_has_role(current_user, 'gremlet_app', 'MEMBER') THEN
        EXECUTE format('GRANT gremlet_app TO %I', current_user);
    END IF;
END
$$;

GRANT USAGE ON SCHEMA public TO gremlet_app;

CREATE FUNCTION current_org_id() RETURNS uuid
LANGUAGE sql STABLE
AS $$ SELECT nullif(current_setting('gremlet.org_id', true), '')::uuid $$;

GRANT EXECUTE ON FUNCTION current_org_id() TO gremlet_app;

CREATE TABLE app_user (
    id uuid PRIMARY KEY,
    email text NOT NULL,
    name text NOT NULL,
    password_hash text,
    is_instance_admin boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now(),
    disabled_at timestamptz
);

CREATE UNIQUE INDEX app_user_email_key ON app_user (lower(email));

CREATE TABLE client_session (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES app_user (id) ON DELETE CASCADE,
    token_hash bytea NOT NULL UNIQUE,
    kind text NOT NULL CHECK (kind IN ('web', 'cli', 'native')),
    client_name text,
    created_at timestamptz NOT NULL DEFAULT now(),
    last_seen_at timestamptz,
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz
);

CREATE INDEX client_session_user_id_idx ON client_session (user_id);

CREATE TABLE organization (
    id uuid PRIMARY KEY,
    slug text NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$'),
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    issue_prefix text NOT NULL CHECK (issue_prefix ~ '^[A-Z][A-Z0-9]{0,9}$'),
    next_issue_number bigint NOT NULL DEFAULT 1,
    settings jsonb NOT NULL DEFAULT '{}',
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE member (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    user_id uuid NOT NULL REFERENCES app_user (id),
    role text NOT NULL CHECK (role IN ('owner', 'admin', 'member')),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, user_id),
    UNIQUE (org_id, id)
);

CREATE INDEX member_user_id_idx ON member (user_id);

ALTER TABLE organization ENABLE ROW LEVEL SECURITY;
ALTER TABLE organization FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON organization USING (id = current_org_id());

ALTER TABLE member ENABLE ROW LEVEL SECURITY;
ALTER TABLE member FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON member USING (org_id = current_org_id());

GRANT SELECT ON app_user, client_session TO gremlet_app;
GRANT SELECT, UPDATE (next_issue_number) ON organization TO gremlet_app;
GRANT SELECT ON member TO gremlet_app;
