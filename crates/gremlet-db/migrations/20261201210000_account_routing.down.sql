DROP TABLE account_limit;

DROP TABLE account_routing_rule;

REVOKE UPDATE (routing_order, allow_as_fallback) ON harness_account FROM gremlet_app;

ALTER TABLE harness_account
    DROP COLUMN allow_as_fallback,
    DROP COLUMN routing_order;
