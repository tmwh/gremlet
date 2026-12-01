DROP FUNCTION subtree_allows(uuid, uuid, text);
DROP FUNCTION team_lineage(uuid);
ALTER TABLE team DROP CONSTRAINT team_hire_request_fk;
ALTER TABLE team DROP COLUMN hire_request_id;
DROP TABLE hire_request;
DROP INDEX budget_carved_from_idx;
ALTER TABLE budget DROP CONSTRAINT budget_carved_team_only;
ALTER TABLE budget DROP CONSTRAINT budget_carved_from_fk;
ALTER TABLE budget DROP COLUMN carved_from_budget_id;
ALTER TABLE budget DROP CONSTRAINT budget_scope_type_check;
ALTER TABLE budget ADD CONSTRAINT budget_scope_type_check
    CHECK (scope_type IN ('organization', 'project', 'team', 'issue'));
DROP TABLE hiring_policy;
