//! Account status without a model turn (section 3.9): the providers the agent directory holds a
//! login for, identity, plan, and limit windows from `omp usage --json`, which reads the agent
//! directory's logins and asks each provider for its usage. It never prints a token. oh-my-pi
//! keeps one login per provider in one database; Gremlet uses one of them at a time (D28 with
//! D67).

use std::path::Path;

use gremlet_harness::host::login_env;
use gremlet_harness::{AccountHome, AccountStatus, Credential, Error, LimitWindow, Result};
use serde_json::Value;

use crate::launch::home_env;

/// The status in a `usage --json` report: signed in when any login is listed, with or without
/// usage data; a window's reset time in seconds since the epoch. The providers are those of the
/// reports and of the logins without usage data; an API key the agent directory holds is not a
/// login, and a disabled login is listed apart and is not one either. A report without the lists
/// this reads is unreadable: the login's state is unknown, never signed out.
pub(crate) fn from_usage(usage: &Value) -> AccountStatus {
    let (Some(reports), Some(without_usage)) = (
        usage["reports"].as_array(),
        usage["accountsWithoutUsage"].as_array(),
    ) else {
        return unreadable("usage --json did not list reports and accounts without usage".into());
    };
    let mut status = AccountStatus::default();
    let mut providers = std::collections::BTreeSet::new();
    for report in reports {
        let provider = report["provider"].as_str().unwrap_or_default();
        if !provider.is_empty() {
            providers.insert(provider.to_string());
        }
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
    let logins_without_usage: Vec<&str> = without_usage
        .iter()
        .filter(|account| account["type"].as_str() != Some("api_key"))
        .filter_map(|account| account["provider"].as_str())
        .filter(|provider| !provider.is_empty())
        .collect();
    providers.extend(logins_without_usage.iter().map(|p| (*p).to_string()));
    status.signed_in = !providers.is_empty();
    if !logins_without_usage.is_empty() && status.identity_hint.is_none() {
        status.notes.push("a login without usage data".into());
    }
    status.providers = providers.into_iter().collect();
    status
}

fn unreadable(note: String) -> AccountStatus {
    AccountStatus {
        unreadable: true,
        notes: vec![note],
        ..Default::default()
    }
}

pub(crate) async fn status(program: &Path, home: &AccountHome) -> Result<AccountStatus> {
    if let Credential::ApiKey { provider, .. } = &home.credential {
        return Ok(AccountStatus {
            signed_in: true,
            identity_hint: Some(format!("{provider} API key")),
            plan: Some("api_key".into()),
            providers: vec![provider.clone()],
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
        return Ok(unreadable(format!(
            "usage gave no JSON: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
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
        assert!(!status.unreadable);
        assert!(status.providers.is_empty());
    }

    /// The shape `omp usage --json` 19.2.1 prints, with fake identities: three logins with usage
    /// data, one without, an API key, and a disabled login.
    #[test]
    fn the_providers_are_the_logins_and_not_the_keys_or_the_disabled_ones() {
        let usage = json!({
            "generatedAt": 1796638355000_i64,
            "capacity": {},
            "reports": [
                {"provider": "xai-oauth", "metadata": {}, "limits": []},
                {"provider": "openai-codex", "metadata": {"email": "m@example.com"}, "limits": []},
                {"provider": "openai-codex", "metadata": {"email": "n@example.com"}, "limits": []},
                {"provider": "anthropic", "metadata": {}, "limits": []},
            ],
            "accountsWithoutUsage": [
                {"provider": "litellm", "type": "api_key"},
                {"provider": "google-gemini-cli", "type": "oauth"},
            ],
            "disabledCredentials": [
                {"provider": "github-copilot", "type": "oauth", "cause": "refresh failed"},
            ],
        });
        let status = from_usage(&usage);
        assert!(status.signed_in);
        assert!(!status.unreadable);
        assert_eq!(
            status.providers,
            [
                "anthropic",
                "google-gemini-cli",
                "openai-codex",
                "xai-oauth"
            ]
        );
    }

    #[test]
    fn a_report_it_does_not_recognise_is_unknown_with_a_note() {
        for usage in [
            json!({"providers": ["openai-codex"]}),
            json!({"reports": {"openai-codex": {}}, "accountsWithoutUsage": []}),
            json!([]),
        ] {
            let status = from_usage(&usage);
            assert!(status.unreadable, "{usage}");
            assert!(!status.signed_in, "{usage}");
            assert!(status.providers.is_empty(), "{usage}");
            assert_eq!(status.notes.len(), 1, "{usage}");
        }
    }
}
