//! `GET /v1/stream`: the organization's change feed and issues' transcripts as
//! Server-Sent Events (architecture section 11.5).

use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::{Extensions, HeaderMap, HeaderValue, Method, Uri, header};
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use gremlet_core::id::{IssueId, OrganizationId};
use gremlet_core::model::Via;
use gremlet_core::principal::Principal;
use gremlet_core::{Error, Result};
use gremlet_ops::credentials::{self, Audience};
use gremlet_ops::feed::{
    ORG_TOPIC, StreamDelta, StreamHeartbeat, StreamReady, StreamReset, StreamTranscript,
    format_cursor, format_issue_cursor, issue_topic, parse_cursor, parse_issue_cursor,
};
use gremlet_ops::schema::ORGANIZATION_HEADER;
use gremlet_ops::{Platform, TranscriptPage};
use serde_json::json;
use tokio::sync::{broadcast, mpsc};
use tokio::time::{Instant, MissedTickBehavior, interval, interval_at};

use crate::problem::problem;
use crate::session::{authenticate, session_token};

/// How often a stream reads the feed when no write on this replica woke it: the
/// latency for writes made on other replicas and for transactions that finished
/// after a long-running one.
const POLL: Duration = Duration::from_secs(1);
const HEARTBEAT: Duration = Duration::from_secs(15);
/// The most issue topics one stream carries.
const MAX_ISSUE_TOPICS: usize = 20;
/// How many transcript events one read returns.
const TRANSCRIPT_PAGE: u32 = 500;

pub(crate) async fn open(
    State(platform): State<Arc<Platform>>,
    headers: HeaderMap,
    extensions: Extensions,
    uri: Uri,
) -> Response {
    match start(platform, &headers, &extensions, &uri).await {
        Ok(response) => response,
        Err(error) => problem(&error),
    }
}

/// Where each topic of a stream stands.
struct Topics {
    /// The change feed's position, when the stream carries `org`.
    org: Option<i64>,
    /// Each issue topic and the sequence number of the last event sent.
    issues: Vec<(IssueId, i64)>,
}

impl Topics {
    /// Every topic's cursor in one `id`, so that `Last-Event-ID` resumes them all.
    fn id(&self) -> String {
        self.org
            .map(format_cursor)
            .into_iter()
            .chain(
                self.issues
                    .iter()
                    .map(|(issue_id, seq)| format_issue_cursor(*issue_id, *seq)),
            )
            .collect::<Vec<_>>()
            .join(",")
    }

    fn cursors(&self) -> BTreeMap<String, String> {
        self.org
            .map(|position| (ORG_TOPIC.to_owned(), format_cursor(position)))
            .into_iter()
            .chain(self.issues.iter().map(|(issue_id, seq)| {
                (issue_topic(*issue_id), format_issue_cursor(*issue_id, *seq))
            }))
            .collect()
    }
}

