DROP TABLE account_limit;

DROP TABLE account_routing_rule;

ALTER TABLE harness_account
    DROP COLUMN allow_as_fallback,
    DROP COLUMN routing_order;
