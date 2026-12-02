DROP TABLE repository_rule_sync;

ALTER TABLE context_item_version DROP COLUMN source_commit;

DELETE FROM context_item_version v USING context_item i
    WHERE v.item_id = i.id AND i.source = 'repository';
DELETE FROM context_item WHERE source = 'repository';

DROP INDEX context_item_project_repository_id_idx;
DROP INDEX context_item_owner_key;
CREATE UNIQUE INDEX context_item_owner_key ON context_item
    (org_id, owner_type, coalesce(project_id, team_id, member_id, org_id), kind, key);

ALTER TABLE context_item
    DROP CONSTRAINT context_item_repository_check,
    DROP CONSTRAINT context_item_source_check,
    DROP COLUMN path,
    DROP COLUMN project_repository_id;
ALTER TABLE context_item
    ADD CONSTRAINT context_item_source_check CHECK (source IN ('platform'));
