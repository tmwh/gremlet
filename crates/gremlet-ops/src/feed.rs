//! The change feed as clients read it over `GET /v1/stream` (architecture
//! sections 11.3 and 11.5). The event types here are the stream's contract: the
//! API layer serializes them, and the OpenAPI document describes them.

use std::collections::{BTreeMap, HashSet};

use gremlet_core::id::{IssueId, RunId};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{ChangeRow, Sight, Tenant};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use crate::ops::TranscriptEvent;
use crate::platform::internal;

/// The organization's change feed: every entity change the member may see, the changes
/// only they may see, such as their harness accounts, included.
pub const ORG_TOPIC: &str = "org";

/// How many finished transactions one read of the feed returns at most.
pub(crate) const TRANSACTIONS_PER_BATCH: i64 = 100;

/// A topic's position, as sent in an event's `id` and accepted in `cursors`
/// and `Last-Event-ID`: `org:<n>`. Clients treat it as opaque.
pub fn format_cursor(position: i64) -> String {
    format!("{ORG_TOPIC}:{position}")
}

/// Reads `org:<n>`. Anything else, a cursor of another topic included, is invalid.
pub fn parse_cursor(cursor: &str) -> Result<i64> {
    cursor
        .strip_prefix("org:")
        .and_then(|position| position.parse::<i64>().ok())
        .filter(|position| *position >= 0)
        .ok_or_else(|| {
            Error::invalid_input(format!("{cursor:?} is not a cursor of the form org:<n>"))
        })
}

/// The topic of an issue's transcript: `issue:<id>`.
pub fn issue_topic(issue_id: IssueId) -> String {
    format!("issue:{issue_id}")
}

/// An issue topic's position: `issue:<id>:<seq>`, the sequence number of the last event sent.
pub fn format_issue_cursor(issue_id: IssueId, seq: i64) -> String {
    format!("issue:{issue_id}:{seq}")
}

/// Reads `issue:<id>:<seq>`.
pub fn parse_issue_cursor(cursor: &str) -> Result<(IssueId, i64)> {
    let invalid = || {
        Error::invalid_input(format!(
            "{cursor:?} is not a cursor of the form issue:<id>:<seq>"
        ))
    };
    let (topic, seq) = cursor.rsplit_once(':').ok_or_else(invalid)?;
    let issue_id = topic
        .strip_prefix("issue:")
        .and_then(|id| id.parse::<IssueId>().ok())
        .ok_or_else(invalid)?;
    let seq = seq
        .parse::<i64>()
        .ok()
        .filter(|seq| *seq >= 0)
        .ok_or_else(invalid)?;
    Ok((issue_id, seq))
}

/// The `data` of a `transcript` event: one durable event of an issue's transcript.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct StreamTranscript {
    /// The topic the event belongs to: `issue:<id>`.
    pub topic: String,
    #[serde(flatten)]
    pub event: TranscriptEvent,
}

/// The `data` of a `delta` event, the next text of an item still being produced, and of a
/// `snapshot` event, an item's whole text so far. Neither is stored or has an `id`: the
/// `transcript` event that completes the item carries its full text.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct StreamDelta {
    /// The topic the event belongs to: `issue:<id>`.
    pub topic: String,
    /// The run producing it.
    pub run_id: RunId,
    /// The agent of the session producing it, as the worker names it.
    pub agent: String,
    /// Groups the deltas and the completing event of one item.
    pub item_id: String,
    /// `message` or `reasoning`.
    pub kind: String,
    /// The text: the next part in a `delta`, everything so far in a `snapshot`.
    pub text: String,
}

/// The `data` of the `ready` event, sent first on every connection.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct StreamReady {
    /// Each topic's cursor: the stream continues after it. Pass it back as `cursors` or `Last-Event-ID` to resume.
    pub cursors: BTreeMap<String, String>,
}

/// The `data` of a `change` event: one entity a committed operation changed.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct StreamChange {
    /// The topic the event belongs to: `org`.
    pub topic: String,
    /// The kind of entity, such as `issue` or `organization`.
    pub entity_type: String,
    /// The entity's identifier, as the REST API returns it.
    pub entity_id: String,
    /// What happened to the entity: `created`, `updated`, or `deleted`; or `removed` when the
    /// reader no longer sees it, with only its `id` in `data`.
    pub operation: String,
    /// When the change was made.
    pub occurred_at: Timestamp,
    /// The entity's new public representation, exactly as the REST API returns it.
    pub data: Value,
}

/// The `data` of a `reset` event: the topic's cursor is unknown or older than the feed keeps.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct StreamReset {
    /// The topic to refetch through REST. The stream continues from the topic's current head.
    pub topic: String,
}

/// The `data` of a `heartbeat` event, sent every 15 seconds.
#[derive(Debug, Clone, Default, Serialize, JsonSchema)]
pub struct StreamHeartbeat {}

/// One change to send, with the cursor to put in its `id`. Only the last change
/// of a transaction carries a cursor, so a client that reconnects in the middle of
/// a transaction gets the whole transaction again rather than half of it.
#[derive(Debug, Clone)]
pub struct FeedChange {
    pub change: StreamChange,
    pub cursor: Option<String>,
}

