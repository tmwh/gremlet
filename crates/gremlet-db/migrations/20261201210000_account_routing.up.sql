-- Limits and routing across a member's accounts (architecture sections 13.3 and 13.4, AGT-10,
-- D31): the member's order of their accounts, whether an API key may take over from a limited
-- subscription, whether runs may move between one provider's subscription accounts, and the
-- limits observed on each account.

ALTER TABLE harness_account
    ADD COLUMN routing_order integer CHECK (routing_order BETWEEN 0 AND 1000),
    ADD COLUMN allow_as_fallback boolean NOT NULL DEFAULT false;
GRANT UPDATE (routing_order, allow_as_fallback) ON harness_account TO gremlet_app;

CREATE TABLE account_routing_rule (
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    member_id uuid NOT NULL,
    harness text NOT NULL CHECK (harness IN ('claude_code', 'codex', 'oh_my_pi')),
    provider text NOT NULL CHECK (provider ~ '^[a-z][a-z0-9-]{0,39}$'),
    same_provider_routing boolean NOT NULL DEFAULT false,
    changed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (member_id, harness, provider),
    FOREIGN KEY (org_id, member_id) REFERENCES member (org_id, id) ON DELETE CASCADE
);

ALTER TABLE account_routing_rule ENABLE ROW LEVEL SECURITY;
ALTER TABLE account_routing_rule FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON account_routing_rule USING (org_id = current_org_id());
GRANT SELECT, INSERT, UPDATE ON account_routing_rule TO gremlet_app;

-- One row per account and limit window. A limit error that ends a turn names no window and is
-- kept as the window `turn`.
CREATE TABLE account_limit (
    org_id uuid NOT NULL REFERENCES organization (id) ON DELETE CASCADE,
    account_id uuid NOT NULL,
    "window" text NOT NULL CHECK (length("window") BETWEEN 1 AND 50),
    used_fraction real CHECK (used_fraction BETWEEN 0 AND 1),
    resets_at timestamptz,
    -- Until when the account is known to be exhausted in this window.
    limited_until timestamptz,
    observed_at timestamptz NOT NULL DEFAULT now(),
    source text NOT NULL CHECK (source IN ('limit_error', 'account_status')),
    PRIMARY KEY (account_id, "window"),
    FOREIGN KEY (org_id, account_id) REFERENCES harness_account (org_id, id) ON DELETE CASCADE
);

ALTER TABLE account_limit ENABLE ROW LEVEL SECURITY;
ALTER TABLE account_limit FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON account_limit USING (org_id = current_org_id());
GRANT SELECT, INSERT, UPDATE, DELETE ON account_limit TO gremlet_app;
