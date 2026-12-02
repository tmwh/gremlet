-- Notifications and web push (NTF-1 to NTF-3, WP-29; architecture sections 8.16 and 12.3).
--
-- notification is a member's inbox: one row per cause and member, raised in the transaction of
-- the cause, with the member's read state and, for what asks the member to act, when the cause
-- was resolved. reference names the cause (ask:<id>, run:<id>, ...), so one cause raises one row
-- per member however often it is reported. push_pending marks a row the orchestrator still has to
-- push; it is set only when the member's push rules take the kind and the member has a
-- subscription, and inserting such a row wakes the organization's orchestration.
--
-- push_subscription is one browser or device a member receives web push on: the endpoint its
-- push service gave and the keys the payload is encrypted to (RFC 8291). A subscription that
-- keeps failing backs off through retry_after; one the push service no longer knows is deleted.
--
-- member.push_kinds is the member's push rules: the kinds that push. NULL means the defaults.

CREATE TABLE notification (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    member_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('ask', 'approval', 'review_requested', 'review_decided',
        'mention', 'run_failed', 'run_needs_you', 'assignment_refused')),
    issue_id uuid,
    reference text NOT NULL CHECK (length(reference) BETWEEN 1 AND 200),
    title text NOT NULL CHECK (length(title) BETWEEN 1 AND 200),
    excerpt text CHECK (length(excerpt) <= 500),
    action_required boolean NOT NULL,
    push_pending boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    read_at timestamptz,
    resolved_at timestamptz,
    UNIQUE (org_id, member_id, reference),
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    CHECK (action_required OR resolved_at IS NULL)
);

CREATE INDEX notification_member_idx ON notification (member_id, created_at DESC, id DESC);
CREATE INDEX notification_unread_idx ON notification (member_id) WHERE read_at IS NULL;
CREATE INDEX notification_open_idx ON notification (member_id)
    WHERE action_required AND resolved_at IS NULL;
CREATE INDEX notification_issue_idx ON notification (issue_id) WHERE issue_id IS NOT NULL;
CREATE INDEX notification_push_idx ON notification (org_id) WHERE push_pending;

CREATE TABLE push_subscription (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    member_id uuid NOT NULL,
    endpoint text NOT NULL CHECK (length(endpoint) BETWEEN 1 AND 2048),
    p256dh bytea NOT NULL CHECK (length(p256dh) = 65),
    auth bytea NOT NULL CHECK (length(auth) = 16),
    device text CHECK (length(device) BETWEEN 1 AND 100),
    created_at timestamptz NOT NULL DEFAULT now(),
    last_success_at timestamptz,
    failed_count integer NOT NULL DEFAULT 0 CHECK (failed_count >= 0),
    retry_after timestamptz,
    UNIQUE (org_id, endpoint),
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id)
);

CREATE INDEX push_subscription_member_idx ON push_subscription (member_id);

ALTER TABLE member ADD COLUMN push_kinds text[] CHECK (push_kinds <@ ARRAY['ask', 'approval',
    'review_requested', 'review_decided', 'mention', 'run_failed', 'run_needs_you',
    'assignment_refused']::text[]);

ALTER TABLE notification ENABLE ROW LEVEL SECURITY;
ALTER TABLE notification FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON notification USING (org_id = current_org_id());
ALTER TABLE push_subscription ENABLE ROW LEVEL SECURITY;
ALTER TABLE push_subscription FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON push_subscription USING (org_id = current_org_id());

GRANT SELECT, INSERT, UPDATE ON notification TO gremlet_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON push_subscription TO gremlet_app;
GRANT UPDATE (push_kinds) ON member TO gremlet_app;

CREATE TRIGGER orchestration_wake AFTER INSERT ON notification
    FOR EACH ROW WHEN (NEW.push_pending) EXECUTE FUNCTION orchestration_wake_on_change();
