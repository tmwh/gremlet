-- The member a hire's approval goes to: the approver its managing team's hiring policy names
-- (architecture section 9.11). Null means the issue's responsible member decides, as before.
ALTER TABLE approval ADD COLUMN approver_member_id uuid;
ALTER TABLE approval ADD CONSTRAINT approval_approver_fk
    FOREIGN KEY (org_id, approver_member_id) REFERENCES member (org_id, id);
