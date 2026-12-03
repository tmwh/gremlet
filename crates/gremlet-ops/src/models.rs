//! What Gremlet can judge about a model and an effort before a run (AGT-6).
//!
//! A credential does not publish the models it can run: a subscription's plan changes without
//! the platform knowing, and every adapter hands the name it is given to its harness. So a name
//! is judged by the one fact it carries — the provider it belongs to — and a run whose harness
//! reports a model other than the team's is stopped instead of continuing on the harness's own
//! choice. The catalogue says which of those two the roster can promise, so an interface offers
//! what is checked and states plainly what it is not.

use gremlet_core::model::Harness;
use gremlet_core::{Error, Result};
use gremlet_db::Tenant;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::accounts::{model_provider, provider_name};
use crate::ops::structure::patch;
use crate::platform::internal;

/// The provider `model` names for `harness`, after refusing a name the harness cannot take.
///
/// Claude Code and Codex CLI run only their own provider's models, so a name that carries
/// another provider is refused. An oh-my-pi model is written `provider/model`, and a name with
/// no provider, an empty model, or a provider that is not a provider's name is refused: without
/// it the platform cannot tell which credential the name is for.
pub fn judge(harness: Harness, model: &str) -> Result<String> {
    let Some(own) = harness.login_provider() else {
        let Some((provider, name)) = model.split_once('/') else {
            return Err(Error::invalid_input(format!(
                "{harness} takes a model written provider/model, such as \
                 openai-codex/gpt-6-luna; {model} names no provider"
            )));
        };
        if !provider_name(provider) {
            return Err(Error::invalid_input(format!(
                "{model}: {provider} is not a provider's name, which is lowercase letters, \
                 digits, and hyphens, starting with a letter"
            )));
        }
        if name.trim().is_empty() {
            return Err(Error::invalid_input(format!(
                "{model} names no model after its provider"
            )));
        }
        return Ok(provider.to_owned());
    };
    match model_provider(model) {
        Some(named) if named != own => Err(Error::invalid_input(format!(
            "{harness} runs only {own} models; {model} names {named}"
        ))),
        _ => Ok(own.to_owned()),
    }
}

/// What Gremlet judges of a model and an effort before a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Judges {
    /// The provider a name belongs to, which decides which credential can pay for the run.
    pub provider: bool,
    /// The model itself. Never: a credential does not list its models.
    pub model: bool,
    /// The effort. Never: it reaches the harness as given.
    pub effort: bool,
}

/// What a team's harness can be asked for, and what the roster can promise about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Catalogue {
    /// The harness.
    pub harness: Harness,
    /// How a model is written for it.
    pub shape: String,
    /// The one provider its login is for; absent for oh-my-pi, whose names carry it.
    pub provider: Option<String>,
    /// The providers the organization's key can serve for this harness. A provider no key
    /// serves, such as openai-codex, takes a worker's login.
    pub key_providers: Vec<String>,
    /// What is checked when a model is chosen.
    pub judges: Judges,
    /// What the roster can and cannot promise, for an interface to show as it is.
    pub note: String,
    /// The models the organization allows and denies (AGT-6). The roster offers what this
    /// allows, and a name it refuses cannot be set and stops a run instead of falling back.
    pub models: ModelPolicy,
}

