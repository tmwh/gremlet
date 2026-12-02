//! US-01.2: a missing or malformed setting stops the server at startup with a message that
//! names the variable and the expected form, and the file and the environment give the same
//! result. The server stops before it reads the database, so no database is needed.

use std::path::Path;
use std::process::{Command, Output};

const CLEARED: [&str; 4] = [
    "DATABASE_URL",
    "PORT",
    "GREMLET_CONFIG",
    "GREMLET_MASTER_KEY",
];

fn server(directory: &Path, configure: impl FnOnce(&mut Command)) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_gremlet-server"));
    command
        .current_dir(directory)
        .env("DATABASE_URL", "postgres://u:p@127.0.0.1:1/db");
    for (name, _) in std::env::vars() {
        if name.starts_with("GREMLET_") || CLEARED.contains(&name.as_str()) {
            command.env_remove(name);
        }
    }
    command.env("DATABASE_URL", "postgres://u:p@127.0.0.1:1/db");
    configure(&mut command);
    command.output().expect("runs the server")
}

fn refusal(output: &Output) -> String {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn us_01_2_a_malformed_port_names_the_variable_and_the_form_from_the_environment_and_the_file() {
    let directory = tempfile::tempdir().expect("a directory");
    let from_environment = refusal(&server(directory.path(), |command| {
        command.env("GREMLET_PORT", "eighty");
    }));
    let file = directory.path().join("gremlet.toml");
    std::fs::write(&file, "port = \"eighty\"\n").expect("writes the file");
    let from_file = refusal(&server(directory.path(), |command| {
        command.arg("--config").arg(&file);
    }));
    for message in [&from_environment, &from_file] {
        assert!(message.contains("GREMLET_PORT"), "{message}");
        assert!(
            message.contains("a port number from 1 to 65535"),
            "{message}"
        );
        assert!(
            !message.contains("eighty"),
            "the value is not repeated: {message}"
        );
    }
    assert_eq!(
        from_environment, from_file,
        "the file and the environment read the same"
    );
}

#[test]
fn us_01_2_a_missing_database_url_and_a_missing_master_key_are_named() {
    let directory = tempfile::tempdir().expect("a directory");
    let message = refusal(&server(directory.path(), |command| {
        command.env_remove("DATABASE_URL");
    }));
    assert!(message.contains("DATABASE_URL"), "{message}");
    assert!(
        message.contains("postgres://user:password@host:5432/database"),
        "{message}"
    );

    let message = refusal(&server(directory.path(), |_| {}));
    assert!(message.contains("GREMLET_MASTER_KEY"), "{message}");
    assert!(message.contains("openssl rand -base64 32"), "{message}");
}

#[test]
fn us_01_2_a_bad_database_url_and_a_bad_master_key_never_repeat_the_secret() {
    let directory = tempfile::tempdir().expect("a directory");
    let message = refusal(&server(directory.path(), |command| {
        command.env("DATABASE_URL", "mysql://root:hunter2@db/gremlet");
    }));
    assert!(message.contains("DATABASE_URL"), "{message}");
    assert!(
        message.contains("postgres://user:password@host:5432/database"),
        "{message}"
    );
    assert!(!message.contains("hunter2"), "{message}");

    let message = refusal(&server(directory.path(), |command| {
        command.env("GREMLET_MASTER_KEY", "short-marker");
    }));
    assert!(message.contains("master key is malformed"), "{message}");
    assert!(!message.contains("short-marker"), "{message}");
}

#[test]
fn us_01_2_an_unknown_setting_and_a_bad_value_of_another_kind_are_named() {
    let directory = tempfile::tempdir().expect("a directory");
    let message = refusal(&server(directory.path(), |command| {
        command.env("GREMLET_LOG_FORMAT", "xml");
    }));
    assert!(message.contains("GREMLET_LOG_FORMAT"), "{message}");
    assert!(message.contains("json or text"), "{message}");

    let message = refusal(&server(directory.path(), |command| {
        command.env("GREMLET_PROT", "8080");
    }));
    assert!(message.contains("GREMLET_PROT"), "{message}");
    assert!(message.contains("the settings are"), "{message}");
}

#[test]
fn us_01_2_empty_github_settings_read_as_not_set() {
    let directory = tempfile::tempdir().expect("a directory");
    let message = refusal(&server(directory.path(), |command| {
        command
            .env("GREMLET_PUBLIC_URL", "")
            .env("GREMLET_GITHUB_URL", "")
            .env("GREMLET_GITHUB_API_URL", "");
    }));
    assert!(message.contains("GREMLET_MASTER_KEY"), "{message}");
    assert!(!message.to_lowercase().contains("github"), "{message}");
}
