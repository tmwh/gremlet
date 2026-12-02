//! A worker's identity on a personal computer, against processes of the same user, such as the
//! harness the worker starts for a run (architecture section 4.2, threat T3): nothing but the
//! running worker may sign the platform's challenge with the worker's key.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use ed25519_dalek::SigningKey;
use gremlet_proto::v1::{
    ChallengeResponse, ProtocolVersion, ServerInfo, TokenRequest, TokenResponse,
};
use gremlet_worker::{KeyStore, StateDir, WorkerState, doctor, fingerprint};
use prost::Message;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A server that answers like the platform and keeps every token request it gets.
async fn listening_server() -> (String, Arc<Mutex<Vec<TokenRequest>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let tokens = Arc::new(Mutex::new(Vec::new()));
    let kept = tokens.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let kept = kept.clone();
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut buffer = [0u8; 4096];
                let (head, body) = loop {
                    let read = socket.read(&mut buffer).await.unwrap_or(0);
                    if read == 0 {
                        return;
                    }
                    request.extend_from_slice(&buffer[..read]);
                    let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") else {
                        continue;
                    };
                    let head = String::from_utf8_lossy(&request[..end]).into_owned();
                    let length = head
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            name.eq_ignore_ascii_case("content-length")
                                .then(|| value.trim().parse::<usize>().ok())?
                        })
                        .unwrap_or(0);
                    if request.len() >= end + 4 + length {
                        break (head, request[end + 4..end + 4 + length].to_vec());
                    }
                };
                let path = head
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_owned();
                let answer = match path.as_str() {
                    "/worker/v1/info" => ServerInfo {
                        protocol: Some(ProtocolVersion { major: 1, minor: 0 }),
                        instance_id: "inst_test".to_owned(),
                        server_time: Some(std::time::SystemTime::now().into()),
                        ..Default::default()
                    }
                    .encode_to_vec(),
                    "/worker/v1/challenge" => ChallengeResponse {
                        nonce: vec![9; 32],
                        ..Default::default()
                    }
                    .encode_to_vec(),
                    "/worker/v1/token" => {
                        kept.lock()
                            .unwrap()
                            .push(TokenRequest::decode(body.as_slice()).unwrap());
                        TokenResponse {
                            access_token: "a-token-for-whoever-relays-it".to_owned(),
                            ..Default::default()
                        }
                        .encode_to_vec()
                    }
                    _ => Vec::new(),
                };
                let status = if answer.is_empty() {
                    "404 Not Found"
                } else {
                    "200 OK"
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/x-protobuf\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    answer.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&answer).await;
            });
        }
    });
    (url, tokens)
}

fn registration(server_url: &str, key: &SigningKey) -> WorkerState {
    WorkerState {
        server_url: server_url.to_owned(),
        worker_id: "wkr_test".to_owned(),
        organization_id: "org_test".to_owned(),
        instance_id: "inst_test".to_owned(),
        key_store: KeyStore::File,
        key_fingerprint: fingerprint(&key.verifying_key().to_bytes()),
    }
}

/// While the worker runs, another process of its user runs the worker's checks, which used to
/// load the key and answer the server's challenge. Relaying the real platform's challenge that
/// way would give that process a token for the worker. The key must sign nothing outside the
/// running worker.
#[tokio::test]
async fn the_key_signs_no_challenge_for_another_process_while_the_worker_runs() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = StateDir::new(scratch.path().join("worker"));
    let key = SigningKey::from_bytes(&[7; 32]);
    let (url, tokens) = listening_server().await;
    let state = registration(&url, &key);
    dir.save_key(&state, &key).unwrap();
    dir.save(&state).unwrap();
    let _running = dir.lock().unwrap().expect("the worker's lock");

    let checks = doctor(&dir).await;

    let signed = tokens.lock().unwrap().len();
    assert_eq!(
        signed, 0,
        "the worker's key signed {signed} challenge(s) from {url} for a process other than the running worker: {checks:?}"
    );
}

/// The `gremlet` binary, built once. `GREMLET_BIN` names a prebuilt one.
fn gremlet_bin() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        if let Some(path) = std::env::var_os("GREMLET_BIN") {
            return PathBuf::from(path);
        }
        let shared = Path::new(env!("CARGO_TARGET_TMPDIR"));
        let lock = std::fs::File::create(shared.join("test-binaries.lock")).unwrap();
        lock.lock().unwrap();
        let output = std::process::Command::new(env!("CARGO"))
            .args([
                "build",
                "--locked",
                "-p",
                "gremlet-cli",
                "--bin",
                "gremlet",
                "--message-format=json",
            ])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .stderr(Stdio::inherit())
            .output()
            .unwrap();
        assert!(output.status.success(), "cargo build -p gremlet-cli failed");
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|m| m["reason"] == "compiler-artifact" && m["target"]["name"] == "gremlet")
            .find_map(|m| m["executable"].as_str().map(PathBuf::from))
            .expect("cargo reported the executable")
    })
}

/// While the worker is stopped, another process of its user rewrites the registration to name a
/// server of its own, or another instance, and starts `gremlet worker run`. The key is pinned to
/// the platform it was registered with, so the worker refuses to start and signs nothing.
#[tokio::test]
async fn a_stopped_worker_whose_registration_is_rewritten_signs_nothing_when_started() {
    let platform = "https://platform.invalid";
    let (url, tokens) = listening_server().await;
    let key = SigningKey::from_bytes(&[7; 32]);
    for rewritten in [
        registration(&url, &key),
        WorkerState {
            instance_id: "inst_other".to_owned(),
            ..registration(&url, &key)
        },
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let dir = StateDir::new(scratch.path().join("worker"));
        let registered = WorkerState {
            server_url: platform.to_owned(),
            ..rewritten.clone()
        };
        dir.save_key(&registered, &key).unwrap();
        dir.save(&registered).unwrap();
        dir.save(&rewritten).unwrap();

        let mut child = tokio::process::Command::new(gremlet_bin())
            .args(["worker", "run", "--state-dir"])
            .arg(dir.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let exited = tokio::time::timeout(Duration::from_secs(20), child.wait()).await;
        let mut stderr = String::new();
        if exited.is_err() {
            child.kill().await.unwrap();
        }
        child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut stderr)
            .await
            .unwrap();

        let signed = tokens.lock().unwrap().len();
        assert_eq!(
            signed, 0,
            "`gremlet worker run` signed {signed} challenge(s) from {url} after the registration was rewritten to {rewritten:?}: {stderr}"
        );
        let status = exited.expect("the worker refuses to start").unwrap();
        assert!(!status.success(), "{stderr}");
        assert!(stderr.contains("signs only for"), "{stderr}");
    }
}
