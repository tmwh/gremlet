//! The audit log and the change feed, written by the operation registry.

use serde::Serialize;
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

#[derive(Debug, Clone, Serialize)]
pub struct NewAuditEvent<'a> {
    pub id: Uuid,
    pub occurred_at: OffsetDateTime,
    pub principal_type: &'a str,
    pub principal_id: Uuid,
    pub on_behalf_of_member_id: Option<Uuid>,
    pub via: &'a str,
    pub operation: &'a str,
    pub resource_type: Option<&'a str>,
    pub resource_id: Option<Uuid>,
    pub decision: &'a str,
    pub summary: &'a str,
}

/// An audit event waiting for its transaction's commit.
#[derive(Debug)]
pub(crate) struct AuditEntry {
    id: Uuid,
    occurred_at: OffsetDateTime,
    principal_type: String,
    principal_id: Uuid,
    on_behalf_of_member_id: Option<Uuid>,
    via: String,
    operation: String,
    resource_type: Option<String>,
    resource_id: Option<Uuid>,
    decision: String,
    summary: String,
}

impl AuditEntry {
    fn event(&self) -> NewAuditEvent<'_> {
        NewAuditEvent {
            id: self.id,
            occurred_at: self.occurred_at,
            principal_type: &self.principal_type,
            principal_id: self.principal_id,
            on_behalf_of_member_id: self.on_behalf_of_member_id,
            via: &self.via,
            operation: &self.operation,
            resource_type: self.resource_type.as_deref(),
            resource_id: self.resource_id,
            decision: &self.decision,
            summary: &self.summary,
        }
    }
}

/// The chain hash of an event: SHA-256 over the previous hash and the event's
/// fields as JSON, with the time in microseconds, which is what Postgres stores.
pub fn audit_hash(
    org_id: Uuid,
    seq: i64,
    previous: Option<&[u8]>,
    event: &NewAuditEvent<'_>,
) -> Vec<u8> {
    #[derive(Serialize)]
    struct Hashed<'a> {
        org_id: Uuid,
        seq: i64,
        occurred_at_us: i128,
        event: &'a NewAuditEvent<'a>,
    }
    let fields = serde_json::to_vec(&Hashed {
        org_id,
        seq,
        occurred_at_us: event.occurred_at.unix_timestamp_nanos() / 1000,
        event,
    })
    .unwrap_or_default();
    let mut digest = Sha256::new();
    digest.update(previous.unwrap_or_default());
    digest.update(fields);
    digest.finalize().to_vec()
}

#[derive(Debug, Clone)]
pub struct ChangeRow {
    /// The transaction that wrote the event: the change feed's cursor.
    pub txid: i64,
    pub entity_type: String,
    pub entity_id: Uuid,
    pub operation: String,
    pub data: serde_json::Value,
    pub occurred_at: OffsetDateTime,
    /// Whether the reader may see it.
    pub visible: bool,
}

fn parse_txid(text: &str) -> Result<i64, Error> {
    text.parse()
        .map_err(|error: std::num::ParseIntError| Error::Decode(error.into()))
}

#[derive(Debug, Clone)]
pub struct NewChangeEvent<'a> {
    pub entity_type: &'a str,
    pub entity_id: Uuid,
    pub operation: &'a str,
    pub data: serde_json::Value,
    pub audience: &'a str,
}

impl Tenant {
    /// Appends an event to the organization's audit chain when the transaction commits.
    ///
    /// Lock order: the chain is serialized per organization by a transaction-scoped advisory
    /// lock, and that lock is the last one a transaction takes. Every other write of the
    /// transaction, among them those that move the organization's `orchestration_due` row
    /// (a new trigger or wait, an ended run), happens before it, so two transactions never
    /// hold these two locks in opposite orders. [`Tenant::commit`] writes the events.
    pub fn append_audit_event(&mut self, event: &NewAuditEvent<'_>) {
        let occurred_at = event
            .occurred_at
            .replace_nanosecond(event.occurred_at.microsecond() * 1000)
            .unwrap_or(event.occurred_at);
        self.audit.push(AuditEntry {
            id: event.id,
            occurred_at,
            principal_type: event.principal_type.to_owned(),
            principal_id: event.principal_id,
            on_behalf_of_member_id: event.on_behalf_of_member_id,
            via: event.via.to_owned(),
            operation: event.operation.to_owned(),
            resource_type: event.resource_type.map(str::to_owned),
            resource_id: event.resource_id,
            decision: event.decision.to_owned(),
            summary: event.summary.to_owned(),
        });
    }

