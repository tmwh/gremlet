//! US-28.1: pulling a new version and restarting runs the migrations by itself, rows written by
//! the previous version are still there, and the newest migrations reverse cleanly (INS-4). The
//! previous version is the schema before the three newest migrations. Every migration reverting to
//! the schema before it is proved for all of them by `gremlet-db::migrations`. The migrations are
//! read from the database crate's directory, the same files the server embeds; only the platform's
//! operations crate may depend on the database crate.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, PgPool};

const KEY: &str = "WlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlo=";
const MARKER: &str = "018f0000-0000-7000-8000-000000000001";

fn start(url: &str, port: u16) -> Child {
    Command::new(env!("CARGO_BIN_EXE_gremlet-server"))
        .env_clear()
        .env("DATABASE_URL", url)
        .env("GREMLET_MASTER_KEY", KEY)
        .env("GREMLET_HOST", "127.0.0.1")
        .env("GREMLET_PORT", port.to_string())
        .env(
            "GREMLET_BLOB_DIRECTORY",
            std::env::temp_dir().join(format!("gremlet-upgrade-{port}")),
        )
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("starts the server")
}

fn healthy(port: u16) -> bool {
    let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else {
        return false;
    };
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok();
    stream
        .write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .ok();
    let mut response = String::new();
    stream.read_to_string(&mut response).ok();
    response.starts_with("HTTP/1.1 200")
}

fn wait_healthy(server: &mut Child, port: u16) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !healthy(port) {
        assert!(
            server.try_wait().expect("polls the server").is_none(),
            "the server exited before it answered /healthz"
        );
        assert!(
            Instant::now() < deadline,
            "the server did not answer /healthz"
        );
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn free_port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0))
        .expect("a free port")
        .local_addr()
        .expect("an address")
        .port()
}

async fn applied(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE success")
        .fetch_one(pool)
        .await
        .expect("the migration ledger can be read")
}

async fn marker_survives(pool: &PgPool) -> bool {
    sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM app_user WHERE id = $1::uuid AND name = 'Written by the previous version')",
    )
    .bind(MARKER)
    .fetch_one(pool)
    .await
    .expect("the marker can be read")
}

#[tokio::test]
async fn us_28_1_a_restart_on_a_new_version_migrates_by_itself_and_the_newest_migrations_reverse() {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        assert!(
            std::env::var_os("CI").is_none(),
            "DATABASE_URL must be set in CI"
        );
        eprintln!("DATABASE_URL is not set; skipping");
        return;
    };
    let admin: PgConnectOptions = url.parse().expect("DATABASE_URL is a Postgres URL");
    let name = format!("gremlet_upgrade_{}_{}", std::process::id(), free_port());
    let mut connection = admin
        .connect()
        .await
        .expect("Postgres accepts a connection");
    sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}")))
        .execute(&mut connection)
        .await
        .expect("a test database can be created");
    let database_url = format!(
        "{}/{name}",
        url.split_once('?')
            .map_or(url.as_str(), |(base, _)| base)
            .rsplit_once('/')
            .map_or(url.as_str(), |(server, _)| server)
    );
    let pool = &PgPoolOptions::new()
        .max_connections(2)
        .connect_with(admin.clone().database(&name))
        .await
        .expect("the test database accepts connections");
    let migrator = Migrator::new(std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../gremlet-db/migrations"
    )))
    .await
    .expect("the migrations can be read");
    let versions: Vec<i64> = migrator
        .iter()
        .filter(|migration| !migration.migration_type.is_down_migration())
        .map(|migration| migration.version)
        .collect();
    let previous = versions[versions.len() - 4];
    migrator
        .run_to(previous, pool)
        .await
        .expect("the previous version's schema applies");
    let before = applied(pool).await;
    assert_eq!(before as usize, versions.len() - 3);
    sqlx::query(
        "INSERT INTO app_user (id, email, name) VALUES ($1::uuid, 'upgrade@example.test', 'Written by the previous version')",
    )
    .bind(MARKER)
    .execute(pool)
    .await
    .expect("the previous version wrote a row");

    let port = free_port();
    let mut server = start(&database_url, port);
    wait_healthy(&mut server, port);
    assert_eq!(
        applied(pool).await as usize,
        versions.len(),
        "the new version migrated by itself"
    );
    assert!(marker_survives(pool).await, "the row survives the upgrade");
    server.kill().expect("stops the server");
    server.wait().ok();

    migrator
        .undo(pool, previous)
        .await
        .expect("the newest migrations reverse");
    assert_eq!(
        applied(pool).await,
        before,
        "the schema is the previous version's again"
    );
    assert!(marker_survives(pool).await, "the row survives the reversal");

    let mut server = start(&database_url, port);
    wait_healthy(&mut server, port);
    assert_eq!(
        applied(pool).await as usize,
        versions.len(),
        "and migrates forward again"
    );
    server.kill().expect("stops the server");
    server.wait().ok();
    pool.close().await;
    sqlx::query(AssertSqlSafe(format!(
        "DROP DATABASE IF EXISTS {name} WITH (FORCE)"
    )))
    .execute(&mut connection)
    .await
    .expect("the test database can be dropped");
    connection.close().await.ok();
}
