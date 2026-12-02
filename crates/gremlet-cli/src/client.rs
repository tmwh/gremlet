mod auth;
mod stream;

use std::collections::BTreeMap;
use std::io::{self, Read as _, Write};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use clap::{Arg, ArgAction, ArgMatches, Command};
use reqwest::{Method, RequestBuilder, Response, StatusCode, header};
use rustls_platform_verifier::BuilderVerifierExt as _;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;
use url::{Host, Url};
use zeroize::Zeroizing;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Operation {
    operation: String,
    method: String,
    path: String,
    summary: String,
    description: String,
    input_schema: Value,
}

static OPERATIONS: LazyLock<Vec<Operation>> = LazyLock::new(|| {
    serde_json::from_slice(include_bytes!(concat!(env!("OUT_DIR"), "/cli.json")))
        .expect("validated CLI catalogue")
});

const DELIVERY: [&str; 3] = ["steer", "interrupt", "queue"];

pub struct Credential {
    instance: String,
    organization: String,
    token: Zeroizing<String>,
}

impl Credential {
    pub fn new(instance: String, organization: String, token: String) -> Self {
        Self {
            instance,
            organization,
            token: Zeroizing::new(token),
        }
    }
}

pub trait CredentialSource {
    fn credential(
        &self,
        instance: Option<&str>,
        organization: Option<&str>,
    ) -> Result<Option<Credential>, ClientError>;
}

pub struct NoCredentials;

impl CredentialSource for NoCredentials {
    fn credential(
        &self,
        _: Option<&str>,
        _: Option<&str>,
    ) -> Result<Option<Credential>, ClientError> {
        Ok(None)
    }
}

pub struct ClientError {
    exit: u8,
    detail: String,
    problem: Option<Value>,
    retry_after: Option<String>,
    reconnect: bool,
}

impl std::fmt::Debug for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientError")
            .field("exit", &self.exit)
            .finish_non_exhaustive()
    }
}

impl ClientError {
    pub fn new(exit: u8, detail: impl Into<String>) -> Self {
        Self {
            exit,
            detail: detail.into(),
            problem: None,
            retry_after: None,
            reconnect: false,
        }
    }

    fn usage(detail: impl Into<String>) -> Self {
        Self::new(2, detail)
    }

    fn protocol(detail: impl Into<String>) -> Self {
        Self::new(1, detail)
    }

    fn transport(error: reqwest::Error) -> Self {
        let mut error = Self::protocol(error.without_url().to_string());
        error.reconnect = true;
        error
    }

    fn output(&self, json_mode: bool, stderr: &mut dyn Write) {
        if json_mode {
            let mut value = self.problem.clone().unwrap_or_else(|| {
                json!({ "title": "Client error", "detail": self.detail, "exit_code": self.exit })
            });
            if let Some(retry_after) = &self.retry_after {
                value["retry_after"] = json!(retry_after);
            }
            let _ = writeln!(stderr, "{value}");
        } else {
            let _ = writeln!(stderr, "gremlet: {}", human_text(&self.detail));
            if let Some(retry_after) = &self.retry_after {
                let _ = writeln!(stderr, "Retry-After: {}", human_text(retry_after));
            }
        }
    }
}

fn command_name(name: &str) -> String {
    name.replace('_', "-")
}

fn operation_parts(op: &Operation) -> (String, String) {
    let (resource, action) = op.operation.split_once('.').expect("resource.action");
    (command_name(resource), command_name(action))
}

fn command_operation(group: &str, action: &str) -> Option<&'static Operation> {
    OPERATIONS.iter().find(|op| {
        let (resource, verb) = operation_parts(op);
        resource == group && verb == action
    })
}

pub fn handles(root: &ArgMatches) -> bool {
    root.subcommand().is_some_and(|(group, inner)| {
        matches!(group, "login" | "logout")
            || inner.subcommand().is_some_and(|(action, _)| {
                command_operation(group, action).is_some()
                    || group == "issue" && (action == "follow" || DELIVERY.contains(&action))
            })
    })
}

fn operation(name: &str) -> Result<&'static Operation, ClientError> {
    OPERATIONS
        .iter()
        .find(|op| op.operation == name)
        .ok_or_else(|| ClientError::protocol(format!("the CLI catalogue lacks {name}")))
}

