ALTER TABLE deliverable DROP CONSTRAINT deliverable_action_at_check;

ALTER TABLE deliverable DROP CONSTRAINT deliverable_check3;
ALTER TABLE deliverable ADD CONSTRAINT deliverable_check3 CHECK (CASE kind
    WHEN 'branch' THEN repository_id IS NOT NULL AND branch IS NOT NULL
        AND path IS NULL AND url IS NULL
    WHEN 'document' THEN repository_id IS NOT NULL AND path IS NOT NULL
        AND branch IS NULL AND url IS NULL
    WHEN 'link' THEN url IS NOT NULL
        AND repository_id IS NULL AND branch IS NULL AND path IS NULL
    ELSE pull_request_id IS NOT NULL
END);

ALTER TABLE deliverable DROP CONSTRAINT deliverable_kind_check;
ALTER TABLE deliverable ADD CONSTRAINT deliverable_kind_check
    CHECK (kind IN ('pull_request', 'branch', 'document', 'link'));

ALTER TABLE deliverable DROP COLUMN action_at;