async fn start(
    platform: Arc<Platform>,
    headers: &HeaderMap,
    extensions: &Extensions,
    uri: &Uri,
) -> Result<Response> {
    let token = session_token(headers, &Method::GET)?;
    let Query(query) = Query::<HashMap<String, String>>::try_from_uri(uri)
        .map_err(|error| Error::invalid_input(error.body_text()))?;
    let org_id: Option<OrganizationId> = query
        .get("organization")
        .map(String::as_str)
        .or_else(|| {
            headers
                .get(ORGANIZATION_HEADER)
                .and_then(|value| value.to_str().ok())
        })
        .map(|org| {
            org.parse()
                .map_err(|error| Error::invalid_input(format!("organization: {error}")))
        })
        .transpose()?;
    if org_id.is_none() && !credentials::is_token(&token) {
        return Err(Error::invalid_input(format!(
            "name the organization with ?organization= or the {ORGANIZATION_HEADER} header"
        )));
    }
    let mut org = false;
    let mut issues: Vec<IssueId> = Vec::new();
    for topic in query
        .get("topics")
        .map_or(ORG_TOPIC, String::as_str)
        .split(',')
        .map(str::trim)
        .filter(|topic| !topic.is_empty())
    {
        if topic == ORG_TOPIC {
            org = true;
        } else if let Some(issue) = topic.strip_prefix("issue:") {
            let issue_id = issue.parse().map_err(|_| {
                Error::invalid_input(format!(
                    "{topic:?} is not a topic: an issue topic names the issue by its id, issue:iss_…"
                ))
            })?;
            if !issues.contains(&issue_id) {
                issues.push(issue_id);
            }
        } else {
            return Err(Error::invalid_input(format!(
                "there is no topic {topic:?}; the topics are {ORG_TOPIC} and issue:<id>"
            )));
        }
    }
    if issues.len() > MAX_ISSUE_TOPICS {
        return Err(Error::invalid_input(format!(
            "a stream carries at most {MAX_ISSUE_TOPICS} issue topics"
        )));
    }
    let last_event_id = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty());
    let mut org_cursor = None;
    let mut issue_cursors = HashMap::new();
    for cursor in last_event_id
        .or_else(|| query.get("cursors").map(String::as_str))
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|cursor| !cursor.is_empty())
    {
        if cursor.starts_with("issue:") {
            let (issue_id, seq) = parse_issue_cursor(cursor)?;
            issue_cursors.insert(issue_id, seq);
        } else {
            org_cursor = Some(parse_cursor(cursor)?);
        }
    }

    let caller = authenticate(
        &platform,
        headers,
        extensions,
        &token,
        org_id,
        Audience::Api,
    )
    .await?;
    if !caller.grant.reads() {
        return Err(Error::forbidden(
            "the stream carries what you read: this token's scopes include neither read nor issues",
        ));
    }
    let principal = caller.principal;
    let mut topics = Topics {
        org: None,
        issues: Vec::with_capacity(issues.len()),
    };
    let mut reset = false;
    if org {
        let start = platform.feed_start(&principal, org_cursor).await?;
        topics.org = Some(start.position);
        reset = start.reset;
    }
    for issue_id in issues {
        let after = issue_cursors.get(&issue_id).copied().unwrap_or(0);
        transcript(&platform, &principal, issue_id, after, 1).await?;
        topics.issues.push((issue_id, after));
    }

    let (events, receiver) = mpsc::channel::<Event>(64);
    tokio::spawn(run(platform, principal, token, topics, reset, events));
    let stream = futures_util::stream::unfold(receiver, |mut receiver| async move {
        receiver
            .recv()
            .await
            .map(|event| (Ok::<_, Infallible>(event), receiver))
    });
    let mut response = Sse::new(stream).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    Ok(response)
}

/// A page of an issue's transcript, read as the member: an issue they may not see does not
/// exist.
async fn transcript(
    platform: &Platform,
    principal: &Principal,
    issue_id: IssueId,
    after: i64,
    limit: u32,
) -> Result<TranscriptPage> {
    let page = platform
        .call(
            principal.clone(),
            Via::Api,
            "issue.transcript",
            json!({ "issue": issue_id.to_string(), "after": after, "limit": limit }),
        )
        .await?;
    serde_json::from_value(page).map_err(|error| Error::internal(error.to_string()))
}

fn event(name: &str, data: &impl serde::Serialize) -> Event {
    Event::default()
        .event(name)
        .json_data(data)
        .expect("stream events serialize to JSON")
}

/// Sends what an issue topic has after its cursor. Returns false when the stream must end.
async fn send_transcript(
    platform: &Platform,
    principal: &Principal,
    topics: &mut Topics,
    index: usize,
    events: &mpsc::Sender<Event>,
) -> bool {
    loop {
        let (issue_id, after) = topics.issues[index];
        let page = match transcript(platform, principal, issue_id, after, TRANSCRIPT_PAGE).await {
            Ok(page) => page,
            Err(error) => {
                tracing::warn!(%error, "the stream cannot read an issue's transcript");
                return false;
            }
        };
        for item in page.items {
            topics.issues[index].1 = item.seq;
            let data = StreamTranscript {
                topic: issue_topic(issue_id),
                event: item,
            };
            if events
                .send(event("transcript", &data).id(topics.id()))
                .await
                .is_err()
            {
                return false;
            }
        }
        if page.next_after.is_none() {
            return true;
        }
    }
}

