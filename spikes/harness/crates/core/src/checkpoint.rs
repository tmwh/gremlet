//! Workspace checkpoints with a shadow git directory (section 6.5, ADR-0012), reduced to a plain
//! folder workspace: `git add -A` into a repository whose git directory lives outside the
//! workspace, one commit per checkpoint, and a `git bundle` to carry it. Hooks never run.

use std::path::Path;
use std::process::Command;

use anyhow::{bail, Context, Result};

fn git(shadow: &Path, work_tree: Option<&Path>, args: &[&str]) -> Result<String> {
    let mut cmd = Command::new("git");
    cmd.arg("--git-dir").arg(shadow);
    if let Some(wt) = work_tree {
        cmd.arg("--work-tree").arg(wt);
    }
    cmd.args(["-c", "core.hooksPath=/dev/null", "-c", "user.name=gremlet-checkpoint", "-c", "user.email=checkpoint@gremlet.invalid", "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"]);
    cmd.args(args);
    cmd.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_SYSTEM", "/dev/null");
    let out = cmd.output().context("run git")?;
    if !out.status.success() {
        bail!("git {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Commit the workspace's current tree into the shadow repository and write a bundle of it.
/// Returns the checkpoint's commit id.
pub fn create(workspace: &Path, shadow: &Path, bundle_out: &Path) -> Result<String> {
    if !shadow.join("HEAD").exists() {
        std::fs::create_dir_all(shadow)?;
        git(shadow, None, &["init", "--bare", "--quiet", "--initial-branch=checkpoints"])?;
    }
    git(shadow, Some(workspace), &["add", "-A"])?;
    git(shadow, Some(workspace), &["commit", "--quiet", "--allow-empty", "-m", "checkpoint"])?;
    let head = git(shadow, None, &["rev-parse", "HEAD"])?;
    git(shadow, None, &["bundle", "create", "--quiet", &bundle_out.to_string_lossy(), "checkpoints"])?;
    Ok(head)
}

/// Check the checkpoint's tree out over the workspace root, with a shadow repository of its own.
pub fn restore(bundle: &Path, workspace: &Path, shadow: &Path) -> Result<String> {
    std::fs::create_dir_all(workspace)?;
    if !shadow.join("HEAD").exists() {
        std::fs::create_dir_all(shadow)?;
        git(shadow, None, &["init", "--bare", "--quiet", "--initial-branch=checkpoints"])?;
    }
    git(shadow, None, &["fetch", "--quiet", "--force", &bundle.to_string_lossy(), "checkpoints:checkpoints"])?;
    git(shadow, Some(workspace), &["checkout", "--quiet", "--force", "checkpoints", "--", "."])?;
    git(shadow, None, &["rev-parse", "checkpoints"])
}
