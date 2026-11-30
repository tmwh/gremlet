//! Writes `openapi.json` and `tools.json` from the operation registry into the
//! directory given as the only argument: `just generate` runs it on `api/`.

use std::path::PathBuf;
use std::process::ExitCode;

use gremlet_ops::Registry;
use gremlet_ops::schema;

fn main() -> ExitCode {
    let Some(directory) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: gremlet-api-docs <directory>");
        return ExitCode::from(2);
    };
    let registry = Registry::standard();
    for (name, document) in [
        ("openapi.json", schema::openapi(&registry)),
        ("tools.json", schema::tools(&registry)),
    ] {
        let path = directory.join(name);
        if let Err(error) = std::fs::write(&path, schema::render(&document)) {
            eprintln!("cannot write {}: {error}", path.display());
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
