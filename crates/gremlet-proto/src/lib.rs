//! The worker protocol: generated prost types and framing.
//!
//! The specification is the set of .proto files in proto/gremlet/worker/v1
//! (docs/architecture.md section 4); [`v1`] holds the types prost generates
//! from them. The rest of this crate is what both ends of the protocol need to
//! agree on beyond the types: the version, the paths, the content type, the
//! bytes a worker signs, and how to tell which frame a peer sent that this
//! build does not know.

/// Types generated from proto/gremlet/worker/v1.
#[allow(clippy::all, clippy::pedantic, missing_docs)]
pub mod v1 {
    include!(concat!(env!("OUT_DIR"), "/gremlet.worker.v1.rs"));
}

use v1::ProtocolVersion;

/// The protocol version this build speaks. 1.1 adds `CheckpointReady.git_operation` (field 13).
pub const PROTOCOL_VERSION: ProtocolVersion = ProtocolVersion { major: 1, minor: 1 };

/// The content type of the worker protocol's protobuf bodies (bulk blobs are raw bytes).
pub const CONTENT_TYPE: &str = "application/x-protobuf";

/// HTTPS paths of the worker protocol, relative to the instance's origin.
pub mod paths {
    /// POST: start a pairing.
    pub const PAIRINGS: &str = "/worker/v1/pairings";
    /// GET: long-poll a pairing, with the pairing id appended after a slash.
    pub const PAIRING_PREFIX: &str = "/worker/v1/pairings/";
    /// POST: ask for a nonce to sign.
    pub const CHALLENGE: &str = "/worker/v1/challenge";
    /// POST: exchange a signed nonce for an access token.
    pub const TOKEN: &str = "/worker/v1/token";
    /// POST: register with an enrollment token.
    pub const ENROLL: &str = "/worker/v1/enroll";
    /// GET: the platform's protocol version, worker versions, and clock.
    pub const INFO: &str = "/worker/v1/info";
    /// GET with a WebSocket upgrade: the worker's connection.
    pub const CONNECT: &str = "/worker/v1/connect";
    /// The prefix for authenticated bulk transfers by content address.
    pub const BLOB_PREFIX: &str = "/worker/v1/blobs/";
    /// The prefix for a session's manifest and divergence reports, by session id.
    pub const SESSION_PREFIX: &str = "/worker/v1/sessions/";
    /// The prefix for a workspace's checkpoints, by workspace id.
    pub const WORKSPACE_PREFIX: &str = "/worker/v1/workspaces/";
    /// The prefix for a run's reports by run id, such as `{RUN_PREFIX}{run_id}/drive` for the
    /// write-back of its Drives.
    pub const RUN_PREFIX: &str = "/worker/v1/runs/";
}

/// Feature strings exchanged in Hello and Welcome (section 4.3, rule 2).
pub mod features {
    /// The worker reports pausing, resuming, and draining with the
    /// `Availability` frame.
    pub const AVAILABILITY: &str = "availability.v1";
    /// The worker makes workspaces in the `shared` mode: one checkout per project that writing
    /// teams take in turns (section 7.7).
    pub const WORKSPACE_SHARED: &str = "workspace.shared.v1";
    /// The worker makes workspaces in the `existing` mode: a checkout its owner registered,
    /// used as it is (section 7.7).
    pub const WORKSPACE_EXISTING: &str = "workspace.existing.v1";
    /// The worker makes workspaces in the `clone` mode: a clone per issue in a container that
    /// borrows the worker's mirror (section 7.7). A worker that runs containers offers it.
    pub const WORKSPACE_CLONE: &str = "workspace.clone.v1";
    /// The worker fetches a project's repositories into its mirrors ahead of a move, and
    /// acknowledges the command once they are fetched (section 7.7).
    pub const WORKSPACE_PREFETCH: &str = "workspace.prefetch.v1";
    /// The worker runs attempts in containers (section 7.3): a shared worker needs it.
    pub const RUNTIME_CONTAINER: &str = "runtime.container.v1";
    /// The worker opens a shell in a workspace for a workspace terminal (section 7.8).
    pub const TERMINAL: &str = "terminal.v1";
}

/// Domain separation for the authentication signature (section 4.2).
pub const AUTH_CONTEXT: &[u8] = b"gremlet-worker-auth-v1";

/// The bytes a worker signs to authenticate:
/// `"gremlet-worker-auth-v1" || instance_id || nonce`.
pub fn auth_message(instance_id: &str, nonce: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(AUTH_CONTEXT.len() + instance_id.len() + nonce.len());
    message.extend_from_slice(AUTH_CONTEXT);
    message.extend_from_slice(instance_id.as_bytes());
    message.extend_from_slice(nonce);
    message
}

/// The version to speak with a peer (section 4.3, rule 1): the same major and
/// the lower minor, when the minors are at most one apart. `None` means the
/// peer must upgrade.
pub fn negotiate(ours: ProtocolVersion, theirs: ProtocolVersion) -> Option<ProtocolVersion> {
    if ours.major != theirs.major || ours.minor.abs_diff(theirs.minor) > 1 {
        return None;
    }
    Some(ProtocolVersion {
        major: ours.major,
        minor: ours.minor.min(theirs.minor),
    })
}

