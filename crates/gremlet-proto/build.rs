//! Generates the prost types from proto/gremlet/worker/v1 with protox, a
//! protobuf compiler written in Rust, so that building needs no protoc.

use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?).join("../../proto");
    let dir = root.join("gremlet/worker/v1");
    println!("cargo:rerun-if-changed={}", dir.display());

    let mut files = Vec::new();
    for entry in std::fs::read_dir(&dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "proto") {
            println!("cargo:rerun-if-changed={}", path.display());
            files.push(path);
        }
    }
    files.sort();

    let descriptors = protox::compile(&files, [&root])?;
    prost_build::Config::new()
        .skip_debug([".gremlet.worker.v1.GitCredential"])
        .compile_fds(descriptors)?;
    Ok(())
}
