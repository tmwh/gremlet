-- Sessions and workspace checkpoints on the platform (architecture sections 6.2 to 6.5 and
-- 11.7). A session is one team's harness memory of one issue, the run frames' `session` row; its
-- copies are manifests, each a complete set of files whose bytes are chunks in the blob store. A
-- checkpoint is one bundle of a workspace's uncommitted work, stored the same way.

-- Which worker holds each run's current attempt: the attempt row that the run's current attempt
-- number names (section 4.4), the same row `Tenant::current_attempt` reads. Manifests and
-- checkpoints are accepted from that worker only, and only it may download the session's current
-- copy (section 6.3). It applies the caller's row-level security.
CREATE VIEW attempt_holder WITH (security_invoker = true) AS
    SELECT r.id AS run_id, r.org_id, r.issue_id, r.team_id, r.state, r.current_attempt AS attempt,
        a.worker_id
    FROM run r
    LEFT JOIN run_attempt a ON a.run_id = r.id AND a.attempt = r.current_attempt;

-- The session's stored copies (section 6.2): the current manifest version, the root the harness
-- recorded, a copy a worker kept that the platform never acknowledged (section 6.3), and whether
-- retention removed the bundle, in which case the issue can be read but not resumed with its
-- memory.
ALTER TABLE session
    ADD COLUMN recorded_root text NOT NULL DEFAULT '' CHECK (length(recorded_root) <= 4096),
    ADD COLUMN manifest_version bigint NOT NULL DEFAULT 0 CHECK (manifest_version >= 0),
    ADD COLUMN divergent_worker_id uuid,
    ADD COLUMN divergent_version bigint,
    ADD COLUMN divergent_at timestamptz,
    ADD COLUMN bundle_deleted_at timestamptz,
    ADD COLUMN updated_at timestamptz NOT NULL DEFAULT now(),
    ADD CONSTRAINT session_divergent_worker_fkey FOREIGN KEY (org_id, divergent_worker_id)
        REFERENCES worker (org_id, id) ON DELETE SET NULL (divergent_worker_id);

-- Every version a worker uploaded that retention has not removed. `manifest` is the worker's
-- SessionManifest as sent; `chunks` repeats every chunk hash it lists, for the read grant and
-- for garbage collection.
CREATE TABLE session_manifest (
    org_id uuid NOT NULL,
    session_id uuid NOT NULL,
    version bigint NOT NULL CHECK (version > 0),
    run_id uuid NOT NULL,
    attempt integer NOT NULL CHECK (attempt > 0),
    worker_id uuid,
    harness_version text NOT NULL DEFAULT '' CHECK (length(harness_version) <= 200),
    manifest bytea NOT NULL,
    chunks bytea[] NOT NULL,
    size bigint NOT NULL CHECK (size >= 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (session_id, version),
    FOREIGN KEY (org_id, session_id) REFERENCES session (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, worker_id) REFERENCES worker (org_id, id) ON DELETE SET NULL (worker_id)
);

CREATE INDEX session_manifest_chunks_idx ON session_manifest USING gin (chunks);

-- One live workspace per issue, on the worker that holds it (section 7). Its id is the issue's,
-- as the run frames name the workspace. Moves and the other states arrive with the packages that
-- need them.
CREATE TABLE workspace (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES organization (id),
    issue_id uuid NOT NULL,
    worker_id uuid,
    last_checkpoint_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id),
    UNIQUE (issue_id),
    FOREIGN KEY (org_id, issue_id) REFERENCES issue (org_id, id),
    FOREIGN KEY (org_id, worker_id) REFERENCES worker (org_id, id) ON DELETE SET NULL (worker_id)
);

CREATE TABLE workspace_checkpoint (
    id uuid PRIMARY KEY,
    org_id uuid NOT NULL,
    workspace_id uuid NOT NULL,
    seq bigint NOT NULL CHECK (seq > 0),
    kind text NOT NULL CHECK (kind IN ('auto', 'run_end', 'move', 'manual')),
    worker_id uuid,
    run_id uuid,
    attempt integer,
    base_ref text NOT NULL DEFAULT '' CHECK (length(base_ref) <= 256),
    tree_id text NOT NULL CHECK (length(tree_id) BETWEEN 1 AND 64),
    bundle_hash bytea NOT NULL CHECK (length(bundle_hash) = 32),
    chunks bytea[] NOT NULL,
    size bigint NOT NULL CHECK (size >= 0),
    skipped text[] NOT NULL DEFAULT '{}',
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id),
    UNIQUE (workspace_id, seq),
    FOREIGN KEY (org_id, workspace_id) REFERENCES workspace (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, worker_id) REFERENCES worker (org_id, id) ON DELETE SET NULL (worker_id)
);

CREATE INDEX workspace_checkpoint_chunks_idx ON workspace_checkpoint USING gin (chunks);

ALTER TABLE session_manifest ENABLE ROW LEVEL SECURITY;
ALTER TABLE session_manifest FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON session_manifest USING (org_id = current_org_id());

ALTER TABLE workspace ENABLE ROW LEVEL SECURITY;
ALTER TABLE workspace FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON workspace USING (org_id = current_org_id());

ALTER TABLE workspace_checkpoint ENABLE ROW LEVEL SECURITY;
ALTER TABLE workspace_checkpoint FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON workspace_checkpoint USING (org_id = current_org_id());

GRANT SELECT ON attempt_holder TO gremlet_app;
GRANT SELECT, INSERT, UPDATE ON workspace TO gremlet_app;
GRANT SELECT, INSERT, DELETE ON session_manifest, workspace_checkpoint TO gremlet_app;
-- Retention removes chunks nothing references any more (section 11.7).
GRANT UPDATE, DELETE ON blob TO gremlet_app;
GRANT DELETE ON blob_upload TO gremlet_app;