/// The catalogue of `harness` under the organization's model policy, which is the same for every
/// team that runs on it.
pub fn catalogue(harness: Harness, models: ModelPolicy) -> Catalogue {
    let (shape, note) = match harness {
        Harness::ClaudeCode => (
            "an Anthropic model name or one of Claude Code's own, such as haiku",
            "Gremlet checks that a model is Anthropic's and cannot list the models a login \
             offers: one it accepts may still be refused by Claude Code. A run that reports \
             another model is stopped, so nothing falls back to one.",
        ),
        Harness::Codex => (
            "an OpenAI model name, such as gpt-6-luna",
            "Gremlet checks that a model is OpenAI's and cannot list the models a login offers: \
             one it accepts may still be refused by Codex CLI. A run that reports another model \
             is stopped, so nothing falls back to one.",
        ),
        Harness::OhMyPi => (
            "provider/model, such as openai-codex/gpt-6-luna",
            "Gremlet checks that a model names a provider and cannot list the models a \
             provider's login offers: one it accepts may still be refused by oh-my-pi. A run \
             that reports another model is stopped, so nothing falls back to one.",
        ),
    };
    Catalogue {
        harness,
        shape: shape.to_owned(),
        provider: harness.login_provider().map(str::to_owned),
        key_providers: harness
            .key_providers()
            .iter()
            .map(|provider| (*provider).to_owned())
            .collect(),
        judges: Judges {
            provider: true,
            model: false,
            effort: false,
        },
        note: note.to_owned(),
        models,
    }
}

/// The most models one list of the organization's policy may name.
pub const MAX_POLICY_MODELS: usize = 100;

/// The models an organization allows and denies (AGT-6), each as its harness writes it: the
/// provider a name carries is what a credential is judged by, and the organization is what
/// decides which of those names its teams may be set to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelPolicy {
    /// The models a team may be set to. Empty allows every model its harness takes.
    pub allow: Vec<String>,
    /// The models no team may be set to, whatever `allow` names.
    pub deny: Vec<String>,
}

/// The policy to change: a list given replaces the organization's, an empty one allows or denies
/// nothing, and null returns the list to empty. Unchanged when omitted.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelPolicyChanges {
    /// The models a team may be set to, each as its harness writes it. Null or empty allows
    /// every model the harness takes.
    #[serde(default, deserialize_with = "patch")]
    pub allow: Option<Option<Vec<String>>>,
    /// The models no team may be set to, each as its harness writes it. Null or empty denies
    /// nothing.
    #[serde(default, deserialize_with = "patch")]
    pub deny: Option<Option<Vec<String>>>,
}

impl ModelPolicy {
    /// Whether a team may be set to `model`: no deny names it, and an allow that has names
    /// names it too. A name is judged by its provider first, so the two lists hold names as
    /// their harnesses write them.
    pub fn allows(&self, model: &str) -> bool {
        !self.deny.iter().any(|name| name == model)
            && (self.allow.is_empty() || self.allow.iter().any(|name| name == model))
    }
}

/// Why the organization's policy refuses `model`, in plain words naming what clears it.
fn refusal(policy: &ModelPolicy, model: &str) -> String {
    if policy.deny.iter().any(|name| name == model) {
        format!(
            "the organization denies {model}: choose another model, or have an owner or admin \
             lift the denial in the organization's settings"
        )
    } else {
        format!(
            "the organization allows only {}; {model} is not one of them, and an owner or admin \
             changes that in the organization's settings",
            policy.allow.join(", ")
        )
    }
}

/// The organization's policy from its `models` setting, empty when it was never set.
pub(crate) fn policy(stored: &Value) -> Result<ModelPolicy> {
    if stored.is_null() {
        return Ok(ModelPolicy::default());
    }
    let policy: ModelPolicy = serde_json::from_value(stored.clone()).map_err(|error| {
        Error::internal(format!(
            "the organization's models setting is not a model policy: {error}"
        ))
    })?;
    check_policy(&policy)?;
    Ok(policy)
}

/// Refuses a name that is blank, too long, or named twice in one list: a name is exactly what a
/// harness writes, so a list of near misses would refuse runs the organization meant to allow.
fn check_policy(policy: &ModelPolicy) -> Result<()> {
    for (field, names) in [("allow", &policy.allow), ("deny", &policy.deny)] {
        if names.len() > MAX_POLICY_MODELS {
            return Err(Error::invalid_input(format!(
                "models.{field} names at most {MAX_POLICY_MODELS} models"
            )));
        }
        for name in names {
            let name = name.trim();
            if name.is_empty() || name.chars().count() > 200 {
                return Err(Error::invalid_input(format!(
                    "models.{field} takes model names of 1 to 200 characters"
                )));
            }
        }
        let mut sorted: Vec<&str> = names.iter().map(|name| name.trim()).collect();
        sorted.sort_unstable();
        if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(Error::invalid_input(format!(
                "models.{field} names the same model twice"
            )));
        }
    }
    Ok(())
}

