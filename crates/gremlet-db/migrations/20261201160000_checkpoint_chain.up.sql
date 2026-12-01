-- A checkpoint can build on an earlier checkpoint of the same workspace (section 6.5): its
-- bundles hold only what that one lacks, so a restore needs every checkpoint of the chain and
-- retention keeps them while a later one is kept.
ALTER TABLE workspace_checkpoint
    ADD CONSTRAINT workspace_checkpoint_workspace_id_id_key UNIQUE (workspace_id, id);
ALTER TABLE workspace_checkpoint ADD COLUMN base_id uuid;
ALTER TABLE workspace_checkpoint
    ADD CONSTRAINT workspace_checkpoint_base_fkey
    FOREIGN KEY (workspace_id, base_id) REFERENCES workspace_checkpoint (workspace_id, id);
CREATE INDEX workspace_checkpoint_base_id_idx ON workspace_checkpoint (base_id)
    WHERE base_id IS NOT NULL;