fn fields(op: &Operation) -> impl Iterator<Item = (&String, &Value)> {
    op.input_schema["properties"]
        .as_object()
        .into_iter()
        .flatten()
}

fn private(name: &str, schema: &Value) -> bool {
    schema["writeOnly"] == true
        || schema["format"] == "password"
        || name
            .split('_')
            .any(|word| matches!(word, "password" | "passphrase"))
        || name.ends_with("_token")
        || name.ends_with("_secret")
        || name.ends_with("api_key")
        || name.ends_with("private_key")
        || matches!(name, "token" | "secret")
}

fn common(cmd: Command) -> Command {
    context(cmd)
        .arg(
            Arg::new("token-file")
                .long("token-file")
                .value_name("FILE")
                .help("Read a personal access token from a private file"),
        )
        .arg(
            Arg::new("json")
                .long("json")
                .action(ArgAction::SetTrue)
                .help("Write JSON to stdout"),
        )
}

fn context(cmd: Command) -> Command {
    cmd.arg(
        Arg::new("instance")
            .long("instance")
            .value_name("ORIGIN")
            .help("Select the instance"),
    )
    .arg(
        Arg::new("org")
            .long("org")
            .value_name("ORG")
            .help("Select the organization"),
    )
}

fn field_id(name: &str) -> String {
    format!("field:{name}")
}

