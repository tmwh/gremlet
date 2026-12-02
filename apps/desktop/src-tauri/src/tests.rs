//! The IPC surface through Tauri's mock runtime, and the files that scope it.

use crate::*;
use gremlet_desktop_host::{DesktopHost, Paths};
use gremlet_worker::RunOptions;
use serde_json::{Value, json};
use tauri::test::INVOKE_KEY;
use tauri::webview::InvokeRequest;
use tauri::{WebviewWindowBuilder, ipc::InvokeBody};

fn call(
    window: &tauri::WebviewWindow<tauri::test::MockRuntime>,
    command: &str,
    body: Value,
) -> Result<Value, Value> {
    call_from(window, "tauri://localhost", command, body)
}

fn call_from(
    window: &tauri::WebviewWindow<tauri::test::MockRuntime>,
    origin: &str,
    command: &str,
    body: Value,
) -> Result<Value, Value> {
    tauri::test::get_ipc_response(
        window,
        InvokeRequest {
            cmd: command.into(),
            callback: tauri::ipc::CallbackFn(0),
            error: tauri::ipc::CallbackFn(1),
            url: origin.parse().expect("url"),
            body: InvokeBody::Json(body),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        },
    )
    .map(|body| body.deserialize().expect("json"))
}

fn app(home: &std::path::Path) -> tauri::App<tauri::test::MockRuntime> {
    let host = DesktopHost::new(Paths::isolated(home), RunOptions::default()).expect("host");
    tauri::test::mock_builder()
        .manage(host)
        .manage(std::sync::Mutex::new(attention::Attention::default()))
        .manage(std::sync::Mutex::new(awake::Awake::new(awake::caffeinate)))
        .manage(tray::Shown::default())
        .invoke_handler(tauri::generate_handler![
            get_instance_url,
            set_instance_url,
            worker_status,
            start_pairing,
            cancel_pairing,
            api_token,
            store_api_token,
            clear_api_token,
            report_attention,
        ])
        .build(context())
        .expect("app")
}

#[test]
fn commands_save_the_instance_and_report_the_worker() {
    let home = tempfile::tempdir().expect("tempdir");
    let app = app(home.path());
    let window = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("window");

    assert_eq!(
        call(&window, "get_instance_url", json!({})),
        Ok(Value::Null)
    );
    assert!(
        call(
            &window,
            "set_instance_url",
            json!({ "url": "https://example.com/app" })
        )
        .is_err()
    );
    assert_eq!(
        call(
            &window,
            "set_instance_url",
            json!({ "url": " https://example.com/ " })
        ),
        Ok(json!("https://example.com"))
    );
    assert_eq!(
        call(&window, "get_instance_url", json!({})),
        Ok(json!("https://example.com"))
    );

    let status = call(&window, "worker_status", json!({})).expect("status");
    assert_eq!(status["phase"], "not_paired");
    assert_eq!(status["pairing"], Value::Null);

    assert_eq!(call(&window, "cancel_pairing", json!({})), Ok(Value::Null));
    assert!(call(&window, "not_a_command", json!({})).is_err());
}

#[test]
fn the_token_commands_keep_a_token_per_instance_outside_the_webview() {
    let home = tempfile::tempdir().expect("tempdir");
    let app = app(home.path());
    let window = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("window");

    assert_eq!(call(&window, "api_token", json!({})), Ok(Value::Null));
    assert!(call(&window, "store_api_token", json!({ "token": "t" })).is_err());

    call(
        &window,
        "set_instance_url",
        json!({ "url": "https://a.example" }),
    )
    .expect("set");
    call(&window, "store_api_token", json!({ "token": "token-a" })).expect("store");
    assert_eq!(call(&window, "api_token", json!({})), Ok(json!("token-a")));

    call(
        &window,
        "set_instance_url",
        json!({ "url": "https://b.example" }),
    )
    .expect("set");
    assert_eq!(call(&window, "api_token", json!({})), Ok(Value::Null));
    call(
        &window,
        "set_instance_url",
        json!({ "url": "https://a.example" }),
    )
    .expect("set");
    assert_eq!(call(&window, "api_token", json!({})), Ok(json!("token-a")));

    call(&window, "clear_api_token", json!({})).expect("clear");
    assert_eq!(call(&window, "api_token", json!({})), Ok(Value::Null));
    let settings = std::fs::read_to_string(home.path().join("desktop.json")).expect("settings");
    assert!(
        !settings.contains("token-a"),
        "the token is not in the settings file"
    );
}

