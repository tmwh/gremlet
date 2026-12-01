//! The fake GitHub as a process, for the browser suite: with `--seed <file>`, first creates the
//! repositories, branches, and pull requests the JSON file describes
//! (`gremlet_integrations::testing::Seed`); then prints its address and the pull requests it
//! opened as one JSON line and serves until it is stopped.

use gremlet_integrations::testing::{FakeGitHub, Seed};

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let seed = match (args.next().as_deref(), args.next()) {
        (None, _) => Seed::default(),
        (Some("--seed"), Some(path)) => {
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("the seed {path} cannot be read: {error}"));
            serde_json::from_str(&text)
                .unwrap_or_else(|error| panic!("the seed {path} is not a seed: {error}"))
        }
        _ => panic!("usage: gremlet-fake-github [--seed <file.json>]"),
    };
    let fake = FakeGitHub::start().await;
    let pulls = fake.seed(&seed);
    println!(
        "{}",
        serde_json::json!({ "url": fake.urls().web.as_str(), "pulls": pulls })
    );
    let _ = tokio::signal::ctrl_c().await;
}
