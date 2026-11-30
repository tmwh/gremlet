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

/// Where an audit event landed in its organization's hash chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditLink {
    pub seq: i64,
    pub hash: Vec<u8>,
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
    pub audience: String,
    pub occurred_at: OffsetDateTime,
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
    /// Appends an event to the organization's audit chain. Appends are serialized
    /// per organization by a transaction-scoped advisory lock.
    pub async fn append_audit_event(
        &mut self,
        event: &NewAuditEvent<'_>,
    ) -> Result<AuditLink, Error> {
        let org_id = self.org_id;
        let occurred_at = event
            .occurred_at
            .replace_nanosecond(event.occurred_at.microsecond() * 1000)
            .unwrap_or(event.occurred_at);
        let event = NewAuditEvent {
            occurred_at,
            ..event.clone()
        };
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
        let (seq, previous) = match head {
            Some(head) => (head.seq + 1, Some(head.hash)),
            None => (1, None),
        };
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
        Ok(AuditLink { seq, hash })
    }

    /// The change feed's position now: every transaction below it has finished, so
    /// a reader that starts here misses nothing that commits later.
    pub async fn change_feed_head(&mut self) -> Result<i64, Error> {
        let head = sqlx::query_scalar!(
            r#"SELECT pg_snapshot_xmin(pg_current_snapshot())::text AS "xmin!""#
        )
        .fetch_one(self.conn())
        .await?;
        Ok(parse_txid(&head)? - 1)
    }

    /// The change events of the next finished transactions after `after`, at most
    /// `transactions` of them, in transaction order. Only transactions below the
    /// snapshot's xmin are returned, so no transaction that is still running can
    /// later appear before them (architecture section 11.3). Every event of a
    /// transaction comes in the same batch.
    pub async fn released_changes(
        &mut self,
        after: i64,
        transactions: i64,
    ) -> Result<Vec<ChangeRow>, Error> {
        let rows = sqlx::query!(
            r#"
            WITH horizon AS (SELECT pg_snapshot_xmin(pg_current_snapshot()) AS xmin),
            batch AS (
                SELECT DISTINCT c.txid
                FROM change_event c, horizon h
                WHERE c.txid > $1::text::xid8 AND c.txid < h.xmin
                ORDER BY c.txid
                LIMIT $2
            )
            SELECT
                c.txid::text AS "txid!", c.entity_type, c.entity_id, c.operation,
                c.data, c.audience, c.occurred_at
            FROM change_event c
            JOIN batch b ON b.txid = c.txid
            ORDER BY c.txid, c.id
            "#,
            after.to_string(),
            transactions,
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
                    audience: row.audience,
                    occurred_at: row.occurred_at,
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
