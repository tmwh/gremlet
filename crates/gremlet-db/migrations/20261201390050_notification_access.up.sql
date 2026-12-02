-- Who may read an issue, for the inbox (NTF-1; architecture sections 8.16 and 12.3).
--
-- A notification shows what its issue holds: the issue's title, and the start of an ask, a run's
-- error, or a comment. So a card is raised only for a member who may read its issue, and the
-- list, the counts, and the pushes apply the same condition when they read, so a card raised
-- while the member could read the issue goes from their inbox, badge, and devices when they no
-- longer can. member_reads_issue is the one place that rule lives: an issue of a project the
-- whole organization sees, or any issue for an owner or an admin. A card about no issue, such as
-- a budget's, is readable by its member.

CREATE FUNCTION member_reads_issue(reader uuid, target uuid) RETURNS boolean
    LANGUAGE sql STABLE
    SET search_path = public, pg_temp
    AS $$
        SELECT target IS NULL OR EXISTS (
            SELECT 1 FROM issue i JOIN project p ON p.id = i.project_id
            WHERE i.id = target
              AND (p.visibility = 'organization'
                OR EXISTS (SELECT 1 FROM member m
                    WHERE m.id = reader AND m.role IN ('owner', 'admin')))
        )
    $$;
