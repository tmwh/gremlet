-- Budget and hold cards in the inbox (architecture sections 12.3 and 13.2).
--
-- budget_threshold tells the members who may raise a budget that it crossed one of its
-- thresholds; budget_exhausted asks them to raise a budget that ran out and placed its hold;
-- hold asks the issue's responsible member to look at an issue the orchestrator held. Both
-- asking kinds are resolved when their hold is released. The member's push rules may name the
-- new kinds as well.

ALTER TABLE notification DROP CONSTRAINT notification_kind_check;
ALTER TABLE notification ADD CONSTRAINT notification_kind_check CHECK (kind IN ('ask', 'approval', 'review_requested', 'review_decided',
    'mention', 'run_failed', 'run_needs_you', 'assignment_refused',
    'budget_threshold', 'budget_exhausted', 'hold'));

ALTER TABLE member DROP CONSTRAINT member_push_kinds_check;
ALTER TABLE member ADD CONSTRAINT member_push_kinds_check CHECK (push_kinds <@ ARRAY['ask', 'approval', 'review_requested', 'review_decided',
    'mention', 'run_failed', 'run_needs_you', 'assignment_refused',
    'budget_threshold', 'budget_exhausted', 'hold']::text[]);
