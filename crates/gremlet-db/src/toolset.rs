//! The injected toolset's rows (architecture sections 9.3 and 9.5): the idempotency record of
//! every writing call a run makes, which the write limits count, and the lead's run report.

use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

/// What claiming a writing call's key found.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolWriteClaim {
    /// The key is new: this transaction does the work and records the result.
    Claimed,
    /// The call did its work before: the operation it ran and the result it returned.
    Done {
        operation: String,
        output: Option<Value>,
    },
}

impl Tenant {
    /// Claims a writing call's key. A concurrent claim of the same key waits for this one's
    /// transaction, then finds it done.
    pub async fn claim_tool_write(
        &mut self,
        run_id: Uuid,
        call_id: &str,
        team_id: Uuid,
        operation: &str,
    ) -> Result<ToolWriteClaim, Error> {
        let org_id = self.org_id;
        let claimed = sqlx::query_scalar!(
            r#"
            INSERT INTO tool_write (org_id, run_id, call_id, team_id, operation)
            VALUES ($1, $2, $3, $4, $5)
            ON CONFLICT DO NOTHING
            RETURNING true AS "claimed!"
            "#,
            org_id,
            run_id,
            call_id,
            team_id,
            operation,
        )
        .fetch_optional(self.conn())
        .await?;
        if claimed.is_some() {
            return Ok(ToolWriteClaim::Claimed);
        }
        let done = sqlx::query!(
            "SELECT operation, output FROM tool_write WHERE run_id = $1 AND call_id = $2",
            run_id,
            call_id,
        )
        .fetch_one(self.conn())
        .await?;
        Ok(ToolWriteClaim::Done {
            operation: done.operation,
            output: done.output,
        })
    }

    /// The operation a writing call ran and the result it returned, if the call was seen.
    pub async fn tool_write(
        &mut self,
        run_id: Uuid,
        call_id: &str,
    ) -> Result<Option<(String, Option<Value>)>, Error> {
        Ok(sqlx::query!(
            "SELECT operation, output FROM tool_write WHERE run_id = $1 AND call_id = $2",
            run_id,
            call_id,
        )
        .fetch_optional(self.conn())
        .await?
        .map(|row| (row.operation, row.output)))
    }

    /// Records the result of a call this transaction claimed.
    pub async fn finish_tool_write(
        &mut self,
        run_id: Uuid,
        call_id: &str,
        output: &Value,
    ) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE tool_write SET output = $3 WHERE run_id = $1 AND call_id = $2",
            run_id,
            call_id,
            output,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The writing calls a run made, all of them or those of one operation.
    pub async fn count_run_writes(
        &mut self,
        run_id: Uuid,
        operation: Option<&str>,
    ) -> Result<i64, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT count(*) AS "count!" FROM tool_write
            WHERE run_id = $1 AND ($2::text IS NULL OR operation = $2)
            "#,
            run_id,
            operation,
        )
        .fetch_one(self.conn())
        .await
    }

    /// The writing calls a team's runs made since `since`, and when the oldest of them was made.
    pub async fn count_team_writes(
        &mut self,
        team_id: Uuid,
        since: OffsetDateTime,
    ) -> Result<(i64, Option<OffsetDateTime>), Error> {
        let row = sqlx::query!(
            r#"
            SELECT count(*) AS "count!", min(created_at) AS oldest FROM tool_write
            WHERE team_id = $1 AND created_at > $2
            "#,
            team_id,
            since,
        )
        .fetch_one(self.conn())
        .await?;
        Ok((row.count, row.oldest))
    }

    /// Records the outcome the lead declared and its note.
    pub async fn set_run_report(
        &mut self,
        run_id: Uuid,
        outcome: &str,
        note: Option<&str>,
    ) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE run SET reported_outcome = $2, note = $3 WHERE id = $1",
            run_id,
            outcome,
            note,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The outcome the lead declared for a run, if it declared one.
    pub async fn run_reported_outcome(&mut self, run_id: Uuid) -> Result<Option<String>, Error> {
        Ok(
            sqlx::query_scalar!("SELECT reported_outcome FROM run WHERE id = $1", run_id,)
                .fetch_optional(self.conn())
                .await?
                .flatten(),
        )
    }
}
