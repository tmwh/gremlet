-- A record of an external action (NCW-2): an agent states what it did outside the platform, where
-- if the action has an address, and when. The record executes nothing and connects to nothing; it
-- is a deliverable like any other, so the same review approves it or asks for changes.
--
-- The stated time is its own column: the row's created_at is when the record was submitted, which
-- is not when the action happened. Only a record carries one.

ALTER TABLE deliverable ADD COLUMN action_at timestamptz;

ALTER TABLE deliverable DROP CONSTRAINT deliverable_kind_check;
ALTER TABLE deliverable ADD CONSTRAINT deliverable_kind_check
    CHECK (kind IN ('pull_request', 'branch', 'document', 'link', 'external_action'));

ALTER TABLE deliverable DROP CONSTRAINT deliverable_check3;
ALTER TABLE deliverable ADD CONSTRAINT deliverable_check3 CHECK (CASE kind
    WHEN 'branch' THEN repository_id IS NOT NULL AND branch IS NOT NULL
        AND path IS NULL AND url IS NULL
    WHEN 'document' THEN repository_id IS NOT NULL AND path IS NOT NULL
        AND branch IS NULL AND url IS NULL
    WHEN 'link' THEN url IS NOT NULL
        AND repository_id IS NULL AND branch IS NULL AND path IS NULL
    WHEN 'external_action' THEN repository_id IS NULL AND branch IS NULL
        AND path IS NULL AND pull_request_id IS NULL
    ELSE pull_request_id IS NOT NULL
END);

ALTER TABLE deliverable ADD CONSTRAINT deliverable_action_at_check
    CHECK ((kind = 'external_action') = (action_at IS NOT NULL));
