//! Account status without a model turn (section 3.9): identity and plan from
//! `claude auth status --json`, limit windows from the control channel's `get_usage`.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use gremlet_harness::host::spawn_host;
use gremlet_harness::process::{JsonlProcess, NativeLine};
use gremlet_harness::{
    AccountHome, AccountStatus, Credential, Error, LimitWindow, ProcessSpec, Result,
};
use serde_json::{Value, json};

use crate::launch::home_env;

/// The worker's own variables a status command needs to reach the member's login (the macOS
/// keychain is per user); nothing else of the worker's environment is passed.
fn status_env() -> BTreeMap<String, String> {
    ["HOME", "USER", "LOGNAME", "PATH", "TMPDIR"]
        .into_iter()
        .filter_map(|k| std::env::var(k).ok().map(|v| (k.to_string(), v)))
        .collect()
}

/// The limit windows of a `get_usage` response: a map from window name to null (no such window
/// on this plan) or `{utilization: percent, resets_at}`.
pub(crate) fn limit_windows(usage: &Value) -> Vec<LimitWindow> {
    usage["rate_limits"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, w)| w.is_object())
        .map(|(name, w)| LimitWindow {
            name: name.clone(),
            used_fraction: w["utilization"].as_f64().map(|p| p / 100.0),
            resets_at: w["resets_at"].as_str().map(str::to_string),
            status: w["locked_reason"].as_str().map(str::to_string),
        })
        .collect()
}

pub(crate) async fn status(program: &Path, home: &AccountHome) -> Result<AccountStatus> {
    if let Credential::ApiKey { provider, .. } = &home.credential {
        return Ok(AccountStatus {
            signed_in: true,
            identity_hint: Some(format!("{provider} API key")),
            plan: Some("api_key".into()),
            notes: vec![format!(
                "an API key for {provider}: no limit windows, only rate-limit errors"
            )],
            ..Default::default()
        });
    }
    let env = home_env(&home.dir, &home.credential);
    let output = tokio::process::Command::new(program)
        .args(["auth", "status", "--json"])
        .env_clear()
        .envs(status_env())
        .envs(&env)
        .current_dir(&home.dir)
        .output()
        .await
        .map_err(|source| Error::Io {
            context: format!("run {} auth status", program.display()),
            source,
        })?;
    let auth: Value = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
    let mut status = AccountStatus {
        signed_in: auth["loggedIn"].as_bool().unwrap_or(false),
        identity_hint: auth["email"]
            .as_str()
            .or(auth["orgName"].as_str())
            .map(str::to_string),
        plan: auth["subscriptionType"]
            .as_str()
            .or(auth["authMethod"].as_str())
            .map(str::to_string),
        ..Default::default()
    };
    if auth.is_null() {
        status.notes.push(format!(
            "auth status gave no JSON: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    if !status.signed_in {
        return Ok(status);
    }
    match limits(program, env).await {
        Ok(windows) => status.limits = windows,
        Err(e) => status.notes.push(format!("limits unavailable: {e}")),
    }
    Ok(status)
}

/// Starts a stream-json process in a scratch directory, asks `get_usage` on the control
/// channel, and stops it before any message is sent, so no model turn is spent.
async fn limits(program: &Path, env: BTreeMap<String, String>) -> Result<Vec<LimitWindow>> {
    let dir = tempfile::Builder::new()
        .prefix("gremlet-claude-usage-")
        .tempdir()
        .map_err(|source| Error::Io {
            context: "create a scratch directory".into(),
            source,
        })?;
    let spec = ProcessSpec {
        program: program.to_path_buf(),
        args: [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--strict-mcp-config",
            "--setting-sources",
            "user",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect(),
        env,
        cwd: None,
    };
    let child = spawn_host(&spec, &status_env(), dir.path())?;
    let (mut process, mut lines) = JsonlProcess::from_child(Box::new(child), dir.path()).await?;
    let writer = process.writer();
    writer
        .send(&json!({"type": "control_request", "request_id": "gremlet-init", "request": {"subtype": "initialize"}}))
        .await?;
    writer
        .send(&json!({"type": "control_request", "request_id": "gremlet-usage", "request": {"subtype": "get_usage"}}))
        .await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let mut windows = None;
    while let Ok(Some(line)) = tokio::time::timeout_at(deadline, lines.recv()).await {
        match line {
            NativeLine::Json(v)
                if v["type"] == "control_response"
                    && v["response"]["request_id"] == "gremlet-usage" =>
            {
                windows = Some(limit_windows(&v["response"]["response"]));
                break;
            }
            NativeLine::Eof => break,
            _ => {}
        }
    }
    let _ = process.shutdown(Duration::from_secs(2)).await;
    windows.ok_or_else(|| Error::Protocol("no get_usage response within 30 seconds".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limit_windows_skip_absent_ones_and_turn_percent_into_a_fraction() {
        let usage = json!({"rate_limits": {
            "five_hour": null,
            "seven_day": {"utilization": 30, "resets_at": "2026-12-01T12:00:00+00:00", "locked_reason": null},
        }});
        assert_eq!(
            limit_windows(&usage),
            [LimitWindow {
                name: "seven_day".into(),
                used_fraction: Some(0.3),
                resets_at: Some("2026-12-01T12:00:00+00:00".into()),
                status: None,
            }]
        );
    }
}
