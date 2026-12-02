-- Stuck causes along waits (architecture section 5.9, TEAM-21, G5).
--
-- issue.stuck_cause: why an issue that waits on another cannot move, found by following its open
-- waits on other issues to the first one whose team cannot run it; the cause as the runnable
-- function states it (cause, text, the hold or budget, the action that clears it).
-- issue.stuck_source_issue_id: the issue that cause is on. Both are null when the issue waits on
-- nothing that is stuck. The orchestrator keeps them on each pass.
ALTER TABLE issue
    ADD COLUMN stuck_cause jsonb,
    ADD COLUMN stuck_source_issue_id uuid,
    ADD CONSTRAINT issue_stuck_check CHECK ((stuck_cause IS NULL) = (stuck_source_issue_id IS NULL)),
    ADD CONSTRAINT issue_stuck_source_fkey
        FOREIGN KEY (org_id, stuck_source_issue_id) REFERENCES issue (org_id, id);

CREATE INDEX issue_stuck_idx ON issue (id) WHERE stuck_source_issue_id IS NOT NULL;