/// Which frame case a decoded envelope dropped because this build does not
/// know it: the number of the first top-level field in `encoded` that is not
/// in `known`. Prost skips unknown fields, so an envelope whose `frame` is
/// `None` after decoding was either empty or carried a newer case; this tells
/// the two apart for the `Unsupported` answer.
pub fn unknown_field(mut encoded: &[u8], known: &[u32]) -> Option<u32> {
    use prost::encoding::{DecodeContext, decode_key, skip_field};
    while !encoded.is_empty() {
        let (field, wire_type) = decode_key(&mut encoded).ok()?;
        if !known.contains(&field) {
            return Some(field);
        }
        skip_field(wire_type, field, &mut encoded, DecodeContext::default()).ok()?;
    }
    None
}

/// The field numbers of [`v1::WorkerFrame`] that this build knows.
pub const WORKER_FRAME_FIELDS: &[u32] =
    &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17];

/// The field numbers of [`v1::PlatformFrame`] that this build knows.
pub const PLATFORM_FRAME_FIELDS: &[u32] = &[
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19,
];

/// A git credential prints without its password.
impl std::fmt::Debug for v1::GitCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitCredential")
            .field("request_id", &self.request_id)
            .field("username", &self.username)
            .field("password", &"..")
            .field("expires_at", &self.expires_at)
            .field("refused", &self.refused)
            .finish()
    }
}

impl v1::worker_frame::Frame {
    /// The frame's name in the .proto files, for logs and `Unsupported`.
    pub fn kind(&self) -> &'static str {
        use v1::worker_frame::Frame;
        match self {
            Frame::Hello(_) => "Hello",
            Frame::Heartbeat(_) => "Heartbeat",
            Frame::RunStatus(_) => "RunStatus",
            Frame::EventBatch(_) => "EventBatch",
            Frame::DeltaBatch(_) => "DeltaBatch",
            Frame::ToolCall(_) => "ToolCall",
            Frame::PermissionRequest(_) => "PermissionRequest",
            Frame::SessionManifest(_) => "SessionManifest",
            Frame::CheckpointReady(_) => "CheckpointReady",
            Frame::Signal(_) => "Signal",
            Frame::Inventory(_) => "Inventory",
            Frame::CommandAck(_) => "CommandAck",
            Frame::TerminalOutput(_) => "TerminalOutput",
            Frame::Unsupported(_) => "Unsupported",
            Frame::Close(_) => "Close",
            Frame::Availability(_) => "Availability",
            Frame::GitCredentialRequest(_) => "GitCredentialRequest",
        }
    }
}

impl v1::platform_frame::Frame {
    /// The frame's name in the .proto files, for logs and `Unsupported`.
    pub fn kind(&self) -> &'static str {
        use v1::platform_frame::Frame;
        match self {
            Frame::Welcome(_) => "Welcome",
            Frame::Assign(_) => "Assign",
            Frame::Deliver(_) => "Deliver",
            Frame::Cancel(_) => "Cancel",
            Frame::PermissionDecision(_) => "PermissionDecision",
            Frame::ToolResult(_) => "ToolResult",
            Frame::WorkspaceCommand(_) => "WorkspaceCommand",
            Frame::TerminalOpen(_) => "TerminalOpen",
            Frame::TerminalInput(_) => "TerminalInput",
            Frame::TerminalResize(_) => "TerminalResize",
            Frame::TerminalClose(_) => "TerminalClose",
            Frame::Ack(_) => "Ack",
            Frame::Drain(_) => "Drain",
            Frame::TokenRefresh(_) => "TokenRefresh",
            Frame::TerminalOutput(_) => "TerminalOutput",
            Frame::Unsupported(_) => "Unsupported",
            Frame::Close(_) => "Close",
            Frame::GitCredential(_) => "GitCredential",
        }
    }
}

impl From<v1::worker_frame::Frame> for v1::WorkerFrame {
    fn from(frame: v1::worker_frame::Frame) -> Self {
        Self { frame: Some(frame) }
    }
}

impl From<v1::platform_frame::Frame> for v1::PlatformFrame {
    fn from(frame: v1::platform_frame::Frame) -> Self {
        Self {
            command_id: String::new(),
            frame: Some(frame),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prost::Message;
    use v1::{Heartbeat, WorkerFrame, worker_frame::Frame};

    fn version(major: u32, minor: u32) -> ProtocolVersion {
        ProtocolVersion { major, minor }
    }

    #[test]
    fn negotiation_takes_the_lower_minor_within_one() {
        assert_eq!(negotiate(version(1, 4), version(1, 5)), Some(version(1, 4)));
        assert_eq!(negotiate(version(1, 4), version(1, 3)), Some(version(1, 3)));
        assert_eq!(negotiate(version(1, 4), version(1, 4)), Some(version(1, 4)));
        assert_eq!(negotiate(version(1, 4), version(1, 6)), None);
        assert_eq!(negotiate(version(1, 4), version(1, 2)), None);
        assert_eq!(negotiate(version(1, 0), version(2, 0)), None);
    }

    #[test]
    fn an_unknown_frame_case_is_named_by_its_field_number() {
        let known = WorkerFrame::from(Frame::Heartbeat(Heartbeat::default())).encode_to_vec();
        assert_eq!(unknown_field(&known, WORKER_FRAME_FIELDS), None);

        let mut newer = Vec::new();
        prost::encoding::bytes::encode(99, &vec![1u8, 2, 3], &mut newer);
        let decoded = WorkerFrame::decode(newer.as_slice()).expect("unknown fields are skipped");
        assert!(decoded.frame.is_none());
        assert_eq!(unknown_field(&newer, WORKER_FRAME_FIELDS), Some(99));
    }

    #[test]
    fn the_signed_message_binds_the_instance() {
        let message = auth_message("instance", &[7, 8]);
        assert_eq!(message, b"gremlet-worker-auth-v1instance\x07\x08");
    }
}
