use std::io::Write;
use std::time::Duration;

use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use super::{Client, ClientError, human_text, operation};

const MAX_EVENT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Default)]
struct Decoder {
    buffer: Vec<u8>,
    event: String,
    id: Option<String>,
    data: Vec<String>,
    data_bytes: usize,
}

struct Event {
    name: String,
    id: Option<String>,
    data: Value,
}

impl Decoder {
    fn accept(&mut self, chunk: &[u8]) -> Result<Vec<Event>, ClientError> {
        self.buffer.extend_from_slice(chunk);
        let mut events = Vec::new();
        let mut offset = 0;
        while let Some(length) = self.buffer[offset..]
            .iter()
            .position(|b| matches!(b, b'\r' | b'\n'))
        {
            let end = offset + length;
            let cr = self.buffer[end] == b'\r';
            if cr && end + 1 == self.buffer.len() {
                break;
            }
            let line = std::str::from_utf8(&self.buffer[offset..end])
                .map_err(|_| ClientError::protocol("invalid UTF-8 in event stream"))?;
            offset = end
                + if cr && self.buffer.get(end + 1) == Some(&b'\n') {
                    2
                } else {
                    1
                };
            if line.is_empty() {
                if !self.data.is_empty() {
                    let data = serde_json::from_str(&self.data.join("\n"))
                        .map_err(|_| ClientError::protocol("invalid JSON in event stream"))?;
                    events.push(Event {
                        name: if self.event.is_empty() {
                            "message".to_owned()
                        } else {
                            std::mem::take(&mut self.event)
                        },
                        id: self.id.take(),
                        data,
                    });
                    self.data.clear();
                    self.data_bytes = 0;
                } else {
                    self.event.clear();
                    self.id = None;
                }
            } else if !line.starts_with(':') {
                let (field, value) = line.split_once(':').unwrap_or((line, ""));
                let value = value.strip_prefix(' ').unwrap_or(value);
                match field {
                    "event" => self.event = value.to_owned(),
                    "id" if !value.contains('\0') => self.id = Some(value.to_owned()),
                    "data" => {
                        self.data_bytes += value.len() + 1;
                        self.data.push(value.to_owned());
                    }
                    _ => {}
                }
            }
            if self.data_bytes > MAX_EVENT_BYTES {
                return Err(ClientError::protocol("event stream frame is too large"));
            }
        }
        self.buffer.drain(..offset);
        if self.buffer.len() > MAX_EVENT_BYTES {
            return Err(ClientError::protocol("event stream line is too large"));
        }
        Ok(events)
    }
}

struct Progress {
    issue: String,
    cursor: Option<String>,
    sequence: i64,
}

impl Progress {
    fn event(
        &mut self,
        event: Event,
        json_mode: bool,
        stdout: &mut dyn Write,
    ) -> Result<(), ClientError> {
        if event.name == "transcript" {
            let seq = event.data["seq"]
                .as_i64()
                .filter(|seq| *seq > 0)
                .ok_or_else(|| ClientError::protocol("transcript event has no sequence number"))?;
            if seq <= self.sequence {
                return Ok(());
            }
            self.sequence = seq;
        }
        if let Some(id) = &event.id {
            self.cursor = Some(id.clone());
        }
        if json_mode {
            let line = json!({ "event": event.name, "id": event.id, "data": event.data });
            writeln!(stdout, "{line}")
        } else if event.name == "transcript" {
            let kind = event.data["kind"].as_str().unwrap_or("transcript");
            let text = event.data["payload"]["text"]
                .as_str()
                .map_or_else(|| event.data["payload"].to_string(), str::to_owned);
            writeln!(
                stdout,
                "{} {}: {}",
                self.sequence,
                human_text(kind),
                human_text(&text)
            )
        } else {
            return Ok(());
        }
        .and_then(|()| stdout.flush())
        .map_err(|_| ClientError::protocol("cannot write transcript"))
    }

    async fn backfill(
        &mut self,
        client: &Client,
        json_mode: bool,
        stdout: &mut dyn Write,
    ) -> Result<(), ClientError> {
        let transcript = operation("issue.transcript")?;
        loop {
            let page = client
                .call(
                    transcript,
                    Map::from_iter([
                        ("issue".to_owned(), json!(self.issue)),
                        ("after".to_owned(), json!(self.sequence)),
                    ]),
                )
                .await?;
            let items = page["items"]
                .as_array()
                .ok_or_else(|| ClientError::protocol("invalid transcript page"))?;
            let before = self.sequence;
            for item in items {
                let seq = item["seq"].as_i64().ok_or_else(|| {
                    ClientError::protocol("transcript event has no sequence number")
                })?;
                let mut data = item
                    .as_object()
                    .cloned()
                    .ok_or_else(|| ClientError::protocol("invalid transcript event"))?;
                data.insert("topic".to_owned(), json!(format!("issue:{}", self.issue)));
                self.event(
                    Event {
                        name: "transcript".to_owned(),
                        id: Some(format!("issue:{}:{seq}", self.issue)),
                        data: Value::Object(data),
                    },
                    json_mode,
                    stdout,
                )?;
            }
            if page["next_after"].is_null() {
                return Ok(());
            }
            if self.sequence <= before || page["next_after"].as_i64() != Some(self.sequence) {
                return Err(ClientError::protocol(
                    "transcript pagination did not advance",
                ));
            }
        }
    }