/// The stored policy with `input` applied to it.
pub(crate) fn merge_policy(stored: &Value, input: &ModelPolicyChanges) -> Result<Value> {
    let mut policy = policy(stored)?;
    let names = |given: &Option<Option<Vec<String>>>| -> Option<Vec<String>> {
        given
            .as_ref()
            .map(|names| names.clone().unwrap_or_default())
            .map(|names| {
                names
                    .into_iter()
                    .map(|name| name.trim().to_owned())
                    .collect()
            })
    };
    if let Some(allow) = names(&input.allow) {
        policy.allow = allow;
    }
    if let Some(deny) = names(&input.deny) {
        policy.deny = deny;
    }
    check_policy(&policy)?;
    serde_json::to_value(&policy).map_err(internal)
}

/// The model a run of `issue` on `team` would use: the issue's own, and else its lead's (AGT-6).
pub(crate) async fn run_model(
    tenant: &mut Tenant,
    issue_id: Uuid,
    team_id: Uuid,
) -> Result<Option<String>> {
    if let Some(model) = tenant.issue_run_model(issue_id).await.map_err(internal)?.0 {
        return Ok(Some(model));
    }
    Ok(tenant
        .lead_models(&[team_id])
        .await
        .map_err(internal)?
        .into_iter()
        .find_map(|(_, model)| model))
}

/// Whether the organization's policy denies the model a run of `issue` on `team` would use
/// (AGT-6). A team or an issue with no model of its own is never denied.
pub(crate) async fn denies_run(tenant: &mut Tenant, issue_id: Uuid, team_id: Uuid) -> Result<bool> {
    let Some(model) = run_model(tenant, issue_id, team_id).await? else {
        return Ok(false);
    };
    Ok(!policy(&tenant.model_policy().await.map_err(internal)?)?.allows(&model))
}

