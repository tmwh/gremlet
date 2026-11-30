//! Session bundles (section 6.1, ADR-0010), reduced to what the spike needs: copy the files the
//! adapter's layout names into a directory with a manifest, and compare two manifests.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::contract::{Bundle, BundleFile, BundleRoot, Origin, SessionCx, SessionLayout};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestFile {
    #[serde(flatten)]
    pub file: BundleFile,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub origin: Origin,
    pub files: Vec<ManifestFile>,
    pub left_out: Vec<String>,
    /// Test oracles travelling with the bundle. The platform would know none of this.
    #[serde(default)]
    pub oracle: BTreeMap<String, String>,
    #[serde(default)]
    pub history: Vec<String>,
}

pub fn root_path(cx: &SessionCx, root: BundleRoot) -> &Path {
    match root {
        BundleRoot::AccountHome => &cx.account.home,
        BundleRoot::Meta => &cx.meta_dir,
    }
}

pub fn source_path(cx: &SessionCx, file: &BundleFile) -> PathBuf {
    root_path(cx, file.root).join(&file.rel)
}

fn root_dir_name(root: BundleRoot) -> &'static str {
    match root {
        BundleRoot::AccountHome => "account_home",
        BundleRoot::Meta => "meta",
    }
}

/// The bytes a sync would capture: a line-delimited file is cut at its last newline (section 6.2).
fn captured_bytes(path: &Path, line_delimited: bool) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?.read_to_end(&mut bytes)?;
    if line_delimited {
        match bytes.iter().rposition(|b| *b == b'\n') {
            Some(i) => bytes.truncate(i + 1),
            None => bytes.clear(),
        }
    }
    Ok(bytes)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Describe the session's files as they are now, without copying them.
pub fn snapshot(cx: &SessionCx, layout: &SessionLayout) -> Result<Vec<ManifestFile>> {
    let mut out = Vec::new();
    for file in &layout.files {
        let bytes = captured_bytes(&source_path(cx, file), file.line_delimited)?;
        out.push(ManifestFile { file: file.clone(), size: bytes.len() as u64, sha256: sha256_hex(&bytes) });
    }
    Ok(out)
}

/// Copy the files the layout names into `out/files/...` and write `out/manifest.json`.
pub fn export(cx: &SessionCx, layout: &SessionLayout, origin: Origin, oracle: BTreeMap<String, String>, history: Vec<String>, out: &Path) -> Result<Manifest> {
    let mut files = Vec::new();
    for file in &layout.files {
        let bytes = captured_bytes(&source_path(cx, file), file.line_delimited)?;
        let target = out.join("files").join(root_dir_name(file.root)).join(&file.rel);
        std::fs::create_dir_all(target.parent().unwrap())?;
        std::fs::write(&target, &bytes)?;
        files.push(ManifestFile { file: file.clone(), size: bytes.len() as u64, sha256: sha256_hex(&bytes) });
    }
    let manifest = Manifest { origin, files, left_out: layout.left_out.clone(), oracle, history };
    std::fs::write(out.join("manifest.json"), serde_json::to_vec_pretty(&manifest)?)?;
    Ok(manifest)
}

pub fn load(dir: &Path) -> Result<(Bundle, Manifest)> {
    let manifest: Manifest = serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).context("read manifest.json")?)?;
    let bundle = Bundle { dir: dir.to_path_buf(), origin: manifest.origin.clone(), files: manifest.files.iter().map(|f| f.file.clone()).collect() };
    for f in &manifest.files {
        let bytes = std::fs::read(bundle.path_of(&f.file))?;
        anyhow::ensure!(sha256_hex(&bytes) == f.sha256, "bundle file {} does not match its manifest hash", f.file.rel.display());
    }
    Ok((bundle, manifest))
}

/// The default import for a harness whose files resume from where they were: copy every bundle
/// file to the same relative path under the target's roots. Returns the files written.
pub fn place_verbatim(bundle: &Bundle, cx: &SessionCx) -> Result<Vec<PathBuf>> {
    let mut written = Vec::new();
    for file in &bundle.files {
        let target = source_path(cx, file);
        std::fs::create_dir_all(target.parent().unwrap())?;
        std::fs::copy(bundle.path_of(file), &target)?;
        written.push(target);
    }
    Ok(written)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileChange {
    pub root: BundleRoot,
    pub rel: PathBuf,
    /// new | unchanged | appended | rewritten | removed
    pub change: String,
    pub old_size: u64,
    pub new_size: u64,
}

/// Compare the session's files now with an earlier manifest: did the session keep growing, and
/// did the files that claim to be append-only only append?
pub fn changes_since(cx: &SessionCx, layout: &SessionLayout, before: &[ManifestFile]) -> Result<Vec<FileChange>> {
    let mut out = Vec::new();
    let key = |f: &BundleFile| (f.root, f.rel.clone());
    let old: BTreeMap<_, _> = before.iter().map(|f| (key(&f.file), f)).collect();
    for file in &layout.files {
        let bytes = captured_bytes(&source_path(cx, file), file.line_delimited)?;
        let change = match old.get(&key(file)) {
            None => ("new", 0),
            Some(o) if o.sha256 == sha256_hex(&bytes) => ("unchanged", o.size),
            Some(o) if (o.size as usize) <= bytes.len() && sha256_hex(&bytes[..o.size as usize]) == o.sha256 => ("appended", o.size),
            Some(o) => ("rewritten", o.size),
        };
        out.push(FileChange { root: file.root, rel: file.rel.clone(), change: change.0.into(), old_size: change.1, new_size: bytes.len() as u64 });
    }
    let now: std::collections::BTreeSet<_> = layout.files.iter().map(key).collect();
    for o in before {
        if !now.contains(&key(&o.file)) {
            out.push(FileChange { root: o.file.root, rel: o.file.rel.clone(), change: "removed".into(), old_size: o.size, new_size: 0 });
        }
    }
    Ok(out)
}
