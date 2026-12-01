//! Account status without a model turn (section 3.9): identity and plan from `account/read`,
//! limit windows from `account/rateLimits/read`, on an app-server started for the purpose and
//! stopped before any thread exists.

use std::path::Path;
use std::time::Duration;

use gremlet_harness::host::{login_env, spawn_host};
use gremlet_harness::process::JsonlProcess;
use gremlet_harness::{AccountHome, AccountStatus, Credential, Error, Result};
use serde_json::{Value, json};

use crate::launch::app_server;
use crate::rpc::Rpc;
use crate::stream::limit_windows;

pub(crate) async fn initialize(rpc: &Rpc) -> Result<()> {
    rpc.call(
        "initialize",
        json!({
            "clientInfo": {"name": "gremlet", "title": "Gremlet", "version": env!("CARGO_PKG_VERSION")},
            "capabilities": {"experimentalApi": true},
        }),
        Duration::from_secs(30),
    )
    .await?;
    rpc.notify("initialized").await
}

/// The status of a subscription home, from `account/read` and `account/rateLimits/read`.
pub(crate) fn status_from(account: &Value, rate_limits: Option<&Value>) -> AccountStatus {
    let a = &account["account"];
    let mut status = AccountStatus {
        signed_in: a.is_object(),
        identity_hint: a["email"].as_str().map(str::to_string),
        plan: a["planType"]
            .as_str()
            .or(a["type"].as_str())
            .map(str::to_string),
        ..Default::default()
    };
    if let Some(r) = rate_limits {
        let allowed = r["ordinaryUsageAllowed"].as_bool().unwrap_or(true);
        status.limits = limit_windows(
            &r["rateLimits"],
            Some(if allowed { "allowed" } else { "limited" }.into()),
        );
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
    let dir = tempfile::Builder::new()
        .prefix("gremlet-codex-status-")
        .tempdir()
        .map_err(|source| Error::Io {
            context: "create a scratch directory".into(),
            source,
        })?;
    let child = spawn_host(&app_server(program, home), &login_env(), dir.path())?;
    let (mut process, lines) = JsonlProcess::from_child(Box::new(child), dir.path()).await?;
    let (rpc, _incoming) = Rpc::new(process.writer(), lines);
    let result = async {
        initialize(&rpc).await?;
        let account = rpc
            .call(
                "account/read",
                json!({"refreshToken": false}),
                Duration::from_secs(30),
            )
            .await?;
        if !account["account"].is_object() {
            return Ok(status_from(&account, None));
        }
        let limits = rpc
            .call(
                "account/rateLimits/read",
                Value::Null,
                Duration::from_secs(30),
            )
            .await;
        let mut status = status_from(&account, limits.as_ref().ok());
        if let Err(e) = limits {
            status.notes.push(format!("limits unavailable: {e}"));
        }
        Ok(status)
    }
    .await;
    let _ = process.shutdown(Duration::from_secs(2)).await;
    result
}

#[cfg(test)]
mod tests {
    use gremlet_harness::LimitWindow;

    use super::*;

    #[test]
    fn a_subscription_status_has_identity_plan_and_both_windows() {
        let account = json!({"account": {"type": "chatgpt", "email": "member@example.com", "planType": "pro"}});
        let limits = json!({"ordinaryUsageAllowed": true, "rateLimits": {
            "primary": {"usedPercent": 12.0, "windowDurationMins": 300, "resetsAt": 1796100000},
            "secondary": null,
        }});
        let status = status_from(&account, Some(&limits));
        assert!(status.signed_in);
        assert_eq!(status.identity_hint.as_deref(), Some("member@example.com"));
        assert_eq!(status.plan.as_deref(), Some("pro"));
        assert_eq!(
            status.limits,
            [LimitWindow {
                name: "primary:300min".into(),
                used_fraction: Some(0.12),
                resets_at: Some("1796100000".into()),
                status: Some("allowed".into()),
            }]
        );
        assert!(!status_from(&json!({"account": null}), None).signed_in);
    }
}
