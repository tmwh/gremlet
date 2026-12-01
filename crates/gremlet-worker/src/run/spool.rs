//! The spool (section 4.5): an append-only log of one attempt's durable events on disk, kept
//! until the platform acknowledges them. It survives a restart of the worker.
//!
//! An attempt's spool is a directory of segment files. Each segment holds length-delimited
//! protobuf [`Event`]s with consecutive sequence numbers and is named after the first of them.
//! A segment is deleted once the platform has acknowledged its last event. A torn record at the
//! end of the newest segment, left by a crash in the middle of a write, is cut off when the spool
//! is opened.

use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use gremlet_proto::v1::Event;
use prost::Message as _;

/// A segment is closed and a new one started past this size.
const SEGMENT_BYTES: u64 = 4 * 1024 * 1024;
const ACKED_FILE: &str = "acked";

struct Segment {
    last_seq: u64,
    bytes: u64,
    path: PathBuf,
}

pub(crate) struct Spool {
    dir: PathBuf,
    segments: Vec<Segment>,
    writer: Option<File>,
    last_seq: u64,
    acked: u64,
}

impl Spool {
    /// Open the spool in `dir`, creating it, and recover what an earlier process wrote.
    pub(crate) fn open(dir: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let acked = match std::fs::read_to_string(dir.join(ACKED_FILE)) {
            Ok(text) => text.trim().parse().unwrap_or(0),
            Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
            Err(error) => return Err(error),
        };
        let mut paths: Vec<(u64, PathBuf)> = std::fs::read_dir(dir)?
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let first = name.strip_suffix(".seg")?.parse().ok()?;
                Some((first, entry.path()))
            })
            .collect();
        paths.sort();
        let mut segments = Vec::new();
        let mut last_seq = acked;
        for (_, path) in paths {
            let bytes = std::fs::read(&path)?;
            let (events, good) = decode(&bytes);
            if good < bytes.len() {
                tracing::warn!(path = %path.display(), "cut a torn record off the spool");
                OpenOptions::new()
                    .write(true)
                    .open(&path)?
                    .set_len(good as u64)?;
            }
            let Some(last) = events.last() else {
                std::fs::remove_file(&path)?;
                continue;
            };
            last_seq = last_seq.max(last.seq);
            segments.push(Segment {
                last_seq: last.seq,
                bytes: good as u64,
                path,
            });
        }
        let mut spool = Self {
            dir: dir.to_path_buf(),
            segments,
            writer: None,
            last_seq,
            acked,
        };
        spool.drop_acked()?;
        Ok(spool)
    }

    /// The highest sequence number written.
    pub(crate) fn last_seq(&self) -> u64 {
        self.last_seq
    }

    /// The highest sequence number the platform acknowledged.
    pub(crate) fn acked(&self) -> u64 {
        self.acked
    }

    /// Bytes kept on disk for events not yet acknowledged.
    pub(crate) fn bytes(&self) -> u64 {
        self.segments.iter().map(|s| s.bytes).sum()
    }

    /// Append events that continue the sequence, and make them durable before returning.
    pub(crate) fn append(&mut self, events: &[Event]) -> io::Result<()> {
        let Some(first) = events.first() else {
            return Ok(());
        };
        let mut buffer = Vec::new();
        let mut expected = self.last_seq + 1;
        for event in events {
            if event.seq != expected {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("event {} does not follow {}", event.seq, expected - 1),
                ));
            }
            expected += 1;
            event.encode_length_delimited(&mut buffer)?;
        }
        let full = self
            .segments
            .last()
            .is_none_or(|s| s.bytes >= SEGMENT_BYTES);
        if full {
            let path = self.dir.join(format!("{:020}.seg", first.seq));
            self.writer = Some(OpenOptions::new().create(true).append(true).open(&path)?);
            self.segments.push(Segment {
                last_seq: first.seq - 1,
                bytes: 0,
                path,
            });
        } else if self.writer.is_none()
            && let Some(segment) = self.segments.last()
        {
            self.writer = Some(OpenOptions::new().append(true).open(&segment.path)?);
        }
        let (Some(writer), Some(segment)) = (self.writer.as_mut(), self.segments.last_mut()) else {
            return Err(io::Error::other("no open segment"));
        };
        writer.write_all(&buffer)?;
        writer.sync_data()?;
        segment.bytes += buffer.len() as u64;
        segment.last_seq = expected - 1;
        self.last_seq = expected - 1;
        Ok(())
    }

    /// Events after `after`: at most `max_events` of them and about `max_bytes`, and always at
    /// least one when there is one.
    pub(crate) fn read_after(
        &self,
        after: u64,
        max_events: usize,
        max_bytes: usize,
    ) -> io::Result<Vec<Event>> {
        let mut out = Vec::new();
        let mut size = 0;
        for segment in self.segments.iter().filter(|s| s.last_seq > after) {
            let bytes = std::fs::read(&segment.path)?;
            let (events, _) = decode(&bytes);
            for event in events
                .into_iter()
                .filter(|e| e.seq > after && e.seq <= self.last_seq)
            {
                let len = event.encoded_len();
                if !out.is_empty() && (out.len() >= max_events || size + len > max_bytes) {
                    return Ok(out);
                }
                size += len;
                out.push(event);
            }
        }
        Ok(out)
    }

    /// Record the platform's high-water mark and delete what it covers.
    pub(crate) fn ack(&mut self, seq: u64) -> io::Result<()> {
        let seq = seq.min(self.last_seq);
        if seq <= self.acked {
            return Ok(());
        }
        self.acked = seq;
        let temporary = self.dir.join(format!("{ACKED_FILE}.tmp"));
        std::fs::write(&temporary, seq.to_string())?;
        std::fs::rename(&temporary, self.dir.join(ACKED_FILE))?;
        self.drop_acked()
    }

    /// Delete fully acknowledged segments, except the one still being written.
    fn drop_acked(&mut self) -> io::Result<()> {
        while let Some(segment) = self.segments.first() {
            let current = self.segments.len() == 1 && segment.bytes < SEGMENT_BYTES;
            if segment.last_seq > self.acked || current {
                break;
            }
            let segment = self.segments.remove(0);
            if self.segments.is_empty() {
                self.writer = None;
            }
            std::fs::remove_file(&segment.path)?;
        }
        Ok(())
    }
}