fn generated(op: &Operation, action: String) -> Command {
    let mut cmd = common(
        Command::new(action)
            .about(op.summary.clone())
            .long_about(op.description.clone()),
    );
    let mut input = Arg::new("input")
        .long("input")
        .value_name("@FILE|-")
        .help("Read the whole input object from a file or stdin");
    for (name, schema) in fields(op) {
        let id = field_id(name);
        let mut flag = command_name(name);
        let sensitive = private(name, schema);
        if sensitive {
            flag.push_str("-file");
        }
        assert!(
            !matches!(
                flag.as_str(),
                "help" | "input" | "instance" | "org" | "json" | "token-file"
            ),
            "reserved CLI flag --{flag} in {}",
            op.operation
        );
        let arg = Arg::new(id.clone())
            .long(flag)
            .value_name(if sensitive { "FILE" } else { "VALUE" })
            .action(if schema_type(schema) == "array" && !sensitive {
                ArgAction::Append
            } else {
                ArgAction::Set
            })
            .help(
                schema["description"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            );
        cmd = cmd.arg(arg);
        input = input.conflicts_with(id);
    }
    cmd.arg(input)
}

pub fn commands(mut root: Command) -> Command {
    let mut groups: BTreeMap<String, Vec<Command>> = BTreeMap::new();
    for op in OPERATIONS.iter() {
        let (group, action) = operation_parts(op);
        groups.entry(group).or_default().push(generated(op, action));
    }
    let issue = groups.entry("issue".to_owned()).or_default();
    issue.push(
        common(Command::new("follow").about("Follow an issue transcript"))
            .arg(Arg::new("key").value_name("ISSUE").required(true)),
    );
    for mode in DELIVERY {
        issue.push(
            common(Command::new(mode).about(format!("Send a message with {mode} delivery")))
                .arg(Arg::new("key").value_name("ISSUE").required(true))
                .arg(Arg::new("body").long("body").required(true))
                .arg(
                    Arg::new("client-key")
                        .long("client-key")
                        .help("Reuse this key when retrying a send"),
                ),
        );
    }
    for (name, actions) in groups {
        let mut names = std::collections::BTreeSet::new();
        for action in &actions {
            assert!(
                names.insert(action.get_name()),
                "duplicate CLI command {name} {}",
                action.get_name()
            );
        }
        if let Some(old) = root.find_subcommand(&name) {
            assert_eq!(
                name, "worker",
                "generated CLI group shadows a local command"
            );
            for action in &actions {
                assert!(
                    old.find_subcommand(action.get_name()).is_none(),
                    "generated CLI command shadows {name} {}",
                    action.get_name()
                );
            }
            root = root.mut_subcommand(name, |cmd| cmd.subcommands(actions));
        } else {
            root = root.subcommand(
                Command::new(name)
                    .subcommand_required(true)
                    .subcommands(actions),
            );
        }
    }
    auth::commands(root)
}

fn schema_type(schema: &Value) -> &str {
    schema["type"]
        .as_str()
        .or_else(|| {
            schema["type"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .find(|kind| *kind != "null")
        })
        .unwrap_or_else(|| {
            if schema["enum"]
                .as_array()
                .is_some_and(|v| v.iter().all(Value::is_string))
                || ["anyOf", "oneOf"].iter().any(|key| {
                    schema[key].as_array().is_some_and(|values| {
                        values
                            .iter()
                            .any(|value| value["type"] == "string" || value["const"].is_string())
                            && values.iter().all(|value| {
                                matches!(value["type"].as_str(), Some("null" | "string"))
                                    || value["const"].is_string()
                            })
                    })
                })
            {
                "string"
            } else {
                "json"
            }
        })
}

fn value(text: &str, schema: &Value) -> Result<Value, ClientError> {
    let kind = schema_type(schema);
    if kind == "string" {
        return Ok(json!(text));
    }
    let parsed: Value =
        serde_json::from_str(text).map_err(|_| ClientError::usage("provide a valid JSON value"))?;
    let valid = match kind {
        "integer" => parsed.is_i64() || parsed.is_u64(),
        "number" => parsed.is_number(),
        "boolean" => parsed.is_boolean(),
        "object" => parsed.is_object(),
        "array" => parsed.is_array(),
        _ => true,
    };
    if !valid {
        return Err(ClientError::usage(format!("expected a {kind} value")));
    }
    Ok(parsed)
}

fn arguments(op: &Operation, matches: &ArgMatches) -> Result<Map<String, Value>, ClientError> {
    let mut args = Map::new();
    if let Some(input) = matches.get_one::<String>("input") {
        let bytes = if input == "-" {
            let mut bytes = Vec::new();
            io::stdin()
                .read_to_end(&mut bytes)
                .map_err(|_| ClientError::usage("cannot read stdin"))?;
            bytes
        } else {
            let path = input
                .strip_prefix('@')
                .ok_or_else(|| ClientError::usage("use --input @FILE or --input -"))?;
            std::fs::read(path).map_err(|_| ClientError::usage("cannot read the input file"))?
        };
        args = serde_json::from_slice(&bytes)
            .map_err(|_| ClientError::usage("input must be a JSON object"))?;
    } else {
        for (name, schema) in fields(op) {
            let Some(raw) = matches.get_many::<String>(&field_id(name)) else {
                continue;
            };
            let value = if private(name, schema) {
                let file = raw.into_iter().next().expect("clap value");
                let secret = std::fs::read_to_string(file)
                    .map_err(|_| ClientError::usage("cannot read the secret file"))?;
                json!(secret.trim_end_matches(['\r', '\n']))
            } else if schema_type(schema) == "array" {
                Value::Array(
                    raw.map(|text| value(text, &schema["items"]))
                        .collect::<Result<Vec<_>, _>>()?,
                )
            } else {
                value(raw.into_iter().next().expect("clap value"), schema)?
            };
            args.insert(name.clone(), value);
        }
    }
    for name in op.input_schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if !args.contains_key(name) {
            return Err(ClientError::usage(format!("missing {name}")));
        }
    }
    Ok(args)
}

struct Client {
    origin: Url,
    organization: String,
    http: reqwest::Client,
}

impl Client {
    fn new(credential: Credential) -> Result<Self, ClientError> {
        let origin = instance_origin(&credential.instance)?;
        let mut headers = header::HeaderMap::new();
        let mut authorization =
            header::HeaderValue::from_str(&format!("Bearer {}", credential.token.as_str()))
                .map_err(|_| ClientError::new(3, "invalid session credential"))?;
        authorization.set_sensitive(true);
        headers.insert(header::AUTHORIZATION, authorization);
        headers.insert(
            "gremlet-organization",
            header::HeaderValue::from_str(&credential.organization)
                .map_err(|_| ClientError::usage("invalid organization"))?,
        );
        let http = http_builder()?
            .default_headers(headers)
            .build()
            .map_err(ClientError::transport)?;
        Ok(Self {
            origin,
            organization: credential.organization,
            http,
        })
    }

    async fn request(request: RequestBuilder) -> Result<Response, ClientError> {
        let response = request.send().await.map_err(ClientError::transport)?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let retry_after = response
            .headers()
            .get(header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let problem = response.json::<Value>().await.ok().filter(Value::is_object);
        let detail = problem
            .as_ref()
            .and_then(|v| v["detail"].as_str())
            .map_or_else(|| format!("server returned {status}"), str::to_owned);
        let mut error = ClientError::new(
            match status {
                StatusCode::UNAUTHORIZED => 3,
                StatusCode::FORBIDDEN => 4,
                _ => 1,
            },
            detail,
        );
        error.problem = problem;
        error.retry_after = retry_after;
        Err(error)
    }

    async fn call(
        &self,
        op: &Operation,
        mut args: Map<String, Value>,
    ) -> Result<Value, ClientError> {
        let mut url = self.origin.clone();
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| ClientError::usage("invalid instance origin"))?;
            segments.clear();
            for segment in op.path.trim_start_matches('/').split('/') {
                if let Some(name) = segment.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                    let part = args
                        .remove(name)
                        .and_then(|value| value.as_str().map(str::to_owned))
                        .filter(|part| !matches!(part.as_str(), "" | "." | ".."))
                        .ok_or_else(|| {
                            ClientError::usage(format!("provide {name} as a path value"))
                        })?;
                    segments.push(&part);
                } else {
                    segments.push(segment);
                }
            }
        }
        let method = if op.method == "get" {
            Method::GET
        } else {
            Method::POST
        };
        if method == Method::GET {
            for (name, value) in &args {
                let encoded = match value {
                    Value::Null => continue,
                    Value::String(s) => s.clone(),
                    Value::Number(_) | Value::Bool(_) => value.to_string(),
                    _ => {
                        return Err(ClientError::usage(format!(
                            "query parameter {name} must be scalar"
                        )));
                    }
                };
                url.query_pairs_mut().append_pair(name, &encoded);
            }
        }
        let mut request = self
            .http
            .request(method.clone(), url)
            .timeout(Duration::from_secs(30));
        if method == Method::POST {
            request = request.json(&args);
        }
        Self::request(request)
            .await?
            .json()
            .await
            .map_err(ClientError::transport)
    }
}

