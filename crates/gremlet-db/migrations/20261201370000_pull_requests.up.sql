-- Pull requests owned by issues (GIT-3, MCP-9; architecture sections 14.3 and 14.4).
--
-- pull_request is a pull request the platform opened for an issue's team, or adopted when a
-- team submitted its URL. Its state (open, closed, merged, the head, mergeable) is kept current
-- from webhooks and polling; a deliverable points at the row and joins it rather than copying
-- it. The ETags make polling cheap, and next_poll_at is when the reconciler looks again; null
-- once the pull request is closed or merged.
--
-- github_installation_route maps GitHub's installation id to the organization that connected
-- it, so that a webhook, which names only the installation, reaches one organization. It holds
-- no organization data; the application role cannot read it, and a database trigger fills it.
--
-- github_webhook_delivery records the deliveries already handled, so a redelivery is a no-op.
--
-- A failing or passing CI result on an owned pull request's head is a ci_result trigger.

CREATE TABLE pull_request (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    issue_id uuid NOT NULL,
    repository_id uuid NOT NULL,
    installation_id uuid NOT NULL,
    github_repository text NOT NULL CHECK (github_repository ~ '^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$'),
    number integer NOT NULL CHECK (number > 0),
    url text NOT NULL CHECK (length(url) BETWEEN 1 AND 2000),
    title text NOT NULL CHECK (length(title) <= 1000),
    head_ref text NOT NULL CHECK (length(head_ref) BETWEEN 1 AND 255),
    head_sha text NOT NULL CHECK (head_sha ~ '^[0-9a-f]{7,64}$'),
    base_ref text NOT NULL CHECK (length(base_ref) BETWEEN 1 AND 255),
    state text NOT NULL CHECK (state IN ('open', 'closed', 'merged')),
    draft boolean NOT NULL DEFAULT false,
    mergeable_state text NOT NULL DEFAULT 'unknown' CHECK (length(mergeable_state) BETWEEN 1 AND 40),
    merged_at timestamptz,
    adopted boolean NOT NULL DEFAULT false,
    created_by_run_id uuid,
    pull_etag text CHECK (length(pull_etag) <= 200),
    checks_etag text CHECK (length(checks_etag) <= 200),
    status_etag text CHECK (length(status_etag) <= 200),
    next_poll_at timestamptz,
    polled_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id),
    UNIQUE (org_id, github_repository, number),
    CHECK ((state = 'merged') = (merged_at IS NOT NULL)),
    CHECK (state = 'open' OR next_poll_at IS NULL),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, installation_id) REFERENCES github_installation (org_id, id),
    FOREIGN KEY (org_id, created_by_run_id) REFERENCES run (org_id, id)
);
CREATE INDEX pull_request_issue_idx ON pull_request (issue_id, created_at);
CREATE INDEX pull_request_head_idx ON pull_request (github_repository, head_sha);
CREATE INDEX pull_request_next_poll_idx ON pull_request (next_poll_at) WHERE next_poll_at IS NOT NULL;

ALTER TABLE pull_request ENABLE ROW LEVEL SECURITY;
ALTER TABLE pull_request FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON pull_request USING (org_id = current_org_id());
GRANT SELECT, INSERT ON pull_request TO gremlet_app;
GRANT UPDATE (title, head_ref, head_sha, base_ref, state, draft, mergeable_state, merged_at,
    pull_etag, checks_etag, status_etag, next_poll_at, polled_at, updated_at)
    ON pull_request TO gremlet_app;

CREATE TABLE github_installation_route (
    installation_id bigint PRIMARY KEY CHECK (installation_id > 0),
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE
);

CREATE FUNCTION github_installation_route_on_insert() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp
AS $$
BEGIN
    INSERT INTO github_installation_route (installation_id, org_id)
    VALUES (NEW.installation_id, NEW.org_id)
    ON CONFLICT (installation_id) DO NOTHING;
    RETURN NULL;
END
$$;
REVOKE ALL ON FUNCTION github_installation_route_on_insert() FROM PUBLIC;

CREATE TRIGGER github_installation_route AFTER INSERT ON github_installation
    FOR EACH ROW EXECUTE FUNCTION github_installation_route_on_insert();

INSERT INTO github_installation_route (installation_id, org_id)
SELECT installation_id, org_id FROM github_installation
ON CONFLICT (installation_id) DO NOTHING;

CREATE TABLE github_webhook_delivery (
    delivery_id text PRIMARY KEY CHECK (length(delivery_id) BETWEEN 1 AND 100),
    event text NOT NULL CHECK (length(event) BETWEEN 1 AND 100),
    received_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX github_webhook_delivery_received_at_idx ON github_webhook_delivery (received_at);

ALTER TABLE trigger DROP CONSTRAINT trigger_kind_check;
ALTER TABLE trigger ADD CONSTRAINT trigger_kind_check CHECK (kind IN (
    'assignment', 'comment', 'ask_answered', 'approval_decided', 'review_decided', 'sub_issue',
    'timer', 'command_exit', 'resume', 'ci_result'
));
