//! The injected toolset on the worker's side (sections 3.7, 9.3, and 9.8): one Unix socket per
//! workspace, which only the worker's own OS user can reach. The harness starts
//! `gremlet mcp-shim <socket> --server gremlet` as a stdio MCP server; the shim connects to the
//! socket, says which server it wants in one line, and from then on copies bytes both ways. The
//! worker answers MCP's JSON-RPC itself: worker-local tools here, platform tools as a
//! `ToolCall` to the platform with the workspace's current attempt as the caller.
//!
//! The socket is the identity. No credential is in the workspace: a call is attributed to the run
//! attempt that holds the workspace when the call arrives.
//!
//! The same socket answers git's credential helper, `gremlet git-credential` (section 14.2):
//! the helper asks for `git-credential` and one remote URL, and the worker asks the platform
//! for a short-lived credential for the attempt that holds the workspace. The credential passes
//! through to git and is kept and logged nowhere.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gremlet_core::context::RULE_READ_TOOL;
use gremlet_harness::WorkspaceHandle;
use gremlet_proto::v1::{self, worker_frame};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncBufReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::{Attempt, Inner, Key, TOOLSET_SERVER, lock};

/// How long a platform tool call waits for the platform before the agent is told to try again
/// (section 4.6).
const TOOL_CALL_TIMEOUT: Duration = Duration::from_secs(60);
/// The MCP protocol version answered when the client names none.
const MCP_VERSION: &str = "2025-06-18";
/// What git's credential helper asks for on the socket, instead of an MCP server.
const GIT_CREDENTIAL_SERVER: &str = "git-credential";
/// How long git waits for the platform's credential.
const GIT_CREDENTIAL_TIMEOUT: Duration = Duration::from_secs(30);

/// One workspace's toolset socket and the attempt that currently holds the workspace.
pub(super) struct Workspace {
    id: String,
    handle: WorkspaceHandle,
    socket: PathBuf,
    current: Mutex<Option<Arc<Attempt>>>,
    /// The attempt that last held the workspace, for background commands started after a run.
    last: Mutex<Option<Key>>,
    /// Where that attempt's session starts, as the harness sees it: where a background command
    /// starts. `None` until the session's start is known, and then the workspace root.
    start: Mutex<Option<PathBuf>>,
    stop: CancellationToken,
}

/// Where the toolset socket of workspace `id` is under the worker's root.
pub(crate) fn socket_path(root: &Path, id: &str) -> PathBuf {
    let digest = Sha256::digest(id.as_bytes());
    let name: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    root.join("t").join(format!("{name}.sock"))
}

impl Workspace {
    /// Open the workspace's socket and serve it until [`Workspace::close`].
    pub(super) fn serve(
        inner: Arc<Inner>,
        id: &str,
        handle: WorkspaceHandle,
    ) -> std::io::Result<Arc<Self>> {
        let socket = socket_path(&inner.config.root, id);
        let workspace = Arc::new(Self {
            id: id.to_owned(),
            handle,
            socket,
            current: Mutex::new(None),
            last: Mutex::new(None),
            start: Mutex::new(None),
            stop: CancellationToken::new(),
        });
        listen(inner, workspace.clone())?;
        Ok(workspace)
    }

    pub(super) fn socket(&self) -> &Path {
        &self.socket
    }

    pub(super) fn attach(&self, attempt: Arc<Attempt>) {
        *lock(&self.last) = Some(attempt.key.clone());
        *lock(&self.start) = None;
        *lock(&self.current) = Some(attempt);
    }

    /// The attached attempt's session starts in `dir`.
    pub(super) fn starts_in(&self, dir: PathBuf) {
        *lock(&self.start) = Some(dir);
    }

    pub(super) fn release(&self, key: &Key) {
        let mut current = lock(&self.current);
        if current.as_ref().is_some_and(|a| &a.key == key) {
            *current = None;
        }
    }

    pub(super) fn close(&self) {
        self.stop.cancel();
        let _ = std::fs::remove_file(&self.socket);
    }

    fn current(&self) -> Option<Arc<Attempt>> {
        lock(&self.current).clone()
    }
}

