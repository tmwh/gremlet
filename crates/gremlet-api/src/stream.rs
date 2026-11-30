//! `GET /v1/stream`: the organization's change feed as Server-Sent Events
//! (architecture section 11.5).

use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, Method, Uri, header};
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use gremlet_core::id::OrganizationId;
use gremlet_core::principal::Principal;
use gremlet_core::{Error, Result};
use gremlet_ops::Platform;
use gremlet_ops::feed::{
    ORG_TOPIC, StreamHeartbeat, StreamReady, StreamReset, format_cursor, parse_cursor,
};
use gremlet_ops::schema::ORGANIZATION_HEADER;
use tokio::sync::mpsc;
use tokio::time::{Instant, MissedTickBehavior, interval, interval_at};

use crate::problem::problem;
use crate::session::session_token;

/// How often a stream reads the feed when no write on this replica woke it: the
/// latency for writes made on other replicas and for transactions that finished
/// after a long-running one.
const POLL: Duration = Duration::from_secs(1);
const HEARTBEAT: Duration = Duration::from_secs(15);

pub(crate) async fn open(
    State(platform): State<Arc<Platform>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    match start(platform, &headers, &uri).await {
        Ok(response) => response,
        Err(error) => problem(&error),
    }
}

async fn start(platform: Arc<Platform>, headers: &HeaderMap, uri: &Uri) -> Result<Response> {
    let token = session_token(headers, &Method::GET)?;
    let Query(query) = Query::<HashMap<String, String>>::try_from_uri(uri)
        .map_err(|error| Error::invalid_input(error.body_text()))?;
    let org_id: OrganizationId = query
        .get("organization")
        .map(String::as_str)
        .or_else(|| {
            headers
                .get(ORGANIZATION_HEADER)
                .and_then(|value| value.to_str().ok())
        })
        .ok_or_else(|| {
            Error::invalid_input(format!(
                "name the organization with ?organization= or the {ORGANIZATION_HEADER} header"
            ))
        })?
        .parse()
        .map_err(|error| Error::invalid_input(format!("organization: {error}")))?;
    if let Some(topic) = query.get("topics").and_then(|topics| {
        topics
            .split(',')
            .map(str::trim)
            .find(|topic| *topic != ORG_TOPIC)
    }) {
        return Err(Error::invalid_input(format!(
            "there is no topic {topic:?}; the only topic is {ORG_TOPIC}"
        )));
    }
    let last_event_id = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty());
    let cursor = match last_event_id {
        Some(id) => Some(id),
        None => query.get("cursors").and_then(|cursors| {
            cursors
                .split(',')
                .map(str::trim)
                .find(|cursor| cursor.starts_with("org:"))
        }),
    }
    .map(parse_cursor)
    .transpose()?;

    let principal = platform.authenticate(&token, org_id).await?;
    let start = platform.feed_start(&principal, cursor).await?;

    let (events, receiver) = mpsc::channel::<Event>(64);
    tokio::spawn(run(
        platform,
        principal,
        token,
        start.position,
        start.reset,
        events,
    ));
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

fn event(name: &str, data: &impl serde::Serialize) -> Event {
    Event::default()
        .event(name)
        .json_data(data)
        .expect("stream events serialize to JSON")
}

/// Sends the stream until the client goes away, the session ends, or the feed
/// cannot be read; the client reconnects with its last event id.
async fn run(
    platform: Arc<Platform>,
    principal: Principal,
    token: String,
    mut position: i64,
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
        cursors: BTreeMap::from([(ORG_TOPIC.to_owned(), format_cursor(position))]),
    };
    if events
        .send(event("ready", &ready).id(format_cursor(position)))
        .await
        .is_err()
    {
        return;
    }
    let mut notifications = platform.change_notifications();
    let mut poll = interval(POLL);
    poll.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut heartbeat = interval_at(Instant::now() + HEARTBEAT, HEARTBEAT);
    loop {
        loop {
            let batch = match platform.feed(&principal, position).await {
                Ok(batch) => batch,
                Err(error) => {
                    tracing::warn!(%error, "the change stream cannot read the feed");
                    return;
                }
            };
            for change in batch.changes {
                let mut message = event("change", &change.change);
                if let Some(cursor) = change.cursor {
                    message = message.id(cursor);
                }
                if events.send(message).await.is_err() {
                    return;
                }
            }
            position = batch.position;
            if !batch.more {
                break;
            }
        }
        tokio::select! {
            () = events.closed() => return,
            changed = notifications.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            _ = poll.tick() => {}
            _ = heartbeat.tick() => {
                if platform.authenticate(&token, principal.org_id()).await.is_err() {
                    return;
                }
                if events.send(event("heartbeat", &StreamHeartbeat::default())).await.is_err() {
                    return;
                }
            }
        }
    }
}
