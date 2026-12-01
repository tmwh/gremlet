//! Account status without a model turn (section 3.9): identity, plan, and limit windows from
//! `omp usage --json`, which reads the agent directory's logins and asks each provider for its
//! usage. It never prints a token.

use std::path::Path;

use gremlet_harness::host::login_env;
use gremlet_harness::{AccountHome, AccountStatus, Credential, Error, LimitWindow, Result};
use serde_json::Value;

use crate::launch::home_env;

/// The status in a `usage --json` report: signed in when any login is listed, with or without
/// usage data; a window's reset time in seconds since the epoch.
pub(crate) fn from_usage(usage: &Value) -> AccountStatus {
    let mut status = AccountStatus::default();
    let reports = usage["reports"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    for report in reports {
        let provider = report["provider"].as_str().unwrap_or_default();
        let md = &report["metadata"];
        if status.identity_hint.is_none() {
            status.identity_hint = md["email"]
                .as_str()
                .or(md["orgName"].as_str())
                .or(md["accountId"].as_str())
                .map(str::to_string);
            status.plan = md["planType"].as_str().map(|p| format!("{provider} {p}"));
        }
        for limit in report["limits"].as_array().into_iter().flatten() {
            let window = &limit["window"];
            status.limits.push(LimitWindow {
                name: limit["id"].as_str().map_or_else(
                    || format!("{provider}:{}", window["id"].as_str().unwrap_or("window")),
                    str::to_string,
                ),
                used_fraction: limit["amount"]["usedFraction"].as_f64(),
                resets_at: window["resetsAt"]
                    .as_i64()
                    .map(|ms| (ms / 1000).to_string()),
                status: limit["status"].as_str().map(str::to_string),
            });
        }
    }
    let without_usage = usage["accountsWithoutUsage"]
        .as_array()
        .is_some_and(|a| !a.is_empty());
    status.signed_in = !reports.is_empty() || without_usage;
    if without_usage && status.identity_hint.is_none() {
        status.notes.push("a login without usage data".into());
    }
    status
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
    let output = tokio::process::Command::new(program)
        .args(["usage", "--json"])
        .env_clear()
        .envs(login_env())
        .envs(home_env(home))
        .current_dir(&home.dir)
        .output()
        .await
        .map_err(|source| Error::Io {
            context: format!("run {} usage", program.display()),
            source,
        })?;
    let usage: Value = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
    if usage.is_null() {
        return Ok(AccountStatus {
            notes: vec![format!(
                "usage gave no JSON: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )],
            ..Default::default()
        });
    }
    Ok(from_usage(&usage))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_usage_report_gives_identity_plan_and_windows() {
        let usage = json!({"reports": [{
            "provider": "openai-codex",
            "metadata": {"email": "m@example.com", "planType": "pro"},
            "limits": [{"id": "openai-codex:primary", "status": "ok",
                "window": {"id": "7d", "resetsAt": 1796638355000_i64},
                "amount": {"usedFraction": 0.03}}],
        }], "accountsWithoutUsage": []});
        let status = from_usage(&usage);
        assert!(status.signed_in);
        assert_eq!(status.identity_hint.as_deref(), Some("m@example.com"));
        assert_eq!(status.plan.as_deref(), Some("openai-codex pro"));
        assert_eq!(
            status.limits,
            [LimitWindow {
                name: "openai-codex:primary".into(),
                used_fraction: Some(0.03),
                resets_at: Some("1796638355".into()),
                status: Some("ok".into()),
            }]
        );
    }

    #[test]
    fn an_empty_report_is_signed_out() {
        let status = from_usage(&json!({"reports": [], "accountsWithoutUsage": []}));
        assert!(!status.signed_in);
    }
}
