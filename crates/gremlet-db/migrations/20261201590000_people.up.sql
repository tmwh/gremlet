-- People (TMW-158): deactivated members and password reset links.
--
-- member.deactivated_at: when an owner or admin deactivated the member, by whom. A deactivated
-- member keeps every row that names them and is refused wherever a request resolves a member.
--
-- password_reset: a single-use link an owner or admin creates for a person and sends by hand.
-- Only the token's SHA-256 is stored. The password is the person's on the whole instance, so the
-- table is not a tenant table; org_id and created_by_member_id name the organization and the
-- member who created the link.

ALTER TABLE member
    ADD COLUMN deactivated_at timestamptz,
    ADD COLUMN deactivated_by_member_id uuid,
    ADD CONSTRAINT member_deactivated_check
        CHECK ((deactivated_at IS NULL) = (deactivated_by_member_id IS NULL)),
    ADD CONSTRAINT member_deactivated_by_fkey
        FOREIGN KEY (org_id, deactivated_by_member_id) REFERENCES member (org_id, id);

GRANT UPDATE (deactivated_at, deactivated_by_member_id) ON member TO gremlet_app;

CREATE TABLE password_reset (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES app_user (id) ON DELETE CASCADE,
    token_hash bytea NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    created_by_member_id uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL CHECK (expires_at > created_at),
    used_at timestamptz,
    revoked_at timestamptz,
    CHECK (used_at IS NULL OR revoked_at IS NULL),
    FOREIGN KEY (org_id, created_by_member_id) REFERENCES member (org_id, id) ON DELETE CASCADE
);

CREATE INDEX password_reset_user_idx ON password_reset (user_id, created_at);
CREATE INDEX password_reset_creator_idx ON password_reset (created_by_member_id, created_at);

GRANT SELECT, INSERT, UPDATE (revoked_at) ON password_reset TO gremlet_app;
