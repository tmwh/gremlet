-- Restores the organization's counter and its unique numbers. The default projects the up
-- migration created are data and stay. Reverting fails when two projects hold issues with the
-- same number, which the old schema could not represent.

DROP TABLE issue_read_state;
DROP TABLE comment_mention;
DROP TABLE comment;
DROP TABLE issue_relation;
DROP TABLE issue_label;
DROP TABLE label;
DROP TABLE issue_key;

DROP TRIGGER issue_check_parent ON issue;
DROP FUNCTION issue_check_parent();

ALTER TABLE issue NO FORCE ROW LEVEL SECURITY;

ALTER TABLE organization ADD COLUMN next_issue_number bigint NOT NULL DEFAULT 1;
UPDATE organization o
SET next_issue_number = coalesce((SELECT max(i.number) + 1 FROM issue i WHERE i.org_id = o.id), 1);
GRANT SELECT, UPDATE (next_issue_number) ON organization TO gremlet_app;

ALTER TABLE issue FORCE ROW LEVEL SECURITY;

ALTER TABLE issue DROP CONSTRAINT issue_org_id_id_key CASCADE;
ALTER TABLE issue DROP CONSTRAINT issue_project_id_number_key;
ALTER TABLE issue
    DROP COLUMN due_date,
    DROP COLUMN parent_issue_id,
    DROP COLUMN assignee_member_id,
    DROP COLUMN assignee_team_id,
    DROP COLUMN project_id;
ALTER TABLE issue ADD CONSTRAINT issue_org_id_number_key UNIQUE (org_id, number);
