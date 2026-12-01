-- What a team or a person submits on an issue for review, and the reviews of it (NCW-2,
-- architecture section 8 and WP-21). A deliverable is a pushed branch, a document in a
-- repository, a link, or a pull request; its state is its review state. A branch's pushed head
-- and a document's texts are filled from the change report of the run's end, and kept here
-- because reports rotate; the texts themselves are in the content store, by hash.
CREATE TABLE deliverable (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    run_id uuid,
    submitted_by_agent_id uuid REFERENCES agent (id),
    submitted_by_member_id uuid,
    kind text NOT NULL CHECK (kind IN ('pull_request', 'branch', 'document', 'link')),
    title text NOT NULL CHECK (length(title) BETWEEN 1 AND 200),
    note text CHECK (length(note) <= 2000),
    state text NOT NULL DEFAULT 'submitted'
        CHECK (state IN ('submitted', 'approved', 'changes_requested', 'withdrawn')),
    -- The project repository, kept when the repository is removed from the project.
    repository_id uuid,
    branch text CHECK (length(branch) BETWEEN 1 AND 255),
    path text CHECK (length(path) BETWEEN 1 AND 4096),
    url text CHECK (length(url) BETWEEN 1 AND 2048),
    pull_request_id uuid,
    -- Branch: the pushed head. Document: the checkout's head when its texts were read.
    head_sha text CHECK (length(head_sha) BETWEEN 1 AND 64),
    -- Branch or document: whether the report filled it yet, and with what.
    content text CHECK (content IN ('pending', 'ready', 'not_pushed', 'too_large', 'binary')),
    before_blob bytea CHECK (length(before_blob) = 32),
    after_blob bytea CHECK (length(after_blob) = 32),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, run_id) REFERENCES run (org_id, id),
    FOREIGN KEY (org_id, submitted_by_member_id) REFERENCES member (org_id, id),
    FOREIGN KEY (org_id, pull_request_id) REFERENCES pull_request (org_id, id),
    CHECK ((submitted_by_agent_id IS NULL) <> (submitted_by_member_id IS NULL)),
    CHECK ((kind IN ('branch', 'document')) = (content IS NOT NULL)),
    CHECK (kind = 'document' OR (before_blob IS NULL AND after_blob IS NULL)),
    CHECK (CASE kind
        WHEN 'branch' THEN repository_id IS NOT NULL AND branch IS NOT NULL
            AND path IS NULL AND url IS NULL
        WHEN 'document' THEN repository_id IS NOT NULL AND path IS NOT NULL
            AND branch IS NULL AND url IS NULL
        WHEN 'link' THEN url IS NOT NULL
            AND repository_id IS NULL AND branch IS NULL AND path IS NULL
        ELSE pull_request_id IS NOT NULL
    END)
);

CREATE INDEX deliverable_issue_idx ON deliverable (issue_id, created_at DESC);
CREATE UNIQUE INDEX deliverable_pull_request_key ON deliverable (pull_request_id)
    WHERE pull_request_id IS NOT NULL;

-- A pull request an issue owned before deliverables existed is its deliverable, submitted by the
-- lead of the team whose run opened or adopted it, or by the issue's responsible member.
INSERT INTO deliverable (id, org_id, issue_id, run_id, submitted_by_agent_id,
    submitted_by_member_id, kind, title, pull_request_id, created_at, updated_at)
SELECT gen_random_uuid(), p.org_id, p.issue_id, p.created_by_run_id, lead.id,
    CASE WHEN lead.id IS NULL THEN i.responsible_member_id END, 'pull_request',
    coalesce(nullif(left(p.title, 200), ''), '#' || p.number), p.id, p.created_at, p.created_at
FROM pull_request p
JOIN issue i ON i.id = p.issue_id
LEFT JOIN run r ON r.id = p.created_by_run_id
LEFT JOIN LATERAL (
    SELECT a.id FROM agent a WHERE a.team_id = r.team_id AND a.kind = 'lead' ORDER BY a.id LIMIT 1
) lead ON true;

-- A person's decision on a deliverable; a request for changes carries its comment.
CREATE TABLE deliverable_review (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL,
    deliverable_id uuid NOT NULL,
    reviewer_member_id uuid NOT NULL,
    decision text NOT NULL CHECK (decision IN ('approve', 'request_changes')),
    body text CHECK (length(body) <= 8000),
    comment_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (org_id, deliverable_id) REFERENCES deliverable (org_id, id),
    FOREIGN KEY (org_id, reviewer_member_id) REFERENCES member (org_id, id),
    FOREIGN KEY (org_id, comment_id) REFERENCES comment (org_id, id)
);

CREATE INDEX deliverable_review_deliverable_idx ON deliverable_review (deliverable_id, created_at DESC);

ALTER TABLE deliverable ENABLE ROW LEVEL SECURITY;
ALTER TABLE deliverable FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON deliverable USING (org_id = current_org_id());

ALTER TABLE deliverable_review ENABLE ROW LEVEL SECURITY;
ALTER TABLE deliverable_review FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON deliverable_review USING (org_id = current_org_id());

GRANT SELECT, INSERT, UPDATE ON deliverable TO gremlet_app;
GRANT SELECT, INSERT ON deliverable_review TO gremlet_app;
