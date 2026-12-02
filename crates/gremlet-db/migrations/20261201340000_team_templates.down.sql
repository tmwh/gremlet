ALTER TABLE team
    DROP COLUMN template_child_id,
    DROP COLUMN template_version_id;

DROP TABLE team_template_child;
DROP FUNCTION team_template_check_cycle();
DROP TABLE team_template_version;
DROP TABLE team_template;