/// One read of the feed.
#[derive(Debug, Clone)]
pub struct FeedBatch {
    pub changes: Vec<FeedChange>,
    /// The position after this batch.
    pub position: i64,
    /// Whether more finished transactions may follow right away.
    pub more: bool,
}

/// Where a stream starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedStart {
    pub position: i64,
    /// The requested cursor is not one this feed can continue from.
    pub reset: bool,
}

/// Takes out of each payload the reader may see what they could not read through the API: a
/// related issue, the issue one is stuck on, or the issue a wait waits on, when hidden from
/// them, and another member's unread counts, which become the reader's own.
pub(crate) async fn for_reader(
    tenant: &mut Tenant,
    sight: &Sight,
    member: Option<Uuid>,
    rows: &mut [ChangeRow],
) -> Result<()> {
    let referenced: Vec<Uuid> = rows
        .iter()
        .filter(|row| row.visible)
        .flat_map(|row| match row.entity_type.as_str() {
            "issue" => row.data["relations"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|relation| &relation["issue_id"])
                .chain([&row.data["stuck"]["issue_id"]])
                .collect::<Vec<_>>(),
            "wait" => vec![&row.data["waited_issue_id"]],
            _ => Vec::new(),
        })
        .filter_map(|id| id.as_str()?.parse::<IssueId>().ok())
        .map(IssueId::uuid)
        .collect();
    let seen: HashSet<String> = tenant
        .issue_keys(&referenced, sight)
        .await
        .map_err(internal)?
        .into_iter()
        .map(|(id, _)| IssueId::from_uuid(id).to_string())
        .collect();
    let sees = |id: &Value| id.as_str().is_some_and(|id| seen.contains(id));
    for row in rows.iter_mut().filter(|row| row.visible) {
        match row.entity_type.as_str() {
            "issue" => {
                if let Some(relations) = row.data["relations"].as_array_mut() {
                    relations.retain(|relation| sees(&relation["issue_id"]));
                }
                let stuck = &mut row.data["stuck"];
                if stuck.is_object() && !sees(&stuck["issue_id"]) {
                    stuck["issue_id"] = Value::Null;
                    stuck["issue_key"] = Value::Null;
                }
                let own = match member {
                    Some(member) => tenant
                        .get_issue(row.entity_id, member, sight)
                        .await
                        .map_err(internal)?,
                    None => None,
                };
                let Some(fields) = row.data.as_object_mut() else {
                    continue;
                };
                match own {
                    Some(own) => {
                        fields.insert("unread_comments".to_owned(), own.unread_comments.into());
                        fields.insert("unread_mentions".to_owned(), own.unread_mentions.into());
                    }
                    None => {
                        fields.remove("unread_comments");
                        fields.remove("unread_mentions");
                    }
                }
            }
            "wait" if !sees(&row.data["waited_issue_id"]) => {
                if let Some(fields) = row.data.as_object_mut() {
                    fields.insert("waited_issue_id".to_owned(), Value::Null);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// One read of the feed for a reader: the changes the reader may see. A transaction whose last
/// change is hidden puts its cursor on the last change it shows.
pub(crate) fn batch(rows: Vec<ChangeRow>, after: i64) -> FeedBatch {
    let transactions = {
        let mut txids: Vec<i64> = rows.iter().map(|row| row.txid).collect();
        txids.dedup();
        txids.len()
    };
    let position = rows.last().map_or(after, |row| row.txid);
    let mut changes: Vec<FeedChange> = Vec::with_capacity(rows.len());
    let mut shown_in = None;
    let mut rows = rows.into_iter().peekable();
    while let Some(row) = rows.next() {
        let last_of_transaction = rows.peek().is_none_or(|next| next.txid != row.txid);
        if !row.visible {
            if last_of_transaction
                && shown_in == Some(row.txid)
                && let Some(previous) = changes.last_mut()
            {
                previous.cursor = Some(format_cursor(row.txid));
            }
            continue;
        }
        shown_in = Some(row.txid);
        let entity_id = row
            .data
            .get("id")
            .and_then(Value::as_str)
            .map_or_else(|| row.entity_id.to_string(), str::to_owned);
        changes.push(FeedChange {
            change: StreamChange {
                topic: ORG_TOPIC.to_owned(),
                entity_type: row.entity_type,
                entity_id,
                operation: row.operation,
                occurred_at: row.occurred_at.into(),
                data: row.data,
            },
            cursor: last_of_transaction.then(|| format_cursor(row.txid)),
        });
    }
    FeedBatch {
        changes,
        position,
        more: i64::try_from(transactions).unwrap_or(i64::MAX) >= TRANSACTIONS_PER_BATCH,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursors_round_trip_and_reject_other_topics() {
        assert_eq!(parse_cursor(&format_cursor(42)).expect("parses"), 42);
        assert!(parse_cursor("issue:iss_0:4").is_err());
        assert!(parse_cursor("org:-1").is_err());
        assert!(parse_cursor("org:").is_err());
    }
}
