//! The files a session bundle may hold, by harness (architecture section 6.1). A bundle is
//! written by the worker that ran the session and restored by whichever worker runs it next, so
//! a worker that is not trusted with the second one must not choose where the second writes:
//! every file of a manifest must have the shape of its harness's own session store, and
//! anything else (a harness's settings, its instruction files, its login) is refused before a
//! manifest is stored and again before a worker writes anything of it.

/// The directory a bundle file is relative to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionRoot {
    /// The account home the harness ran with.
    AccountHome,
    /// The session's meta directory, outside the workspace and the account home.
    Meta,
}

/// Whether a file at `root`/`path` belongs to the session store of `harness` (an adapter's
/// name: `claude-code`, `codex`, `omp`, or `stub`) for the harness's session
/// `session_id`. The error says why, for a person reading why a resume failed.
pub fn check(harness: &str, root: SessionRoot, path: &str, session_id: &str) -> Result<(), String> {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.iter().any(|part| !plain(part)) {
        return Err(format!("{path:?} is not a plain relative path"));
    }
    if !plain(session_id) {
        return Err(format!("the session id {session_id:?} is not a plain name"));
    }
    let journal = format!("{session_id}.jsonl");
    let fits = match (harness, root) {
        ("claude-code", SessionRoot::AccountHome) => {
            matches!(
                parts.as_slice(),
                ["projects", _, file] if *file == journal
            ) || matches!(
                parts.as_slice(),
                ["projects", _, id, "subagents", _] if *id == session_id
            ) || matches!(parts.as_slice(), ["projects", _, "memory", _])
        }
        ("codex", SessionRoot::AccountHome) => matches!(
            parts.as_slice(),
            ["sessions", year, month, day, file]
                if digits(year, 4) && digits(month, 2) && digits(day, 2)
                    && file.starts_with("rollout-") && file.ends_with(".jsonl")
        ),
        ("omp", SessionRoot::Meta) => match parts.as_slice() {
            ["omp-sessions", file] => file
                .strip_suffix(".jsonl")
                .is_some_and(|stem| stem.ends_with(&format!("_{session_id}"))),
            ["omp-sessions", dir, _, ..] => dir.ends_with(&format!("_{session_id}")),
            _ => false,
        },
        ("omp", SessionRoot::AccountHome) => matches!(
            parts.as_slice(),
            ["blobs", hash] if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        ),
        ("stub", SessionRoot::AccountHome) => {
            matches!(
                parts.as_slice(),
                ["sessions", file] if *file == journal
            ) || matches!(
                parts.as_slice(),
                ["sessions", id, "subagents", _] if *id == session_id
            )
        }
        ("claude-code" | "codex" | "stub", _) => false,
        _ => {
            return Err(format!(
                "{harness:?} is not a harness Gremlet restores sessions of"
            ));
        }
    };
    if fits {
        Ok(())
    } else {
        Err(format!(
            "{path:?} is not part of a {harness} session's files, so it is not restored"
        ))
    }
}

/// Every file of one manifest, as [`check`] judges each, and together: a Claude Code session is
/// one project directory, so its files may not name two (a second one would be another project's
/// directory in the account home of the worker that restores it).
pub fn check_manifest<'a>(
    harness: &str,
    files: impl IntoIterator<Item = (SessionRoot, &'a str)>,
    session_id: &str,
) -> Result<(), String> {
    let mut project: Option<&str> = None;
    for (root, path) in files {
        check(harness, root, path, session_id)?;
        if harness == "claude-code" && root == SessionRoot::AccountHome {
            let dir = path.split('/').nth(1).unwrap_or_default();
            match project {
                Some(first) if first != dir => {
                    return Err(format!(
                        "a Claude Code session is one project directory, and this copy names {first:?} and {dir:?}"
                    ));
                }
                _ => project = Some(dir),
            }
        }
    }
    Ok(())
}

