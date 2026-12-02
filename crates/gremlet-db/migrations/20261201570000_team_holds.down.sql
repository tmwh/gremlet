ALTER TABLE hold
    DROP CONSTRAINT hold_released_by_team_when_released,
    DROP CONSTRAINT hold_released_by_team_fk,
    DROP CONSTRAINT hold_set_by_team_fk,
    DROP COLUMN released_by_team_id,
    DROP COLUMN set_by_team_id;