/// Sends the stream until the client goes away, the session ends, the member's role or
/// membership changes (checked at each heartbeat), or a topic cannot be read; the client
/// reconnects with its last event id, and with its new role.
async fn run(
    platform: Arc<Platform>,
    principal: Principal,
    token: String,
    mut topics: Topics,
    reset: bool,
    events: mpsc::Sender<Event>,
) {
    if reset
        && events
            .send(event(
                "reset",
                &StreamReset {
                    topic: ORG_TOPIC.to_owned(),
                },
            ))
            .await
            .is_err()
    {
        return;
    }
    let ready = StreamReady {
        cursors: topics.cursors(),
    };
    if events
        .send(event("ready", &ready).id(topics.id()))
        .await
        .is_err()
    {
        return;
    }
    let runs = platform.runs();
    let mut live = runs.live();
    for index in 0..topics.issues.len() {
        if !send_transcript(&platform, &principal, &mut topics, index, &events).await {
            return;
        }
        let issue_id = topics.issues[index].0;
        for item in runs.live_items(principal.org_id(), issue_id) {
            let snapshot = StreamDelta {
                topic: issue_topic(issue_id),
                run_id: item.run_id,
                agent: item.agent,
                item_id: item.item_id,
                kind: item.kind,
                text: item.text,
            };
            if events.send(event("snapshot", &snapshot)).await.is_err() {
                return;
            }
        }
    }
    let mut notifications = platform.change_notifications();
    let mut transcripts = runs.transcript_notifications();
    let mut poll = interval(POLL);
    poll.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut heartbeat = interval_at(Instant::now() + HEARTBEAT, HEARTBEAT);
    loop {
        // The feed is read before the transcripts and sent after them. Each read sees every
        // transaction committed before it began, so a change sent here never precedes the
        // transcript events its transaction stored, such as a run's end and its `run.ended`.
        let mut changes = Vec::new();
        let mut position = topics.org;
        while let Some(after) = position {
            let batch = match platform.feed(&principal, after).await {
                Ok(batch) => batch,
                Err(error) => {
                    tracing::warn!(%error, "the change stream cannot read the feed");
                    return;
                }
            };
            changes.extend(batch.changes);
            position = Some(batch.position);
            if !batch.more {
                break;
            }
        }
        for index in 0..topics.issues.len() {
            if !send_transcript(&platform, &principal, &mut topics, index, &events).await {
                return;
            }
        }
        for change in changes {
            let mut message = event("change", &change.change);
            if let Some(cursor) = change.cursor {
                message = message.id(cursor);
            }
            if events.send(message).await.is_err() {
                return;
            }
        }
        topics.org = position;
        loop {
            tokio::select! {
                () = events.closed() => return,
                changed = notifications.changed() => {
                    if changed.is_err() {
                        return;
                    }
                }
                changed = transcripts.changed() => {
                    if changed.is_err() {
                        return;
                    }
                }
                delta = live.recv(), if !topics.issues.is_empty() => {
                    match delta {
                        Ok(delta) => {
                            if delta.org_id != principal.org_id()
                                || !topics.issues.iter().any(|(issue_id, _)| *issue_id == delta.issue_id)
                            {
                                continue;
                            }
                            let data = StreamDelta {
                                topic: issue_topic(delta.issue_id),
                                run_id: delta.run_id,
                                agent: delta.agent,
                                item_id: delta.item_id,
                                kind: delta.kind,
                                text: delta.text,
                            };
                            if events.send(event("delta", &data)).await.is_err() {
                                return;
                            }
                            continue;
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => return,
                    }
                }
                _ = poll.tick() => {}
                _ = heartbeat.tick() => {
                    if !platform
                        .authenticate(&token, Some(principal.org_id()), Audience::Api)
                        .await
                        .is_ok_and(|caller| caller.principal == principal)
                    {
                        return;
                    }
                    if events.send(event("heartbeat", &StreamHeartbeat::default())).await.is_err() {
                        return;
                    }
                }
            }
            break;
        }
    }
}