fn instance_origin(instance: &str) -> Result<Url, ClientError> {
    let origin = Url::parse(instance).map_err(|_| ClientError::usage("invalid instance URL"))?;
    let local = match origin.host() {
        Some(Host::Domain("localhost")) => true,
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    if !(origin.scheme() == "https" || origin.scheme() == "http" && local)
        || origin.host().is_none()
        || !origin.username().is_empty()
        || origin.password().is_some()
        || origin.path() != "/"
        || origin.query().is_some()
        || origin.fragment().is_some()
    {
        return Err(ClientError::usage(
            "instance must be an HTTPS origin (HTTP is allowed on loopback)",
        ));
    }
    Ok(origin)
}

fn http_builder() -> Result<reqwest::ClientBuilder, ClientError> {
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .and_then(|builder| builder.with_platform_verifier())
    .map_err(|_| ClientError::protocol("cannot configure system TLS trust"))?
    .with_no_client_auth();
    Ok(reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .user_agent(concat!("gremlet/", env!("CARGO_PKG_VERSION"))))
}

fn human_text(text: &str) -> String {
    text.chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        .collect()
}

fn lines(output: &Value, stdout: &mut dyn Write) -> io::Result<()> {
    if let Some(items) = output["items"].as_array().or_else(|| output.as_array()) {
        let columns: Vec<_> = ["key", "id", "name", "title", "state", "status", "role"]
            .into_iter()
            .filter(|column| items.iter().any(|item| !item[column].is_null()))
            .collect();
        if columns.is_empty() {
            for item in items {
                writeln!(stdout, "{}", human_text(&item.to_string()))?;
            }
        } else {
            writeln!(stdout, "{}", columns.join("\t"))?;
            for item in items {
                let row: Vec<_> = columns
                    .iter()
                    .map(|column| {
                        let value = &item[column];
                        value.as_str().map_or_else(
                            || {
                                if value.is_null() {
                                    "-".to_owned()
                                } else {
                                    value.to_string()
                                }
                            },
                            |s| human_text(s).replace(['\t', '\n'], " "),
                        )
                    })
                    .collect();
                writeln!(stdout, "{}", row.join("\t"))?;
            }
        }
        for cursor in ["next_cursor", "next_after"] {
            if !output[cursor].is_null() {
                writeln!(
                    stdout,
                    "{cursor}: {}",
                    human_text(&output[cursor].to_string())
                )?;
            }
        }
    } else if let Some(fields) = output.as_object() {
        for (name, value) in fields {
            let displayed = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            writeln!(stdout, "{name}: {}", human_text(&displayed))?;
        }
    } else {
        writeln!(stdout, "{}", human_text(&output.to_string()))?;
    }
    Ok(())
}

pub async fn run(
    root: &ArgMatches,
    source: &dyn CredentialSource,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    stop: &CancellationToken,
) -> Option<u8> {
    run_member(
        root,
        |args| async {
            source.credential(
                args.get_one::<String>("instance").map(String::as_str),
                args.get_one::<String>("org").map(String::as_str),
            )
        },
        stdout,
        stderr,
        stop,
    )
    .await
}

pub async fn run_system(
    root: &ArgMatches,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    stop: &CancellationToken,
) -> Option<u8> {
    if let Some((command @ ("login" | "logout"), args)) = root.subcommand() {
        return Some(
            match auth::account_command(command, args, stderr, stop).await {
                Ok(()) => 0,
                Err(error) => {
                    error.output(false, stderr);
                    error.exit
                }
            },
        );
    }
    run_member(
        root,
        |args| auth::credential(args, stop),
        stdout,
        stderr,
        stop,
    )
    .await
}

async fn run_member<'a, F>(
    root: &'a ArgMatches,
    source: impl Fn(&'a ArgMatches) -> F,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    stop: &CancellationToken,
) -> Option<u8>
where
    F: std::future::Future<Output = Result<Option<Credential>, ClientError>>,
{
    let (group, inner) = root.subcommand()?;
    let (action, args) = inner.subcommand()?;
    let op = command_operation(group, action);
    let issue_action = group == "issue" && (action == "follow" || DELIVERY.contains(&action));
    if op.is_none() && !issue_action {
        return None;
    }
    let json_mode = args.get_flag("json");
    let result = async {
        let input = op.map(|op| arguments(op, args)).transpose()?;
        let connect = || async {
            let credential = source(args).await?.ok_or_else(|| {
                ClientError::new(
                    3,
                    "not signed in; run gremlet login or provide a private --token-file",
                )
            })?;
            Client::new(credential)
        };
        let client = connect().await?;
        if action == "follow" && issue_action {
            let key = args.get_one::<String>("key").expect("required issue");
            return stream::follow(client, connect, key, json_mode, stdout, stop).await;
        }
        let output = if let (Some(op), Some(input)) = (op, input) {
            client.call(op, input).await?
        } else {
            let key = args.get_one::<String>("key").expect("required issue");
            let body = args.get_one::<String>("body").expect("required body");
            let client_key = args
                .get_one::<String>("client-key")
                .cloned()
                .unwrap_or_else(|| uuid::Uuid::now_v7().to_string());
            let op = operation("comment.add")?;
            let input = Map::from_iter([
                ("issue".to_owned(), json!(key)),
                ("body".to_owned(), json!(body)),
                ("delivery".to_owned(), json!(action)),
                ("client_key".to_owned(), json!(client_key)),
            ]);
            match client.call(op, input.clone()).await {
                Err(error) if error.reconnect => client.call(op, input).await?,
                result => result?,
            }
        };
        if json_mode {
            writeln!(stdout, "{output}")
        } else {
            lines(&output, stdout)
        }
        .map_err(|_| ClientError::protocol("cannot write command output"))?;
        Ok(0)
    }
    .await;
    Some(match result {
        Ok(exit) => exit,
        Err(error) => {
            error.output(json_mode, stderr);
            error.exit
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_commands_are_parseable_and_dispatchable() {
        let root = commands(Command::new("gremlet"));
        root.clone().debug_assert();
        for op in OPERATIONS.iter() {
            let (group, action) = operation_parts(op);
            let matches = root
                .clone()
                .try_get_matches_from(["gremlet", &group, &action, "--json"])
                .expect(&op.operation);
            assert!(handles(&matches));
        }
        assert!(root.find_subcommand("login").is_some());
        let secret = root
            .find_subcommand("organization-key")
            .and_then(|group| group.find_subcommand("set"))
            .expect("organization-key set");
        let flags: Vec<_> = secret.get_arguments().filter_map(Arg::get_long).collect();
        assert!(flags.contains(&"api-key-file"));
        assert!(!flags.contains(&"api-key"));
    }
}
