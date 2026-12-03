-- The organization's key for a harness can be at its limit too (AGT-10, section 10.4). A limit
-- error that ends a turn paid for by the key records it here, so the next run waits for the
-- reset instead of charging the same key, and the issue says why. One window per key, as a
-- login has: its turn.
ALTER TABLE organization_harness_key
    ADD COLUMN limited_until timestamptz,
    ADD COLUMN limit_resets_at timestamptz,
    ADD COLUMN limit_observed_at timestamptz,
    ADD COLUMN limit_source text;

-- The application records the limit beside the key it paid with; nothing else on the row changes.
GRANT UPDATE (limited_until, limit_resets_at, limit_observed_at, limit_source)
    ON organization_harness_key TO gremlet_app;
