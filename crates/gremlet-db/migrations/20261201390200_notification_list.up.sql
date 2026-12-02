-- What an inbox card is about, for the web to word (NTF-1, architecture section 12.3).
--
-- team_id is the team that raised the card, such as the team that asked or whose run failed;
-- null for what a person or the platform raised. parts is the title's parts as typed data, so a
-- client words and translates the sentence itself; title stays the English line. A card is
-- settled by a member or a team, or by the platform when both are null. A card moved to
-- another member when its issue's responsible member changed is settled for the earlier member
-- with moved_to_member_id, and raised again for the new one.

ALTER TABLE notification
    ADD COLUMN team_id uuid,
    ADD COLUMN parts jsonb CHECK (jsonb_typeof(parts) = 'object'),
    ADD COLUMN resolved_by_member_id uuid,
    ADD COLUMN resolved_by_team_id uuid,
    ADD COLUMN moved_to_member_id uuid,
    ADD FOREIGN KEY (org_id, team_id) REFERENCES team (org_id, id),
    ADD FOREIGN KEY (org_id, resolved_by_member_id) REFERENCES member (org_id, id),
    ADD FOREIGN KEY (org_id, resolved_by_team_id) REFERENCES team (org_id, id),
    ADD FOREIGN KEY (org_id, moved_to_member_id) REFERENCES member (org_id, id),
    ADD CONSTRAINT notification_resolved_by_check CHECK (resolved_at IS NOT NULL
        OR (resolved_by_member_id IS NULL AND resolved_by_team_id IS NULL
            AND moved_to_member_id IS NULL));

CREATE INDEX notification_updates_unread_idx ON notification (member_id)
    WHERE read_at IS NULL AND (NOT action_required OR resolved_at IS NOT NULL);
