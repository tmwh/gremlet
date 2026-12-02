-- A managing team pauses issues and teams below it (US-18.5): a hold names the team that placed
-- it, and the team that released it, beside the members who do.
ALTER TABLE hold
    ADD COLUMN set_by_team_id uuid,
    ADD COLUMN released_by_team_id uuid,
    ADD CONSTRAINT hold_set_by_team_fk
        FOREIGN KEY (org_id, set_by_team_id) REFERENCES team (org_id, id),
    ADD CONSTRAINT hold_released_by_team_fk
        FOREIGN KEY (org_id, released_by_team_id) REFERENCES team (org_id, id),
    ADD CONSTRAINT hold_released_by_team_when_released
        CHECK (released_by_team_id IS NULL OR released_at IS NOT NULL);