    /// Writes the appended audit events to the chain, as the transaction's last statements.
    pub(crate) async fn write_audit(&mut self) -> Result<(), Error> {
        if self.audit.is_empty() {
            return Ok(());
        }
        let org_id = self.org_id;
        let entries = std::mem::take(&mut self.audit);
        sqlx::query!(
            "SELECT pg_advisory_xact_lock(hashtextextended('gremlet.audit_event:' || $1::uuid::text, 0))",
            org_id,
        )
        .execute(self.conn())
        .await?;
        let head = sqlx::query!(
            "SELECT seq, hash FROM audit_event WHERE org_id = $1 ORDER BY seq DESC LIMIT 1",
            org_id,
        )
        .fetch_optional(self.conn())
        .await?;
        let (mut seq, mut previous) = match head {
            Some(head) => (head.seq, Some(head.hash)),
            None => (0, None),
        };

        for entry in &entries {
            let event = entry.event();
            seq += 1;
            let hash = audit_hash(org_id, seq, previous.as_deref(), &event);
            sqlx::query!(
                r#"
                INSERT INTO audit_event (
                    id, org_id, seq, occurred_at, principal_type, principal_id, on_behalf_of_member_id,
                    via, operation, resource_type, resource_id, decision, summary, previous_hash, hash
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
                "#,
                event.id,
                org_id,
                seq,
                event.occurred_at,
                event.principal_type,
                event.principal_id,
                event.on_behalf_of_member_id,
                event.via,
                event.operation,
                event.resource_type,
                event.resource_id,
                event.decision,
                event.summary,
                previous,
                hash,
            )
            .execute(self.conn())
            .await?;
            previous = Some(hash);
        }
        Ok(())
    }

    /// The change feed's position now: every transaction of this database below it has
    /// finished, so a reader that starts here misses nothing that commits later.
    pub async fn change_feed_head(&mut self) -> Result<i64, Error> {
        Ok(self.change_feed_horizon().await? - 1)
    }

    /// The oldest transaction id this database may still be running (architecture section
    /// 11.3): the oldest id of the current snapshot that is still in progress, leaving out
    /// only those positively attributed to another database on the same server, through
    /// `pg_stat_activity` (a backend's `backend_xid` and its database) or
    /// `pg_prepared_xacts`. An id that cannot be attributed counts as this database's, so a
    /// role that cannot read other backends' transaction ids gets the snapshot's xmin, as
    /// before. With nothing in progress here, it is the snapshot's xmax.
    async fn change_feed_horizon(&mut self) -> Result<i64, Error> {
        let horizon = sqlx::query_scalar!(
            r#"
            SELECT coalesce(
                (
                    SELECT x
                    FROM pg_snapshot_xip(s.snapshot) AS x
                    WHERE NOT EXISTS (
                        SELECT 1
                        FROM pg_stat_activity a
                        JOIN pg_database d ON d.oid = a.datid
                        WHERE a.backend_xid = xid(x) AND d.datname <> current_database()
                    )
                    AND NOT EXISTS (
                        SELECT 1
                        FROM pg_prepared_xacts p
                        WHERE p.transaction = xid(x) AND p.database <> current_database()
                    )
                    ORDER BY x
                    LIMIT 1
                ),
                pg_snapshot_xmax(s.snapshot)
            )::text AS "horizon!"
            FROM (SELECT pg_current_snapshot() AS snapshot) s
            "#
        )
        .fetch_one(self.conn())
        .await?;
        parse_txid(&horizon)
    }

    /// The change events of the next finished transactions after `after`, at most
    /// `transactions` of them, in transaction order. Only transactions below the
    /// horizon are returned, so no transaction that is still running can later appear
    /// before them (architecture section 11.3): every transaction below it had finished
    /// when it was read, so this later statement sees all of them. Every event of a
    /// transaction comes in the same batch.
    ///
    /// Each row says whether the reader may see it, by its audience: `see_all` for owners and
    /// admins, `member` the reader's own member (`member:<id>` audiences), and the member
    /// set with [`Tenant::read_as`] for the visibility of projects, teams, and issues.
    pub async fn released_changes(
        &mut self,
        after: i64,
        transactions: i64,
        see_all: bool,
        member: Option<Uuid>,
    ) -> Result<Vec<ChangeRow>, Error> {
        let horizon = self.change_feed_horizon().await?;
        let rows = sqlx::query!(
            r#"
            WITH batch AS (
                SELECT DISTINCT c.txid
                FROM change_event c
                WHERE c.txid > $1::text::xid8 AND c.txid < $3::text::xid8
                ORDER BY c.txid
                LIMIT $2
            )
            SELECT
                c.txid::text AS "txid!", c.entity_type, c.entity_id, c.operation,
                c.data, c.occurred_at,
                CASE split_part(c.audience, ':', 1)
                    WHEN 'organization' THEN true
                    WHEN 'managers' THEN $4
                    WHEN 'member' THEN coalesce(right(c.audience, 32)::uuid = $5, false)
                    WHEN 'project' THEN project_visible($4, right(c.audience, 32)::uuid)
                    WHEN 'team' THEN team_visible($4, right(c.audience, 32)::uuid)
                    WHEN 'issue' THEN $4 OR EXISTS (
                        SELECT 1 FROM issue i
                        WHERE i.id = right(c.audience, 32)::uuid
                          AND issue_visible(false, i.project_id, i.assignee_team_id))
                    WHEN 'lost_project' THEN
                        coalesce(split_part(c.audience, ':', 2) = 'all'
                            OR split_part(c.audience, ':', 2) = replace($5::text, '-', ''), false)
                        AND NOT project_visible($4, right(c.audience, 32)::uuid)
                    WHEN 'lost_team' THEN
                        coalesce(split_part(c.audience, ':', 2) = 'all'
                            OR split_part(c.audience, ':', 2) = replace($5::text, '-', ''), false)
                        AND NOT team_visible($4, right(c.audience, 32)::uuid)
                        AND EXISTS (
                            SELECT 1 FROM team t
                            WHERE t.id = right(c.audience, 32)::uuid
                              AND project_visible($4, t.project_id))
                    WHEN 'lost_issue' THEN
                        issue_visible($4, split_part(c.audience, ':', 2)::uuid,
                            nullif(split_part(c.audience, ':', 3), 'none')::uuid)
                        AND NOT ($4 OR EXISTS (
                            SELECT 1 FROM issue i
                            WHERE i.id = right(c.audience, 32)::uuid
                              AND issue_visible(false, i.project_id, i.assignee_team_id)))
                    ELSE false
                END AS "visible!"
            FROM change_event c
            JOIN batch b ON b.txid = c.txid
            ORDER BY c.txid, c.id
            "#,
            after.to_string(),
            transactions,
            horizon.to_string(),
            see_all,
            member,
        )
        .fetch_all(self.conn())
        .await?;
        rows.into_iter()
            .map(|row| {
                Ok(ChangeRow {
                    txid: parse_txid(&row.txid)?,
                    entity_type: row.entity_type,
                    entity_id: row.entity_id,
                    operation: row.operation,
                    data: row.data,
                    occurred_at: row.occurred_at,
                    visible: row.visible,
                })
            })
            .collect()
    }

    pub async fn append_change_event(&mut self, event: &NewChangeEvent<'_>) -> Result<i64, Error> {
        let org_id = self.org_id;
        sqlx::query_scalar!(
            r#"
            INSERT INTO change_event (org_id, entity_type, entity_id, operation, data, audience)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING id
            "#,
            org_id,
            event.entity_type,
            event.entity_id,
            event.operation,
            event.data,
            event.audience,
        )
        .fetch_one(self.conn())
        .await
    }
}
