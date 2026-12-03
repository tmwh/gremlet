REVOKE UPDATE (limited_until, limit_resets_at, limit_observed_at, limit_source)
    ON organization_harness_key FROM gremlet_app;

ALTER TABLE organization_harness_key
    DROP COLUMN limit_source,
    DROP COLUMN limit_observed_at,
    DROP COLUMN limit_resets_at,
    DROP COLUMN limited_until;
