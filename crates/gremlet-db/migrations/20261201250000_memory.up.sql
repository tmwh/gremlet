-- Team memory (architecture section 20.9): a version written by a team names the run that
-- wrote it, so its history tells a run's write from a person's.

ALTER TABLE context_item_version
    ADD COLUMN author_run_id uuid,
    ADD FOREIGN KEY (org_id, author_run_id) REFERENCES run (org_id, id);
