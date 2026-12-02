DELETE FROM trigger WHERE kind = 'ci_result';
ALTER TABLE trigger DROP CONSTRAINT trigger_kind_check;
ALTER TABLE trigger ADD CONSTRAINT trigger_kind_check CHECK (kind IN (
    'assignment', 'comment', 'ask_answered', 'approval_decided', 'review_decided', 'sub_issue',
    'timer', 'command_exit', 'resume'
));

DROP TABLE github_webhook_delivery;
DROP TRIGGER github_installation_route ON github_installation;
DROP FUNCTION github_installation_route_on_insert();
DROP TABLE github_installation_route;
DROP TABLE pull_request;