#[cfg(unix)]
fn listen(inner: Arc<Inner>, workspace: Arc<Workspace>) -> std::io::Result<()> {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    use tokio::net::UnixListener;

    let owner = std::fs::metadata(&inner.config.root)?.uid();
    match std::fs::remove_file(&workspace.socket) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(&workspace.socket)?;
    std::fs::set_permissions(&workspace.socket, std::fs::Permissions::from_mode(0o600))?;
    tokio::spawn(async move {
        loop {
            let accepted = tokio::select! {
                () = workspace.stop.cancelled() => return,
                accepted = listener.accept() => accepted,
            };
            let Ok((stream, _)) = accepted else {
                continue;
            };
            let peer = stream.peer_cred().ok().map(|cred| cred.uid());
            if peer != Some(owner) {
                tracing::warn!(?peer, "refused a toolset connection from another user");
                continue;
            }
            tokio::spawn(connection(inner.clone(), workspace.clone(), stream));
        }
    });
    Ok(())
}

#[cfg(not(unix))]
fn listen(_inner: Arc<Inner>, _workspace: Arc<Workspace>) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "the toolset socket needs Unix domain sockets",
    ))
}

#[cfg(unix)]
async fn connection(inner: Arc<Inner>, workspace: Arc<Workspace>, stream: tokio::net::UnixStream) {
    let (read, write) = stream.into_split();
    let writer = Arc::new(tokio::sync::Mutex::new(write));
    let mut lines = BufReader::new(read).lines();
    let Ok(Some(preamble)) = lines.next_line().await else {
        return;
    };
    let server = serde_json::from_str::<Value>(&preamble)
        .ok()
        .and_then(|v| v.get("server").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_default();
    if server == GIT_CREDENTIAL_SERVER {
        let request = lines
            .next_line()
            .await
            .ok()
            .flatten()
            .and_then(|line| serde_json::from_str::<Value>(&line).ok());
        let url = request
            .as_ref()
            .and_then(|request| request.get("url"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let read_only = request
            .as_ref()
            .and_then(|request| request.get("read_only"))
            .and_then(Value::as_bool)
            .unwrap_or_default();
        let reply = match workspace.current() {
            Some(attempt) if !url.is_empty() => {
                inner.git_credential(&attempt, url, read_only).await
            }
            Some(_) => json!({"refused": "git asked for a credential without naming the remote"}),
            None => {
                json!({"refused": "no run is active in this workspace, so git gets no credential"})
            }
        };
        write_line(&writer, &reply).await;
        return;
    }
    if server != TOOLSET_SERVER {
        tracing::warn!(%server, "no MCP server with this key on the toolset socket");
        return;
    }
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(request) = serde_json::from_str::<Value>(&line) else {
            write_line(&writer, &error_reply(&Value::Null, -32700, "parse error")).await;
            continue;
        };
        let inner = inner.clone();
        let workspace = workspace.clone();
        let writer = writer.clone();
        tokio::spawn(async move {
            if let Some(reply) = answer(&inner, &workspace, &request).await {
                write_line(&writer, &reply).await;
            }
        });
    }
}

async fn write_line<W: AsyncWrite + Unpin>(writer: &tokio::sync::Mutex<W>, value: &Value) {
    let mut line = value.to_string();
    line.push('\n');
    let mut writer = writer.lock().await;
    let _ = writer.write_all(line.as_bytes()).await;
    let _ = writer.flush().await;
}

fn error_reply(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn text_result(text: &str, is_error: bool) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

/// The JSON-RPC answer to one request, or nothing for a notification.
async fn answer(inner: &Arc<Inner>, workspace: &Workspace, request: &Value) -> Option<Value> {
    let id = request.get("id").cloned();
    let method = request
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let id = id?;
    let result = match method {
        "initialize" => json!({
            "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or(MCP_VERSION),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": TOOLSET_SERVER, "version": crate::VERSION},
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools": tool_list(workspace)}),
        "tools/call" => call(inner, workspace, &params).await,
        _ => return Some(error_reply(&id, -32601, &format!("no method {method}"))),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

fn tool_list(workspace: &Workspace) -> Vec<Value> {
    let mut tools = super::commands::definitions();
    if let Some(attempt) = workspace.current() {
        if attempt.context.is_some() {
            tools.push(json!({
                "name": RULE_READ_TOOL,
                "description": "Read the full text of a rule from the list of rules to load when relevant, by its key.",
                "inputSchema": {
                    "type": "object",
                    "properties": {"key": {"type": "string", "description": "The rule's key, as the list names it."}},
                    "required": ["key"],
                    "additionalProperties": false,
                },
            }));
        }
        if attempt.web_fetch {
            tools.push(super::web_fetch::definition());
        }
        if !attempt.readable.is_empty() {
            tools.extend(super::repo_read::definitions(&attempt.readable));
        }
        tools.extend(attempt.toolset.iter().map(|name| {
            match attempt
                .tool_definitions
                .iter()
                .find(|tool| &tool.name == name)
            {
                Some(tool) => json!({
                    "name": name,
                    "description": tool.description,
                    "inputSchema": serde_json::from_slice::<Value>(&tool.input_schema_json)
                        .ok()
                        .filter(Value::is_object)
                        .unwrap_or_else(|| json!({"type": "object"})),
                }),
                None => json!({
                    "name": name,
                    "description": format!("Gremlet toolset: {name}"),
                    "inputSchema": {"type": "object", "additionalProperties": true},
                }),
            }
        }));
    }
    tools
}

async fn call(inner: &Arc<Inner>, workspace: &Workspace, params: &Value) -> Value {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let attempt = workspace.current();
    if name == RULE_READ_TOOL {
        let key = arguments
            .get("key")
            .and_then(Value::as_str)
            .unwrap_or_default();
        return match attempt
            .as_ref()
            .and_then(|attempt| attempt.context.as_ref()?.rule_text(key))
        {
            Some(text) => text_result(text, false),
            None => text_result(
                &format!("There is no rule {key:?} to load in this run."),
                true,
            ),
        };
    }
    if super::commands::is_local(name) {
        let starter = attempt
            .as_ref()
            .map(|a| a.key.clone())
            .or_else(|| lock(&workspace.last).clone());
        let start = lock(&workspace.start).clone();
        return inner
            .commands
            .call(
                inner,
                &workspace.id,
                &workspace.handle,
                start,
                starter,
                name,
                &arguments,
            )
            .await;
    }
    let Some(attempt) = attempt else {
        return text_result(
            "No run is active in this workspace, so platform tools are unavailable.",
            true,
        );
    };
    if name == super::web_fetch::TOOL && attempt.web_fetch {
        return inner
            .config
            .web_fetch
            .call(&attempt.key.0, &arguments)
            .await;
    }
    if super::repo_read::TOOLS.contains(&name) && !attempt.readable.is_empty() {
        return super::repo_read::call(inner, &attempt, workspace.socket(), name, &arguments).await;
    }
    if !attempt.toolset.iter().any(|tool| tool == name) {
        return text_result(&format!("There is no tool {name} for this team."), true);
    }
    let agent_id = params
        .pointer("/_meta/agent")
        .and_then(Value::as_str)
        .unwrap_or("lead")
        .to_owned();
    let call = v1::ToolCall {
        run_id: attempt.key.0.clone(),
        attempt: attempt.key.1,
        call_id: uuid::Uuid::now_v7().to_string(),
        agent_id,
        tool: name.to_owned(),
        arguments_json: serde_json::to_vec(&attempt.scrubbed(&arguments)).unwrap_or_default(),
    };
    let (reply, result) = oneshot::channel();
    lock(&attempt.tool_calls).insert(call.call_id.clone(), (call.clone(), reply));
    inner
        .send(worker_frame::Frame::ToolCall(call.clone()))
        .await;
    match tokio::time::timeout(TOOL_CALL_TIMEOUT, result).await {
        Ok(Ok(result)) => {
            let content = serde_json::from_slice::<Value>(&result.content_json)
                .ok()
                .filter(Value::is_array)
                .unwrap_or_else(|| {
                    json!([{"type": "text", "text": String::from_utf8_lossy(&result.content_json)}])
                });
            json!({"content": content, "isError": result.is_error})
        }
        Ok(Err(_)) => text_result(
            "The run ended before the platform answered this call.",
            true,
        ),
        Err(_) => {
            lock(&attempt.tool_calls).remove(&call.call_id);
            text_result(
                "The platform did not answer within a minute; the worker may be offline. Wait a minute and call the tool again.",
                true,
            )
        }
    }
}

impl Inner {
    /// Ask the platform for a credential for `url` on behalf of `attempt`: what the helper
    /// hands to git, or why there is none.
    async fn git_credential(&self, attempt: &Attempt, url: &str, read_only: bool) -> Value {
        let request = v1::GitCredentialRequest {
            request_id: uuid::Uuid::now_v7().to_string(),
            run_id: attempt.key.0.clone(),
            attempt: attempt.key.1,
            url: url.to_owned(),
            read_only,
        };
        let id = request.request_id.clone();
        let (reply, answer) = oneshot::channel();
        lock(&self.state).git_credentials.insert(id.clone(), reply);
        if !self
            .send(worker_frame::Frame::GitCredentialRequest(request))
            .await
        {
            lock(&self.state).git_credentials.remove(&id);
            return json!({"refused": "the worker is not connected to the platform; try again in a minute"});
        }
        let answer = tokio::time::timeout(GIT_CREDENTIAL_TIMEOUT, answer).await;
        lock(&self.state).git_credentials.remove(&id);
        match answer {
            Ok(Ok(credential))
                if credential.refused.is_empty() && !credential.password.is_empty() =>
            {
                attempt.keep_secret("git-credential", &credential.password);
                json!({
                    "username": credential.username,
                    "password": credential.password,
                    "expires_at": credential.expires_at.map(|at| at.seconds),
                })
            }
            Ok(Ok(credential)) if !credential.refused.is_empty() => {
                json!({"refused": credential.refused})
            }
            Ok(Ok(_)) => json!({"refused": "the platform sent no credential"}),
            _ => json!({"refused": "the platform did not answer; try again in a minute"}),
        }
    }

    /// The platform's answer to a credential request, for the helper waiting on it.
    pub(super) fn git_credential_answer(&self, credential: v1::GitCredential) {
        if let Some(reply) = lock(&self.state)
            .git_credentials
            .remove(&credential.request_id)
        {
            let _ = reply.send(credential);
        }
    }
}

/// The `gremlet git-credential <socket> <operation>` command, git's credential helper for a
/// repository the platform brokers (section 14.2). For `get` it reads git's request from
/// standard input, asks the worker over the workspace's socket, and writes the credential, or
/// `quit=1` with the reason on standard error so that git asks nobody else. `store` and
/// `erase` do nothing: the credential is kept nowhere. With `read_only` it asks for a
/// credential that may only fetch.
#[cfg(unix)]
pub fn git_credential_helper(
    socket: &Path,
    operation: &str,
    read_only: bool,
) -> std::io::Result<()> {
    use std::io::{BufRead as _, Write as _};

    if operation != "get" {
        return Ok(());
    }
    let mut fields = std::collections::HashMap::new();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.is_empty() {
            break;
        }
        if let Some((key, value)) = line.split_once('=') {
            fields.insert(key.to_owned(), value.to_owned());
        }
    }
    let field = |key: &str| fields.get(key).map_or("", String::as_str);
    let url = format!(
        "{}://{}/{}",
        field("protocol"),
        field("host"),
        field("path")
    );
    let mut stream = std::os::unix::net::UnixStream::connect(socket)?;
    let request = format!(
        "{}\n{}\n",
        json!({"server": GIT_CREDENTIAL_SERVER}),
        json!({"url": url, "read_only": read_only})
    );
    stream.write_all(request.as_bytes())?;
    let mut line = String::new();
    std::io::BufReader::new(stream).read_line(&mut line)?;
    let reply = serde_json::from_str::<Value>(&line).unwrap_or(Value::Null);
    let text = |key: &str| reply.get(key).and_then(Value::as_str).unwrap_or_default();
    let mut out = std::io::stdout().lock();
    if text("password").is_empty() {
        let reason = match text("refused") {
            "" => "the worker did not answer",
            reason => reason,
        };
        eprintln!("gremlet: no credential for {url}: {reason}");
        return writeln!(out, "quit=1");
    }
    writeln!(out, "username={}", text("username"))?;
    writeln!(out, "password={}", text("password"))?;
    if let Some(expiry) = reply.get("expires_at").and_then(Value::as_i64) {
        writeln!(out, "password_expiry_utc={expiry}")?;
    }
    out.flush()
}

#[cfg(not(unix))]
pub fn git_credential_helper(
    _socket: &Path,
    _operation: &str,
    _read_only: bool,
) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "the toolset socket needs Unix domain sockets",
    ))
}

/// The `gremlet mcp-shim` command: connect to the workspace's toolset socket, ask for
/// `server`, and copy standard input to the socket and the socket to standard output until
/// either side closes.
pub async fn mcp_shim(socket: &Path, server: &str) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let stream = tokio::net::UnixStream::connect(socket).await?;
        let (mut read, mut write) = stream.into_split();
        let preamble = format!("{}\n", json!({"server": server}));
        write.write_all(preamble.as_bytes()).await?;
        let upstream = async {
            let mut stdin = tokio::io::stdin();
            let _ = tokio::io::copy(&mut stdin, &mut write).await;
            let _ = write.shutdown().await;
            std::future::pending::<()>().await;
        };
        let downstream = async {
            let mut stdout = tokio::io::stdout();
            tokio::io::copy(&mut read, &mut stdout).await?;
            stdout.flush().await
        };
        tokio::select! {
            result = downstream => result,
            () = upstream => Ok(()),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (socket, server);
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "the toolset socket needs Unix domain sockets",
        ))
    }
}
