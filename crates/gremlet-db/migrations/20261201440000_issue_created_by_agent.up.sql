-- An issue a team creates names the agent who wrote it, as comments and attachments do, so its
-- description's provenance is the team's and not its responsible member's (section 9.5, rule 6).
-- Issues created before this keep the member they recorded.
ALTER TABLE issue ADD COLUMN created_by_agent_id uuid REFERENCES agent (id);
ALTER TABLE issue ADD CONSTRAINT issue_created_by_one_author
    CHECK (created_by_member_id IS NULL OR created_by_agent_id IS NULL);
