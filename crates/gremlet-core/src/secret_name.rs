//! Which environment variable names a secret may take (threat model M3). The worker sets the
//! environment a harness and its commands need: where the harness keeps its configuration, the
//! key it calls its provider with, the git configuration that routes credentials through the
//! worker, and the loader and interpreter settings every process trusts. A secret that took one
//! of these names would replace it for the run, so such names are refused when a secret is set
//! and skipped when an assignment's environment reaches a run.

const NAMES: &[&str] = &[
    "PATH",
    "HOME",
    "SHELL",
    "USER",
    "LOGNAME",
    "TMPDIR",
    "TERM",
    "ENV",
    "BASH_ENV",
    "PROMPT_COMMAND",
    "ZDOTDIR",
    "NODE_OPTIONS",
    "NODE_PATH",
    "NODE_EXTRA_CA_CERTS",
    "PYTHONPATH",
    "PYTHONHOME",
    "PYTHONSTARTUP",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "REQUESTS_CA_BUNDLE",
    "CURL_CA_BUNDLE",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
];

const PREFIXES: &[&str] = &[
    "GREMLET_",
    "GIT_",
    "SSH_",
    "LD_",
    "DYLD_",
    "XDG_",
    "DOCKER_",
    "ANTHROPIC_",
    "CLAUDE_",
    "OPENAI_",
    "CODEX_",
    "GEMINI_",
    "PI_",
    "STUB_",
];

const SUFFIXES: &[&str] = &["_BASE_URL"];

/// Why `name` is not a secret's to take, or `None` when it may be one. Names compare without
/// regard to case, as some programs read them.
pub fn reserved(name: &str) -> Option<String> {
    let upper = name.to_ascii_uppercase();
    if NAMES.contains(&upper.as_str()) {
        return Some(format!("{upper} is set by the worker for every run"));
    }
    if let Some(prefix) = PREFIXES.iter().find(|prefix| upper.starts_with(*prefix)) {
        return Some(format!(
            "names starting with {prefix} configure the worker, git, the loader, or a harness"
        ));
    }
    if let Some(suffix) = SUFFIXES.iter().find(|suffix| upper.ends_with(*suffix)) {
        return Some(format!(
            "names ending in {suffix} choose where a client sends its requests and its key"
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::reserved;

    #[test]
    fn tmw_147_a_secret_cannot_take_a_name_the_worker_or_a_harness_relies_on() {
        for name in [
            "PATH",
            "home",
            "GREMLET_TOKEN",
            "GIT_CONFIG_COUNT",
            "GIT_CONFIG_KEY_0",
            "GIT_ASKPASS",
            "LD_PRELOAD",
            "DYLD_INSERT_LIBRARIES",
            "NODE_OPTIONS",
            "CLAUDE_CONFIG_DIR",
            "CODEX_HOME",
            "PI_CODING_AGENT_DIR",
            "ANTHROPIC_API_KEY",
            "OPENAI_BASE_URL",
            "ANY_SERVICE_BASE_URL",
            "https_proxy",
            "BASH_ENV",
        ] {
            assert!(reserved(name).is_some(), "{name}");
        }
        for name in [
            "DEPLOY_TOKEN",
            "DATABASE_URL",
            "STRIPE_API_KEY",
            "NPM_TOKEN",
            "PATHS",
        ] {
            assert_eq!(reserved(name), None, "{name}");
        }
    }
}
