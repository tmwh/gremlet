//! The member's own harness configuration must not change (S4, S5). Snapshot it before and after.
//! Credential stores are never opened: only their size and modification time are compared.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::bundle::sha256_hex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnerKind {
    /// Configuration a person edits: settings, agents, MCP servers, plugins, hooks. Hashed.
    Config,
    /// Holds a login. Never read; size and modification time only.
    CredentialStore,
    /// Caches, logs, and databases the harness rewrites on every start. Listed, not judged.
    Volatile,
}

#[derive(Debug, Clone)]
pub struct OwnerPath {
    pub path: PathBuf,
    pub kind: OwnerKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub kind: OwnerKind,
    pub size: u64,
    pub mtime_ns: u128,
    pub sha256: Option<String>,
}

pub type Snapshot = BTreeMap<PathBuf, Entry>;

const MAX_FILES: usize = 20_000;
const MAX_HASHED: u64 = 8 * 1024 * 1024;

fn visit(path: &Path, kind: OwnerKind, out: &mut Snapshot) {
    if out.len() >= MAX_FILES {
        return;
    }
    let Ok(meta) = std::fs::symlink_metadata(path) else { return };
    if meta.file_type().is_symlink() {
        return;
    }
    if meta.is_dir() {
        let Ok(read) = std::fs::read_dir(path) else { return };
        let mut children: Vec<PathBuf> = read.filter_map(|e| e.ok()).map(|e| e.path()).collect();
        children.sort();
        for child in children {
            visit(&child, kind, out);
        }
        return;
    }
    let mtime_ns = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
    let sha256 = if kind == OwnerKind::Config && meta.len() <= MAX_HASHED { std::fs::read(path).ok().map(|b| sha256_hex(&b)) } else { None };
    out.insert(path.to_path_buf(), Entry { kind, size: meta.len(), mtime_ns, sha256 });
}

/// Later entries win where paths overlap, so list a directory first and its exceptions after it.
pub fn snapshot(paths: &[OwnerPath]) -> Snapshot {
    let mut out = Snapshot::new();
    for p in paths {
        let mut part = Snapshot::new();
        visit(&p.path, p.kind, &mut part);
        out.extend(part);
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Change {
    pub path: PathBuf,
    pub kind: OwnerKind,
    /// created | removed | content | touched
    pub change: String,
}

pub fn diff(before: &Snapshot, after: &Snapshot) -> Vec<Change> {
    let mut out = Vec::new();
    for (path, a) in after {
        match before.get(path) {
            None => out.push(Change { path: path.clone(), kind: a.kind, change: "created".into() }),
            Some(b) if b == a => {}
            Some(b) => {
                let content = match (&b.sha256, &a.sha256) {
                    (Some(x), Some(y)) => x != y,
                    _ => b.size != a.size,
                };
                out.push(Change { path: path.clone(), kind: a.kind, change: if content { "content" } else { "touched" }.into() });
            }
        }
    }
    for (path, b) in before {
        if !after.contains_key(path) {
            out.push(Change { path: path.clone(), kind: b.kind, change: "removed".into() });
        }
    }
    out
}
