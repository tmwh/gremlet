//! The OS sandbox around a reader's harness on a personal computer (section 7.7, spike S13): on
//! macOS, `sandbox-exec` with a profile that allows everything but writes under the reader
//! copies and the worker's other repositories and workspaces. Every process the harness starts
//! inherits it, so the edit tool, the shell, git, a build tool's child process, and a subagent
//! are refused alike, while the run's own workspace and scratch path stay writable.

use std::path::{Path, PathBuf};

use gremlet_harness::confine::Confinement;
use gremlet_harness::{ProcessSpec, Result};

/// The sandbox launcher on macOS.
pub const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

/// A reader's confinement under `sandbox-exec`.
#[derive(Debug, Clone)]
pub struct Seatbelt {
    /// The reader copies: never writable.
    read_only: Vec<PathBuf>,
    /// The worker's repositories and workspaces: not writable except under `writable`.
    guarded: Vec<PathBuf>,
    /// The run's own workspace and scratch path.
    writable: Vec<PathBuf>,
    scratch: PathBuf,
}

impl Seatbelt {
    /// Whether this machine has the sandbox.
    pub fn available() -> bool {
        cfg!(target_os = "macos") && Path::new(SANDBOX_EXEC).is_file()
    }

    /// Writes are refused under `read_only` and under `guarded` outside `writable`; temporary
    /// files go to `scratch`. Paths are resolved first, because the sandbox matches the resolved
    /// path of every write.
    pub fn new(
        read_only: Vec<PathBuf>,
        guarded: Vec<PathBuf>,
        writable: Vec<PathBuf>,
        scratch: PathBuf,
    ) -> Self {
        let resolve = |paths: Vec<PathBuf>| -> Vec<PathBuf> {
            paths
                .into_iter()
                .map(|path| std::fs::canonicalize(&path).unwrap_or(path))
                .collect()
        };
        let scratch = std::fs::canonicalize(&scratch).unwrap_or(scratch);
        let mut writable = resolve(writable);
        writable.push(scratch.clone());
        Self {
            read_only: resolve(read_only),
            guarded: resolve(guarded),
            writable,
            scratch,
        }
    }

    /// The sandbox profile. The last rule that matches a write decides it.
    pub fn profile(&self) -> String {
        let rule = |verb: &str, paths: &[PathBuf]| -> String {
            if paths.is_empty() {
                return String::new();
            }
            let subpaths: Vec<String> = paths
                .iter()
                .map(|path| format!("(subpath {})", quote(path)))
                .collect();
            format!("({verb} file-write* {})", subpaths.join(" "))
        };
        format!(
            "(version 1)(allow default){}{}{}",
            rule("deny", &self.guarded),
            rule("allow", &self.writable),
            rule("deny", &self.read_only)
        )
    }
}

fn quote(path: &Path) -> String {
    let text = path.display().to_string();
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

impl Confinement for Seatbelt {
    fn read_only(&self) -> &[PathBuf] {
        &self.read_only
    }

    fn scratch(&self) -> &Path {
        &self.scratch
    }

    fn wrap(&self, spec: ProcessSpec) -> Result<ProcessSpec> {
        let mut args = vec![
            "-p".to_owned(),
            self.profile(),
            spec.program.display().to_string(),
        ];
        args.extend(spec.args);
        Ok(ProcessSpec {
            program: PathBuf::from(SANDBOX_EXEC),
            args,
            ..spec
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_profile_denies_the_copies_last_and_quotes_paths() {
        let seatbelt = Seatbelt::new(
            vec![PathBuf::from("/nonexistent/readers/a\"b")],
            vec![PathBuf::from("/nonexistent/ws")],
            vec![PathBuf::from("/nonexistent/ws/mine")],
            PathBuf::from("/nonexistent/scratch"),
        );
        assert_eq!(
            seatbelt.profile(),
            "(version 1)(allow default)\
             (deny file-write* (subpath \"/nonexistent/ws\"))\
             (allow file-write* (subpath \"/nonexistent/ws/mine\") (subpath \"/nonexistent/scratch\"))\
             (deny file-write* (subpath \"/nonexistent/readers/a\\\"b\"))"
        );
        let spec = seatbelt
            .wrap(ProcessSpec {
                program: PathBuf::from("/opt/h"),
                args: vec!["run".into()],
                ..Default::default()
            })
            .unwrap();
        assert_eq!(spec.program, PathBuf::from(SANDBOX_EXEC));
        assert_eq!(spec.args[0], "-p");
        assert_eq!(spec.args[2..], ["/opt/h".to_owned(), "run".to_owned()]);
    }
}