/// The model as stored, refused when its harness takes another provider or the organization's
/// policy denies it (AGT-6). A refused name is an error that names the cause, never a silent
/// fallback to another model.
pub(crate) async fn checked(tenant: &mut Tenant, harness: Harness, model: &str) -> Result<String> {
    let model = model.trim();
    if model.is_empty() || model.chars().count() > 200 {
        return Err(Error::invalid_input("model must be 1 to 200 characters"));
    }
    judge(harness, model)?;
    let policy = policy(&tenant.model_policy().await.map_err(internal)?)?;
    if !policy.allows(model) {
        return Err(Error::invalid_input(refusal(&policy, model)));
    }
    Ok(model.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_policy_refuses_what_it_denies_or_does_not_allow() {
        let open = ModelPolicy::default();
        assert!(
            open.allows("gpt-6-luna"),
            "no allow and no deny allows every name"
        );

        let allowed = ModelPolicy {
            allow: vec![
                "gpt-6-luna".to_owned(),
                "anthropic/claude-sonnet-5-5".to_owned(),
            ],
            deny: Vec::new(),
        };
        assert!(allowed.allows("gpt-6-luna"));
        assert!(allowed.allows("anthropic/claude-sonnet-5-5"));
        assert!(!allowed.allows("gpt-5.3-codex"));
        assert!(
            refusal(&allowed, "gpt-5.3-codex").contains("the organization allows only gpt-6-luna"),
            "{}",
            refusal(&allowed, "gpt-5.3-codex")
        );

        let denied = ModelPolicy {
            allow: vec!["gpt-6-luna".to_owned()],
            deny: vec!["gpt-6-luna".to_owned()],
        };
        assert!(!denied.allows("gpt-6-luna"), "a deny wins over an allow");
        assert!(
            refusal(&denied, "gpt-6-luna").contains("the organization denies gpt-6-luna"),
            "{}",
            refusal(&denied, "gpt-6-luna")
        );
    }

    #[test]
    fn a_policy_change_replaces_the_lists_it_names_and_leaves_the_rest() {
        let stored = json!({ "allow": ["gpt-6-luna"], "deny": ["gpt-5.3-codex"] });
        let merged = merge_policy(
            &stored,
            &ModelPolicyChanges {
                allow: Some(None),
                deny: Some(Some(vec![" gpt-5.3-codex ".to_owned()])),
            },
        )
        .unwrap();
        assert_eq!(merged, json!({ "allow": [], "deny": ["gpt-5.3-codex"] }));

        let unchanged = merge_policy(&stored, &ModelPolicyChanges::default()).unwrap();
        assert_eq!(unchanged, stored, "nothing given changes nothing");

        let error = merge_policy(
            &stored,
            &ModelPolicyChanges {
                allow: None,
                deny: Some(Some(vec![
                    "gpt-6-luna".to_owned(),
                    " gpt-6-luna".to_owned(),
                ])),
            },
        )
        .unwrap_err();
        assert!(
            error.message.contains("names the same model twice"),
            "{}",
            error.message
        );

        let error = merge_policy(
            &Value::Null,
            &ModelPolicyChanges {
                allow: Some(Some(vec!["  ".to_owned()])),
                deny: None,
            },
        )
        .unwrap_err();
        assert!(
            error.message.contains("model names of 1 to 200"),
            "{}",
            error.message
        );

        let empty = policy(&Value::Null).unwrap();
        assert_eq!(
            empty,
            ModelPolicy::default(),
            "an unset setting allows every model"
        );
    }

    #[test]
    fn an_oh_my_pi_model_must_name_its_provider() {
        assert_eq!(
            judge(Harness::OhMyPi, "openai-codex/gpt-6-luna").unwrap(),
            "openai-codex"
        );
        let error = judge(Harness::OhMyPi, "gpt-6-luna").unwrap_err();
        assert!(
            error.message.contains("provider/model"),
            "{}",
            error.message
        );
        let error = judge(Harness::OhMyPi, "OpenAI Codex/gpt-6-luna").unwrap_err();
        assert!(
            error.message.contains("not a provider's name"),
            "{}",
            error.message
        );
        let error = judge(Harness::OhMyPi, "anthropic/").unwrap_err();
        assert!(
            error.message.contains("names no model after its provider"),
            "{}",
            error.message
        );
    }

    #[test]
    fn a_harness_with_one_provider_refuses_another_provider_s_model() {
        assert_eq!(judge(Harness::ClaudeCode, "haiku").unwrap(), "anthropic");
        assert_eq!(judge(Harness::Codex, "gpt-6-luna").unwrap(), "openai");
        let error = judge(Harness::Codex, "anthropic/claude-sonnet-5-5").unwrap_err();
        assert!(
            error.message.contains("runs only openai"),
            "{}",
            error.message
        );
        let error = judge(Harness::ClaudeCode, "openai/gpt-6-luna").unwrap_err();
        assert!(
            error.message.contains("runs only anthropic"),
            "{}",
            error.message
        );
    }

    #[test]
    fn the_catalogue_promises_only_the_provider() {
        let oh_my_pi = catalogue(Harness::OhMyPi, ModelPolicy::default());
        assert_eq!(
            oh_my_pi.shape,
            "provider/model, such as openai-codex/gpt-6-luna"
        );
        assert_eq!(oh_my_pi.provider, None);
        assert_eq!(oh_my_pi.key_providers, ["anthropic", "google", "openai"]);
        assert!(oh_my_pi.judges.provider);
        assert!(!oh_my_pi.judges.model);
        assert!(!oh_my_pi.judges.effort);
        assert!(oh_my_pi.note.contains("cannot list the models"));

        let codex = catalogue(Harness::Codex, ModelPolicy::default());
        assert_eq!(codex.provider.as_deref(), Some("openai"));
        assert_eq!(codex.key_providers, ["openai"]);
    }
}
