fn main() {
    let commands = &[
        "get_instance_url",
        "set_instance_url",
        "worker_status",
        "start_pairing",
        "cancel_pairing",
        "api_token",
        "store_api_token",
        "clear_api_token",
        "report_attention",
        "quit_app",
    ];
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(commands)),
    )
    .expect("failed to run the Tauri build script");
}