    async fn read(
        &mut self,
        client: &Client,
        json_mode: bool,
        stdout: &mut dyn Write,
    ) -> Result<bool, ClientError> {
        let mut url = client
            .origin
            .join("/v1/stream")
            .map_err(|_| ClientError::protocol("invalid stream URL"))?;
        url.query_pairs_mut()
            .append_pair("topics", &format!("issue:{}", self.issue));
        let mut request = client.http.get(url).header("accept", "text/event-stream");
        if let Some(cursor) = &self.cursor {
            request = request.header("last-event-id", cursor);
        }
        let mut response = Client::request(request).await?;
        if !response
            .headers()
            .get("content-type")
            .and_then(|s| s.to_str().ok())
            .is_some_and(|s| s.split(';').next() == Some("text/event-stream"))
        {
            return Err(ClientError::protocol(
                "server did not return an event stream",
            ));
        }
        let mut decoder = Decoder::default();
        let mut received = false;
        loop {
            let next = tokio::time::timeout(Duration::from_secs(45), response.chunk()).await;
            let chunk = match next {
                Ok(Ok(Some(chunk))) => chunk,
                Ok(Ok(None) | Err(_)) | Err(_) => return Ok(received),
            };
            for event in decoder.accept(&chunk)? {
                received = true;
                if event.name == "reset" {
                    self.cursor = None;
                    self.event(event, json_mode, stdout)?;
                    self.backfill(client, json_mode, stdout).await?;
                    return Ok(true);
                }
                self.event(event, json_mode, stdout)?;
            }
        }
    }
}

pub(super) async fn follow<F>(
    mut client: Client,
    connect: impl Fn() -> F,
    key: &str,
    json_mode: bool,
    stdout: &mut dyn Write,
    stop: &CancellationToken,
) -> Result<u8, ClientError>
where
    F: std::future::Future<Output = Result<Client, ClientError>>,
{
    let listen = async {
        let issue = client
            .call(
                operation("issue.get")?,
                Map::from_iter([("issue".to_owned(), json!(key))]),
            )
            .await?;
        let issue = issue["id"]
            .as_str()
            .ok_or_else(|| ClientError::protocol("issue response has no ID"))?;
        let mut progress = Progress {
            issue: issue.to_owned(),
            cursor: None,
            sequence: 0,
        };
        let mut empty_attempts = 0;
        let mut tried_new_credential = false;
        loop {
            match progress.read(&client, json_mode, stdout).await {
                Ok(received) => {
                    tried_new_credential = false;
                    empty_attempts = if received { 0 } else { empty_attempts + 1 };
                }
                Err(error) if error.exit == 3 && !tried_new_credential => {
                    let fresh = connect().await?;
                    if fresh.origin != client.origin || fresh.organization != client.organization {
                        return Err(ClientError::new(
                            3,
                            "the active sign-in changed; run issue follow again",
                        ));
                    }
                    client = fresh;
                    tried_new_credential = true;
                    continue;
                }
                Err(error) if error.reconnect => empty_attempts += 1,
                Err(error) => return Err(error),
            }
            if empty_attempts >= 5 {
                return Err(ClientError::protocol("cannot reconnect to the transcript"));
            }
            tokio::time::sleep(Duration::from_millis(250 << empty_attempts)).await;
        }
    };
    tokio::select! {
        () = stop.cancelled() => Ok(130),
        result = listen => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_fragmented_multiline_frames_and_does_not_reprint_replayed_rows() {
        let mut decoder = Decoder::default();
        assert!(
            decoder
                .accept(b": keepalive\r\nevent: transcript\r")
                .expect("part")
                .is_empty()
        );
        let frames = decoder
            .accept(b"\nid: issue:i:1\r\ndata: {\"seq\":1,\r\ndata: \"kind\":\"message\"}\r\n\r\n")
            .expect("frame");
        assert_eq!(frames.len(), 1);
        let mut progress = Progress {
            issue: "i".to_owned(),
            cursor: None,
            sequence: 0,
        };
        let mut out = Vec::new();
        progress
            .event(frames.into_iter().next().expect("frame"), true, &mut out)
            .expect("print");
        progress
            .event(
                Event {
                    name: "transcript".to_owned(),
                    id: Some("issue:i:1".to_owned()),
                    data: json!({"seq":1}),
                },
                true,
                &mut out,
            )
            .expect("replay");
        assert_eq!(out.iter().filter(|b| **b == b'\n').count(), 1);
        assert_eq!(progress.cursor.as_deref(), Some("issue:i:1"));
    }
}