#[test]
fn only_the_main_window_on_the_bundled_origin_may_call_commands() {
    let home = tempfile::tempdir().expect("tempdir");
    let app = app(home.path());
    let main = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("window");
    let other = WebviewWindowBuilder::new(&app, "other", Default::default())
        .build()
        .expect("window");

    let remote = call_from(
        &main,
        "https://evil.example.com",
        "get_instance_url",
        json!({}),
    );
    assert!(remote.is_err(), "a remote page got IPC: {remote:?}");
    let stranger = call(&other, "get_instance_url", json!({}));
    assert!(stranger.is_err(), "another window got IPC: {stranger:?}");
    assert!(call(&main, "get_instance_url", json!({})).is_ok());
}

#[test]
fn pairing_without_an_instance_fails_with_a_message() {
    let home = tempfile::tempdir().expect("tempdir");
    let app = app(home.path());
    let window = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("window");
    let error = call(&window, "start_pairing", json!({})).expect_err("no instance");
    assert!(error.as_str().is_some_and(|text| text.contains("instance")));
}

#[test]
fn the_attention_report_is_checked_before_it_is_used() {
    let home = tempfile::tempdir().expect("tempdir");
    let app = app(home.path());
    let window = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("window");
    let ask = |id: &str, key: &str, title: &str| json!({ "id": id, "key": key, "title": title });
    let report = |asks: Vec<Value>| json!({ "report": { "asks": asks, "count": 2, "working": 1 } });

    assert_eq!(
        call(
            &window,
            "report_attention",
            report(vec![ask("n1", "WEB-1", "Deploy?")])
        ),
        Ok(Value::Null)
    );
    assert!(
        call(
            &window,
            "report_attention",
            report(vec![ask("n1", "web 1", "x")])
        )
        .is_err()
    );
    assert!(
        call(
            &window,
            "report_attention",
            report(vec![ask("n1", "WEB-1", "x"); 6])
        )
        .is_err()
    );
    assert!(
        call(
            &window,
            "report_attention",
            json!({ "report": { "asks": [], "count": -1, "working": 0 } })
        )
        .is_err()
    );
    assert!(
        call(
            &window,
            "report_attention",
            json!({ "report": { "asks": "x" } })
        )
        .is_err()
    );
    let last = app.state::<std::sync::Mutex<attention::Attention>>();
    let last = last.lock().expect("state");
    assert_eq!(
        last.report().asks.len(),
        1,
        "a refused report changed nothing"
    );
}

fn read(path: &str) -> Value {
    let full = format!("{}/{path}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(full).expect("file")).expect("json")
}

#[test]
fn the_capability_is_scoped_to_the_main_window_and_the_allowlist() {
    let capability = read("capabilities/main.json");
    assert_eq!(capability["windows"], json!(["main"]));
    assert!(capability.get("webviews").is_none());
    assert!(
        capability.get("remote").is_none(),
        "no remote origin gets IPC"
    );
    assert_eq!(
        capability["permissions"],
        json!([
            "allow-get-instance-url",
            "allow-set-instance-url",
            "allow-worker-status",
            "allow-start-pairing",
            "allow-cancel-pairing",
            "allow-api-token",
            "allow-store-api-token",
            "allow-clear-api-token",
            "allow-report-attention",
            "allow-quit-app",
            "core:event:allow-listen",
            "core:event:allow-unlisten"
        ])
    );
}

#[test]
fn the_app_loads_only_its_bundled_build() {
    let config = read("tauri.conf.json");
    assert!(config["build"].get("devUrl").is_none());
    assert_eq!(config["build"]["frontendDist"], "../../web/dist");
    assert_eq!(config["app"]["withGlobalTauri"], false);
    assert_eq!(config["app"]["windows"], json!([]));
    assert_eq!(config["app"]["security"]["capabilities"], json!(["main"]));
    let csp = config["app"]["security"]["csp"].as_str().expect("csp");
    assert!(csp.contains("default-src 'self'") && csp.contains("frame-src 'none'"));
}
