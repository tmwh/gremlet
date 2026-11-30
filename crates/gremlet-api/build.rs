//! Embeds the web app (WEB-1): every file of apps/web/dist when it has been built,
//! otherwise a placeholder page, so the server builds without the TypeScript
//! toolchain. The files become a table of `include_bytes!` in OUT_DIR.

use std::fmt::Write;
use std::path::{Path, PathBuf};

fn main() {
    let manifest =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    let web = manifest.join("../../apps/web");
    let built = web.join("dist");
    println!("cargo::rerun-if-changed=web-placeholder");
    let root = if built.join("index.html").is_file() {
        println!("cargo::rerun-if-changed={}", built.display());
        built
    } else {
        println!("cargo::rerun-if-changed={}", web.display());
        manifest.join("web-placeholder")
    };
    let root = root.canonicalize().expect("the web directory exists");

    let mut files = Vec::new();
    collect(&root, &mut files);
    files.sort();
    let mut table = String::from("pub static ASSETS: &[(&str, &[u8])] = &[\n");
    for file in &files {
        let name = file
            .strip_prefix(&root)
            .expect("a collected file is under the root")
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        writeln!(
            table,
            "    ({name:?}, include_bytes!({:?})),",
            file.display().to_string()
        )
        .expect("writing to a string succeeds");
    }
    table.push_str("];\n");
    std::fs::write(out.join("web_assets.rs"), table).expect("OUT_DIR is writable");
}

fn collect(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory).expect("the web directory is readable") {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            collect(&path, files);
        } else {
            files.push(path);
        }
    }
}
