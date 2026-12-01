use std::sync::LazyLock;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const COMMIT: Option<&str> = match option_env!("GREMLET_BUILD_COMMIT") {
    Some(commit) if !commit.is_empty() => Some(commit),
    _ => None,
};

pub fn version_with_commit() -> &'static str {
    static STAMPED_VERSION: LazyLock<Option<String>> =
        LazyLock::new(|| COMMIT.map(|commit| format!("{VERSION} ({commit})")));
    STAMPED_VERSION.as_deref().unwrap_or(VERSION)
}
