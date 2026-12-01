DELETE FROM notification WHERE kind IN ('budget_threshold', 'budget_exhausted', 'hold');
UPDATE member SET push_kinds = array_remove(array_remove(array_remove(push_kinds,
    'budget_threshold'), 'budget_exhausted'), 'hold')
WHERE push_kinds && ARRAY['budget_threshold', 'budget_exhausted', 'hold']::text[];

ALTER TABLE member DROP CONSTRAINT member_push_kinds_check;
ALTER TABLE member ADD CONSTRAINT member_push_kinds_check CHECK (push_kinds <@ ARRAY['ask', 'approval', 'review_requested', 'review_decided',
    'mention', 'run_failed', 'run_needs_you', 'assignment_refused']::text[]);

ALTER TABLE notification DROP CONSTRAINT notification_kind_check;
ALTER TABLE notification ADD CONSTRAINT notification_kind_check CHECK (kind IN ('ask', 'approval', 'review_requested', 'review_decided',
    'mention', 'run_failed', 'run_needs_you', 'assignment_refused'));
