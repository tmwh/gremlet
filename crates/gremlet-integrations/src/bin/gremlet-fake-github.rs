//! The fake GitHub as a process, for the browser suite: prints its address as one JSON line
//! and serves until it is stopped.

use gremlet_integrations::testing::FakeGitHub;

#[tokio::main]
async fn main() {
    let fake = FakeGitHub::start().await;
    println!("{}", serde_json::json!({ "url": fake.urls().web.as_str() }));
    let _ = tokio::signal::ctrl_c().await;
}
