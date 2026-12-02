use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, HoldRow, Tenant};

/// One usage report to record: the run's attribution comes from the run, its team, and its
/// attempt, so only what the report says is given here.
pub struct NewUsage<'a> {
    pub id: Uuid,
    pub run_id: Uuid,
    pub attempt: i32,
    /// The usage event's sequence number in the attempt, or 0 for the attempt's end.
    pub seq: i64,
    pub session_agent_id: Option<Uuid>,
    /// As the adapter reports it: a model name, or "provider/model" for oh-my-pi.
    pub model: Option<&'a str>,
    pub input_tokens: i64,
    pub cached_input_tokens: i64,
    pub output_tokens: i64,
    pub duration_ms: i64,
    pub cost_reported: Option<f64>,
    pub occurred_at: OffsetDateTime,
}

/// What a recorded usage row charges to the budgets that cover it.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedUsage {
    pub issue_id: Uuid,
    pub team_id: Uuid,
    pub project_id: Uuid,
    pub tokens: i64,
    pub duration_ms: i64,
    /// The reported cost, else the estimate; 0 when neither is known.
    pub cost: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelPriceRow {
    pub id: Uuid,
    pub provider: String,
    pub model: String,
    pub effective_from: OffsetDateTime,
    pub input_per_mtok: f64,
    pub cached_input_per_mtok: f64,
    pub output_per_mtok: f64,
    pub set_by_member_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
}

pub struct NewModelPrice<'a> {
    pub id: Uuid,
    pub provider: &'a str,
    pub model: &'a str,
    pub effective_from: OffsetDateTime,
    pub input_per_mtok: f64,
    pub cached_input_per_mtok: f64,
    pub output_per_mtok: f64,
    pub set_by_member_id: Option<Uuid>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BudgetRow {
    pub id: Uuid,
    pub scope_type: String,
    pub scope_id: Uuid,
    pub metric: String,
    pub period: String,
    pub limit_value: f64,
    pub thresholds: Vec<i32>,
    pub set_by_member_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub archived_at: Option<OffsetDateTime>,
    /// The budget of the managing team's ceiling or project this team budget was carved from.
    pub carved_from_budget_id: Option<Uuid>,
}

pub struct NewBudget<'a> {
    pub id: Uuid,
    pub scope_type: &'a str,
    pub scope_id: Uuid,
    pub metric: &'a str,
    pub period: &'a str,
    pub limit_value: f64,
    pub thresholds: &'a [i32],
    pub set_by_member_id: Option<Uuid>,
    /// For a team budget carved from its managing team's ceiling or its project's budget. A
    /// budget set again keeps the budget it was carved from.
    pub carved_from_budget_id: Option<Uuid>,
}

/// A budget's counter in one period.
#[derive(Clone, Debug, PartialEq)]
pub struct BudgetUsageRow {
    pub used_value: f64,
    pub alerted_thresholds: Vec<i32>,
}

/// Usage summed over one value of the dimension a summary groups by.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageSumRow {
    /// The dimension's value as text: an id, a provider, or a model; null where the rows have
    /// none (an organization key has no worker login, a report may name no model).
    pub key: Option<String>,
    pub records: i64,
    pub input_tokens: i64,
    pub cached_input_tokens: i64,
    pub output_tokens: i64,
    pub duration_ms: i64,
    pub cost_reported: Option<f64>,
    pub cost_estimated: Option<f64>,
    /// Rows whose cost is neither reported nor estimated.
    pub unpriced_records: i64,
}

/// Which usage rows a summary sums.
#[derive(Clone, Debug, Default)]
pub struct UsageFilter {
    pub from: Option<OffsetDateTime>,
    pub to: Option<OffsetDateTime>,
    pub project_id: Option<Uuid>,
    pub team_id: Option<Uuid>,
    pub issue_id: Option<Uuid>,
    pub member_id: Option<Uuid>,
    pub run_id: Option<Uuid>,
}