/// One path component that names a file or directory: not empty, not `.` or `..`, no NUL or
/// backslash, and not hidden.
fn plain(part: &str) -> bool {
    !part.is_empty() && !part.starts_with('.') && !part.contains(['\\', '\0']) && part.len() <= 255
}

fn digits(part: &str, len: usize) -> bool {
    part.len() == len && part.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0198c0de-1111-7222-8333-444455556666";

    fn ok(harness: &str, root: SessionRoot, path: &str) -> bool {
        check(harness, root, path, ID).is_ok()
    }

    #[test]
    fn tmw_141_each_harness_restores_only_its_own_session_store() {
        use SessionRoot::{AccountHome, Meta};
        assert!(ok(
            "claude-code",
            AccountHome,
            &format!("projects/key/{ID}.jsonl")
        ));
        assert!(ok(
            "claude-code",
            AccountHome,
            &format!("projects/key/{ID}/subagents/agent-a1.jsonl")
        ));
        assert!(ok(
            "claude-code",
            AccountHome,
            "projects/key/memory/MEMORY.md"
        ));
        assert!(ok(
            "codex",
            AccountHome,
            "sessions/2026/12/01/rollout-2026-12-01T10-00-00-abc.jsonl"
        ));
        assert!(ok(
            "omp",
            Meta,
            &format!("omp-sessions/2026-12-01T10-00-00_{ID}.jsonl")
        ));
        assert!(ok(
            "omp",
            Meta,
            &format!("omp-sessions/2026-12-01T10-00-00_{ID}/sub/0-Explore.jsonl")
        ));
        assert!(ok(
            "omp",
            AccountHome,
            &format!("blobs/{}", "ab".repeat(32))
        ));
        assert!(ok("stub", AccountHome, &format!("sessions/{ID}.jsonl")));
        assert!(ok(
            "stub",
            AccountHome,
            &format!("sessions/{ID}/subagents/a.jsonl")
        ));

        for path in [
            "settings.json",
            "CLAUDE.md",
            "config.toml",
            "auth.json",
            ".credentials.json",
            "agents/evil.md",
            "hooks/pre.sh",
            "projects/key/other-session.jsonl",
            "projects/key/x/subagents/a.jsonl",
            "projects/key/memory/deep/a.md",
            "projects/../settings.json",
            "/etc/passwd",
            "sessions/2026/12/01/config.toml",
            "sessions/26/12/01/rollout-a.jsonl",
            "omp-sessions/other_x.jsonl",
            "blobs/notahash",
            "agent.db",
            "",
        ] {
            for harness in ["claude-code", "codex", "omp", "stub"] {
                for root in [AccountHome, Meta] {
                    assert!(!ok(harness, root, path), "{harness} {root:?} {path}");
                }
            }
        }
        assert!(!ok(
            "claude-code",
            Meta,
            &format!("projects/key/{ID}.jsonl")
        ));
        assert!(!ok(
            "omp",
            AccountHome,
            &format!("omp-sessions/x_{ID}.jsonl")
        ));
        assert!(check("vim", AccountHome, "a", ID).is_err());
        let one = format!("projects/key/{ID}.jsonl");
        assert!(
            check_manifest(
                "claude-code",
                [
                    (AccountHome, one.as_str()),
                    (AccountHome, "projects/key/memory/MEMORY.md")
                ],
                ID
            )
            .is_ok()
        );
        assert!(
            check_manifest(
                "claude-code",
                [
                    (AccountHome, one.as_str()),
                    (
                        AccountHome,
                        "projects/-Users-someone-other-repo/memory/MEMORY.md"
                    )
                ],
                ID
            )
            .is_err(),
            "a second project directory is another project's"
        );
        assert!(check_manifest("claude-code", [(AccountHome, "settings.json")], ID).is_err());
        assert!(check("stub", AccountHome, &format!("sessions/{ID}.jsonl"), "../x").is_err());
    }
}
