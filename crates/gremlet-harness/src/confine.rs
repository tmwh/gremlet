//! The seam through which a run's writes are confined (section 7.7). A reader's run carries a
//! [`Confinement`]; the adapter applies it to the harness launch with [`confine`] and keeps the
//! harness's own sandbox off, because a sandbox cannot be applied inside another. The OS
//! sandbox itself (`sandbox-exec` on macOS) is the worker's: it implements `Confinement`.

use std::path::{Path, PathBuf};

use crate::error::Result;
use crate::runtime::ProcessSpec;

/// What a confined run may not write, where it writes instead, and the wrapper that makes the
/// operating system enforce it on the harness and every process it starts.
pub trait Confinement: Send + Sync {
    /// Paths no process of the run may write under: the reader copy.
    fn read_only(&self) -> &[PathBuf];
    /// The run's writable scratch directory, outside the read-only paths.
    fn scratch(&self) -> &Path;
    /// The launch of `spec` under the operating system's confinement.
    fn wrap(&self, spec: ProcessSpec) -> Result<ProcessSpec>;
}

/// The harness launch for a run: unchanged without a confinement; otherwise with temporary files
/// in the scratch directory and wrapped by the confinement.
pub fn confine(
    mut spec: ProcessSpec,
    confinement: Option<&dyn Confinement>,
) -> Result<ProcessSpec> {
    let Some(confinement) = confinement else {
        return Ok(spec);
    };
    spec.env
        .insert("TMPDIR".into(), confinement.scratch().display().to_string());
    confinement.wrap(spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Prefix {
        read_only: Vec<PathBuf>,
        scratch: PathBuf,
    }

    impl Confinement for Prefix {
        fn read_only(&self) -> &[PathBuf] {
            &self.read_only
        }

        fn scratch(&self) -> &Path {
            &self.scratch
        }

        fn wrap(&self, spec: ProcessSpec) -> Result<ProcessSpec> {
            let mut args = vec![
                self.read_only[0].display().to_string(),
                spec.program.display().to_string(),
            ];
            args.extend(spec.args);
            Ok(ProcessSpec {
                program: PathBuf::from("/opt/confine"),
                args,
                ..spec
            })
        }
    }

    #[test]
    fn a_launch_without_confinement_is_unchanged() {
        let spec = ProcessSpec {
            program: PathBuf::from("/opt/h"),
            args: vec!["run".into()],
            ..Default::default()
        };
        assert_eq!(confine(spec.clone(), None).unwrap(), spec);
    }

    #[test]
    fn a_confined_launch_is_wrapped_and_writes_temporary_files_to_scratch() {
        let c = Prefix {
            read_only: vec![PathBuf::from("/copies/r1")],
            scratch: PathBuf::from("/scratch/r1"),
        };
        let spec = ProcessSpec {
            program: PathBuf::from("/opt/h"),
            args: vec!["run".into()],
            ..Default::default()
        };
        let out = confine(spec, Some(&c)).unwrap();
        assert_eq!(out.program, PathBuf::from("/opt/confine"));
        assert_eq!(out.args, ["/copies/r1", "/opt/h", "run"]);
        assert_eq!(
            out.env.get("TMPDIR").map(String::as_str),
            Some("/scratch/r1")
        );
    }
}