impl Tenant {
    /// Notes that the run's usage was reported. Returns whether that changed its state.
    pub async fn mark_usage_reported(&mut self, run_id: Uuid) -> Result<bool, Error> {
        let updated = sqlx::query!(
            "UPDATE run SET usage_state = 'reported' WHERE id = $1 AND usage_state <> 'reported'",
            run_id,
        )
        .execute(self.conn())
        .await?;
        Ok(updated.rows_affected() > 0)
    }

    /// What the platform knows of each run's usage: pending, reported, unknown, or none.
    pub async fn runs_usage_state(
        &mut self,
        run_ids: &[Uuid],
    ) -> Result<Vec<(Uuid, String)>, Error> {
        let rows = sqlx::query!(
            "SELECT id, usage_state FROM run WHERE id = ANY($1)",
            run_ids,
        )
        .fetch_all(self.conn())
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.id, row.usage_state))
            .collect())
    }

    /// Records one usage report once: a report already recorded for the same attempt and
    /// sequence number records nothing and returns None. The provider is the part of the model
    /// before its "/", else the provider of the team's harness; the estimated cost uses the
    /// organization's price for that provider and model in effect when the usage occurred.
    pub async fn insert_usage(
        &mut self,
        new: &NewUsage<'_>,
    ) -> Result<Option<RecordedUsage>, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            RecordedUsage,
            r#"
            WITH source AS (
                SELECT r.id AS run_id, r.issue_id, r.team_id, t.project_id, t.harness,
                    r.responsible_member_id, a.account_id, a.organization_key_id,
                    sa.agent_id,
                    CASE
                        WHEN strpos($6::text, '/') > 0 THEN split_part($6::text, '/', 1)
                        WHEN t.harness = 'claude_code' THEN 'anthropic'
                        WHEN t.harness = 'codex' THEN 'openai'
                    END AS provider,
                    CASE
                        WHEN strpos($6::text, '/') > 0 THEN substr($6::text, strpos($6::text, '/') + 1)
                        ELSE $6::text
                    END AS model
                FROM run r
                JOIN team t ON t.id = r.team_id
                JOIN run_attempt a ON a.run_id = r.id AND a.attempt = $3
                LEFT JOIN session_agent sa ON sa.id = $5
                WHERE r.id = $2
            ),
            priced AS (
                SELECT s.*, p.id AS price_id,
                    (($7::int8 * p.input_per_mtok + $8::int8 * p.cached_input_per_mtok
                        + $9::int8 * p.output_per_mtok) / 1000000.0) AS estimate
                FROM source s
                LEFT JOIN LATERAL (
                    SELECT mp.id, mp.input_per_mtok, mp.cached_input_per_mtok, mp.output_per_mtok
                    FROM model_price mp
                    WHERE mp.provider = s.provider AND mp.model = s.model
                      AND mp.effective_from <= $12
                    ORDER BY mp.effective_from DESC
                    LIMIT 1
                ) p ON true
            )
            INSERT INTO usage_record (id, org_id, run_id, attempt, seq, issue_id, team_id,
                project_id, agent_id, session_agent_id, member_id, account_id,
                organization_key_id, harness, provider, model, input_tokens, cached_input_tokens,
                output_tokens, duration_ms, cost_reported, cost_estimated, price_source,
                model_price_id, occurred_at)
            SELECT $1, $13, p.run_id, $3, $4, p.issue_id, p.team_id, p.project_id, p.agent_id,
                $5, p.responsible_member_id, p.account_id, p.organization_key_id, p.harness,
                p.provider, p.model, $7, $8, $9, $10, $11, p.estimate,
                CASE WHEN $11::float8 IS NOT NULL THEN 'reported'
                    WHEN p.price_id IS NOT NULL THEN 'price_table'
                    ELSE 'unknown' END,
                p.price_id, $12
            FROM priced p
            ON CONFLICT (run_id, attempt, seq) DO NOTHING
            RETURNING issue_id, team_id, project_id,
                (input_tokens + cached_input_tokens + output_tokens) AS "tokens!",
                duration_ms,
                coalesce(cost_reported, cost_estimated, 0) AS "cost!"
            "#,
            new.id,
            new.run_id,
            new.attempt,
            new.seq,
            new.session_agent_id,
            new.model,
            new.input_tokens,
            new.cached_input_tokens,
            new.output_tokens,
            new.duration_ms,
            new.cost_reported,
            new.occurred_at,
            org,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The tokens and reported cost an attempt's usage events recorded: input, cached input,
    /// output, and the reported cost.
    pub async fn attempt_event_usage(
        &mut self,
        run_id: Uuid,
        attempt: i32,
    ) -> Result<(i64, i64, i64, f64), Error> {
        let row = sqlx::query!(
            r#"
            SELECT coalesce(sum(input_tokens), 0)::int8 AS "input!",
                coalesce(sum(cached_input_tokens), 0)::int8 AS "cached!",
                coalesce(sum(output_tokens), 0)::int8 AS "output!",
                coalesce(sum(cost_reported), 0)::float8 AS "cost!"
            FROM usage_record WHERE run_id = $1 AND attempt = $2 AND seq > 0
            "#,
            run_id,
            attempt,
        )
        .fetch_one(self.conn())
        .await?;
        Ok((row.input, row.cached, row.output, row.cost))
    }

    /// Usage summed by one dimension: issue, agent, team, project, member, account, provider,
    /// model, run, or organization.
    pub async fn usage_sums(
        &mut self,
        group_by: &str,
        filter: &UsageFilter,
        limit: i64,
    ) -> Result<Vec<UsageSumRow>, Error> {
        sqlx::query_as!(
            UsageSumRow,
            r#"
            SELECT
                CASE $1::text
                    WHEN 'issue' THEN issue_id::text
                    WHEN 'agent' THEN agent_id::text
                    WHEN 'team' THEN team_id::text
                    WHEN 'project' THEN project_id::text
                    WHEN 'member' THEN member_id::text
                    WHEN 'account' THEN coalesce('account:' || account_id::text,
                        'key:' || organization_key_id::text)
                    WHEN 'provider' THEN provider
                    WHEN 'model' THEN model
                    WHEN 'run' THEN run_id::text
                    ELSE org_id::text
                END AS key,
                count(*) AS "records!",
                coalesce(sum(input_tokens), 0)::int8 AS "input_tokens!",
                coalesce(sum(cached_input_tokens), 0)::int8 AS "cached_input_tokens!",
                coalesce(sum(output_tokens), 0)::int8 AS "output_tokens!",
                coalesce(sum(duration_ms), 0)::int8 AS "duration_ms!",
                sum(cost_reported) AS cost_reported,
                sum(cost_estimated) AS cost_estimated,
                count(*) FILTER (WHERE cost_reported IS NULL AND cost_estimated IS NULL
                    AND (input_tokens + cached_input_tokens + output_tokens) > 0)
                    AS "unpriced_records!"
            FROM usage_record
            WHERE ($2::timestamptz IS NULL OR occurred_at >= $2)
              AND ($3::timestamptz IS NULL OR occurred_at < $3)
              AND ($4::uuid IS NULL OR project_id = $4)
              AND ($5::uuid IS NULL OR team_id = $5)
              AND ($6::uuid IS NULL OR issue_id = $6)
              AND ($7::uuid IS NULL OR member_id = $7)
              AND ($8::uuid IS NULL OR run_id = $8)
            GROUP BY 1
            ORDER BY coalesce(sum(input_tokens + cached_input_tokens + output_tokens), 0) DESC, 1
            LIMIT $9
            "#,
            group_by,
            filter.from,
            filter.to,
            filter.project_id,
            filter.team_id,
            filter.issue_id,
            filter.member_id,
            filter.run_id,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The organization's prices, newest first for each model.
    pub async fn model_prices(&mut self) -> Result<Vec<ModelPriceRow>, Error> {
        sqlx::query_as!(
            ModelPriceRow,
            r#"
            SELECT id, provider, model, effective_from, input_per_mtok, cached_input_per_mtok,
                output_per_mtok, set_by_member_id, created_at
            FROM model_price
            ORDER BY provider, model, effective_from DESC
            "#,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Sets a model's price from a time on; a price already set from that same time is
    /// replaced.
    pub async fn set_model_price(
        &mut self,
        new: &NewModelPrice<'_>,
    ) -> Result<ModelPriceRow, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            ModelPriceRow,
            r#"
            INSERT INTO model_price (id, org_id, provider, model, effective_from, input_per_mtok,
                cached_input_per_mtok, output_per_mtok, set_by_member_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            ON CONFLICT (org_id, provider, model, effective_from) DO UPDATE SET
                input_per_mtok = EXCLUDED.input_per_mtok,
                cached_input_per_mtok = EXCLUDED.cached_input_per_mtok,
                output_per_mtok = EXCLUDED.output_per_mtok,
                set_by_member_id = EXCLUDED.set_by_member_id
            RETURNING id, provider, model, effective_from, input_per_mtok, cached_input_per_mtok,
                output_per_mtok, set_by_member_id, created_at
            "#,
            new.id,
            org,
            new.provider,
            new.model,
            new.effective_from,
            new.input_per_mtok,
            new.cached_input_per_mtok,
            new.output_per_mtok,
            new.set_by_member_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// The budgets in force that a run of this issue, team, and project counts against.
    pub async fn budgets_covering(
        &mut self,
        issue_id: Uuid,
        team_id: Uuid,
        project_id: Uuid,
    ) -> Result<Vec<BudgetRow>, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            BudgetRow,
            r#"
            SELECT id, scope_type, scope_id, metric, period, limit_value, thresholds,
                set_by_member_id, created_at, updated_at, archived_at, carved_from_budget_id
            FROM budget
            WHERE archived_at IS NULL
              AND ((scope_type = 'organization' AND scope_id = $1)
                OR (scope_type = 'project' AND scope_id = $2)
                OR (scope_type = 'team' AND scope_id = $3)
                OR (scope_type = 'subtree' AND scope_id IN (SELECT l.id FROM team_lineage($3) l))
                OR (scope_type = 'issue' AND scope_id = $4))
            ORDER BY created_at, id
            "#,
            org,
            project_id,
            team_id,
            issue_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The budgets in force, or those on one scope.
    pub async fn budgets(&mut self, scope: Option<(&str, Uuid)>) -> Result<Vec<BudgetRow>, Error> {
        let (scope_type, scope_id) = scope.unzip();
        sqlx::query_as!(
            BudgetRow,
            r#"
            SELECT id, scope_type, scope_id, metric, period, limit_value, thresholds,
                set_by_member_id, created_at, updated_at, archived_at, carved_from_budget_id
            FROM budget
            WHERE archived_at IS NULL
              AND ($1::text IS NULL OR (scope_type = $1 AND scope_id = $2))
            ORDER BY scope_type, created_at, id
            "#,
            scope_type,
            scope_id,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn budget(&mut self, id: Uuid) -> Result<Option<BudgetRow>, Error> {
        sqlx::query_as!(
            BudgetRow,
            r#"
            SELECT id, scope_type, scope_id, metric, period, limit_value, thresholds,
                set_by_member_id, created_at, updated_at, archived_at, carved_from_budget_id
            FROM budget WHERE id = $1
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Creates the budget for a scope, metric, and period, or sets the limit and thresholds of
    /// the one in force.
    pub async fn set_budget(&mut self, new: &NewBudget<'_>) -> Result<BudgetRow, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            BudgetRow,
            r#"
            INSERT INTO budget (id, org_id, scope_type, scope_id, metric, period, limit_value,
                thresholds, set_by_member_id, carved_from_budget_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            ON CONFLICT (org_id, scope_type, scope_id, metric, period)
                WHERE archived_at IS NULL
            DO UPDATE SET limit_value = EXCLUDED.limit_value, thresholds = EXCLUDED.thresholds,
                set_by_member_id = EXCLUDED.set_by_member_id, updated_at = now(),
                carved_from_budget_id = coalesce(EXCLUDED.carved_from_budget_id,
                    budget.carved_from_budget_id)
            RETURNING id, scope_type, scope_id, metric, period, limit_value, thresholds,
                set_by_member_id, created_at, updated_at, archived_at, carved_from_budget_id
            "#,
            new.id,
            org,
            new.scope_type,
            new.scope_id,
            new.metric,
            new.period,
            new.limit_value,
            new.thresholds,
            new.set_by_member_id,
            new.carved_from_budget_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Ends a budget; returns None when it had ended already.
    pub async fn archive_budget(&mut self, id: Uuid) -> Result<Option<BudgetRow>, Error> {
        sqlx::query_as!(
            BudgetRow,
            r#"
            UPDATE budget SET archived_at = now(), updated_at = now()
            WHERE id = $1 AND archived_at IS NULL
            RETURNING id, scope_type, scope_id, metric, period, limit_value, thresholds,
                set_by_member_id, created_at, updated_at, archived_at, carved_from_budget_id
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Adds to a budget's counter for the period that starts at period_start and returns it.
    pub async fn charge_budget(
        &mut self,
        budget_id: Uuid,
        period_start: OffsetDateTime,
        amount: f64,
    ) -> Result<BudgetUsageRow, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            BudgetUsageRow,
            r#"
            INSERT INTO budget_usage (budget_id, org_id, period_start, used_value)
            VALUES ($1, $2, $3, $4)
            ON CONFLICT (budget_id, period_start) DO UPDATE
                SET used_value = budget_usage.used_value + EXCLUDED.used_value, updated_at = now()
            RETURNING used_value, alerted_thresholds
            "#,
            budget_id,
            org,
            period_start,
            amount,
        )
        .fetch_one(self.conn())
        .await
    }

    /// A budget's counter for the period that starts at period_start: zero before any usage.
    pub async fn budget_usage(
        &mut self,
        budget_id: Uuid,
        period_start: OffsetDateTime,
    ) -> Result<BudgetUsageRow, Error> {
        let row = sqlx::query_as!(
            BudgetUsageRow,
            r#"
            SELECT used_value, alerted_thresholds FROM budget_usage
            WHERE budget_id = $1 AND period_start = $2
            "#,
            budget_id,
            period_start,
        )
        .fetch_optional(self.conn())
        .await?;
        Ok(row.unwrap_or(BudgetUsageRow {
            used_value: 0.0,
            alerted_thresholds: Vec::new(),
        }))
    }

    /// Records the thresholds of a period the people who may raise the budget were told about.
    pub async fn mark_budget_alerted(
        &mut self,
        budget_id: Uuid,
        period_start: OffsetDateTime,
        thresholds: &[i32],
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE budget_usage
            SET alerted_thresholds = ARRAY(
                SELECT DISTINCT unnest(alerted_thresholds || $3::int4[]) ORDER BY 1
            )
            WHERE budget_id = $1 AND period_start = $2
            "#,
            budget_id,
            period_start,
            thresholds,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The active hold a budget placed, if any.
    pub async fn budget_hold(&mut self, budget_id: Uuid) -> Result<Option<HoldRow>, Error> {
        sqlx::query_as!(
            HoldRow,
            r#"
            SELECT id, scope_type, scope_id, reason, note, set_by_member_id, created_at,
                released_by_member_id, released_at, set_by_team_id, released_by_team_id
            FROM hold
            WHERE scope_type = 'budget' AND scope_id = $1 AND released_at IS NULL
            ORDER BY created_at
            LIMIT 1
            "#,
            budget_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Every active hold a budget placed.
    pub async fn budget_holds(&mut self) -> Result<Vec<HoldRow>, Error> {
        sqlx::query_as!(
            HoldRow,
            r#"
            SELECT id, scope_type, scope_id, reason, note, set_by_member_id, created_at,
                released_by_member_id, released_at, set_by_team_id, released_by_team_id
            FROM hold
            WHERE scope_type = 'budget' AND released_at IS NULL
            ORDER BY created_at, id
            "#,
        )
        .fetch_all(self.conn())
        .await
    }
}
