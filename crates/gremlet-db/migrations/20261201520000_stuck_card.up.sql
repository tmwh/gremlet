-- The stuck card (architecture section 12.3, TEAM-21): tells the responsible member of an issue
-- that waits on another issue that the issue it waits on cannot run, once per cause and member,
-- and is resolved when no issue shows that cause any more. It does not push unless the member's
-- push rules name it.

ALTER TABLE notification DROP CONSTRAINT notification_kind_check;
ALTER TABLE notification ADD CONSTRAINT notification_kind_check CHECK (kind IN ('ask', 'approval', 'review_requested', 'review_decided',
    'mention', 'run_failed', 'run_needs_you', 'assignment_refused',
    'budget_threshold', 'budget_exhausted', 'hold',
    'stuck'));

ALTER TABLE member DROP CONSTRAINT member_push_kinds_check;
ALTER TABLE member ADD CONSTRAINT member_push_kinds_check CHECK (push_kinds <@ ARRAY['ask', 'approval', 'review_requested', 'review_decided',
    'mention', 'run_failed', 'run_needs_you', 'assignment_refused',
    'budget_threshold', 'budget_exhausted', 'hold',
    'stuck']::text[]);