/// The complete records at the start of `bytes`, and how many bytes they take.
fn decode(bytes: &[u8]) -> (Vec<Event>, usize) {
    let mut events = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let mut probe = rest;
        let Ok(event) = Event::decode_length_delimited(&mut probe) else {
            break;
        };
        events.push(event);
        rest = probe;
    }
    (events, bytes.len() - rest.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(seq: u64, text: &str) -> Event {
        Event {
            seq,
            agent_id: "lead".into(),
            kind: "message".into(),
            item_id: format!("i{seq}"),
            occurred_at: None,
            payload_json: text.as_bytes().to_vec(),
            backfilled: false,
        }
    }

    fn seqs(events: &[Event]) -> Vec<u64> {
        events.iter().map(|e| e.seq).collect()
    }

    fn segment_count(dir: &Path) -> usize {
        std::fs::read_dir(dir)
            .expect("list")
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".seg"))
            .count()
    }

    #[test]
    fn events_survive_reopening_and_acknowledged_ones_are_not_read_again() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut spool = Spool::open(dir.path()).expect("open");
        spool
            .append(&[event(1, "a"), event(2, "b")])
            .expect("append");
        spool.append(&[event(3, "c")]).expect("append");
        assert!(spool.append(&[event(5, "gap")]).is_err());
        drop(spool);

        let mut spool = Spool::open(dir.path()).expect("reopen");
        assert_eq!(spool.last_seq(), 3);
        assert_eq!(
            seqs(&spool.read_after(1, 10, 1 << 20).expect("read")),
            [2, 3]
        );
        assert_eq!(spool.read_after(0, 2, 1 << 20).expect("read").len(), 2);
        spool.ack(2).expect("ack");
        drop(spool);

        let mut spool = Spool::open(dir.path()).expect("reopen");
        assert_eq!(spool.acked(), 2);
        assert_eq!(
            seqs(&spool.read_after(spool.acked(), 10, 1 << 20).expect("read")),
            [3]
        );
        spool
            .append(&[event(4, "d")])
            .expect("append after reopening");
        assert_eq!(
            seqs(&spool.read_after(2, 10, 1 << 20).expect("read")),
            [3, 4]
        );
    }

    #[test]
    fn a_torn_record_is_cut_off() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut spool = Spool::open(dir.path()).expect("open");
        spool.append(&[event(1, "whole")]).expect("append");
        drop(spool);
        let segment = std::fs::read_dir(dir.path())
            .expect("list")
            .filter_map(Result::ok)
            .find(|e| e.file_name().to_string_lossy().ends_with(".seg"))
            .expect("segment")
            .path();
        let mut torn = Vec::new();
        event(2, "torn")
            .encode_length_delimited(&mut torn)
            .expect("encode");
        torn.truncate(torn.len() - 2);
        OpenOptions::new()
            .append(true)
            .open(&segment)
            .expect("open")
            .write_all(&torn)
            .expect("write");

        let mut spool = Spool::open(dir.path()).expect("reopen");
        assert_eq!(spool.last_seq(), 1);
        spool
            .append(&[event(2, "again")])
            .expect("append after the cut");
        assert_eq!(
            seqs(&spool.read_after(0, 10, 1 << 20).expect("read")),
            [1, 2]
        );
    }

    #[test]
    fn segments_roll_and_acknowledged_ones_are_deleted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut spool = Spool::open(dir.path()).expect("open");
        let big = "x".repeat(1024 * 1024);
        for seq in 1..=10 {
            spool.append(&[event(seq, &big)]).expect("append");
        }
        assert!(segment_count(dir.path()) >= 3, "segments rolled");
        let before = spool.bytes();
        spool.ack(8).expect("ack");
        assert!(spool.bytes() < before);
        assert!(segment_count(dir.path()) < 3);
        assert_eq!(
            seqs(
                &spool
                    .read_after(spool.acked(), 100, usize::MAX)
                    .expect("read")
            ),
            [9, 10]
        );
        spool.append(&[event(11, "more")]).expect("append");
        assert_eq!(spool.last_seq(), 11);
    }
}
