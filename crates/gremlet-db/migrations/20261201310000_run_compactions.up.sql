-- How many times the harness compacted the conversation during a run (D69, architecture
-- section 11.1): the compaction events the run's attempts reported, each counted once.

ALTER TABLE run ADD COLUMN compactions integer NOT NULL DEFAULT 0 CHECK (compactions >= 0);
