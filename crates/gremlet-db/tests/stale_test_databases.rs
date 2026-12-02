//! The first test database a process creates drops the test databases that interrupted runs
//! left behind: old ones nobody is connected to. A young one stays. This file holds one test so
//! that its process creates no other test database first. A database with a connection is not
//! planted here: between its creation and the connection, the sweep of a test process running
//! beside this one would take it for a leftover.

use std::str::FromStr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gremlet_db::testing::TestDatabase;
use sqlx::postgres::PgConnectOptions;
use sqlx::{AssertSqlSafe, ConnectOptions, PgConnection};
use uuid::{NoContext, Timestamp, Uuid};

fn name(age: Duration) -> String {
    let at = SystemTime::now()
        .checked_sub(age)
        .expect("a time in the past")
        .duration_since(UNIX_EPOCH)
        .expect("a time after the epoch");
    let id = Uuid::new_v7(Timestamp::from_unix(
        NoContext,
        at.as_secs(),
        at.subsec_nanos(),
    ));
    format!("gremlet_test_{}", id.simple())
}

async fn exists(conn: &mut PgConnection, name: &str) -> bool {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1)")
        .bind(name)
        .fetch_one(conn)
        .await
        .expect("pg_database can be read")
}

#[tokio::test]
async fn old_test_databases_with_no_connection_are_dropped() {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        assert!(
            std::env::var_os("CI").is_none(),
            "DATABASE_URL must be set in CI"
        );
        eprintln!("DATABASE_URL is not set; skipping");
        return;
    };
    let mut conn = PgConnectOptions::from_str(&url)
        .expect("DATABASE_URL is a Postgres URL")
        .connect()
        .await
        .expect("Postgres accepts a connection");
    let (stale, young) = (name(Duration::from_secs(60 * 60)), name(Duration::ZERO));
    for name in [&stale, &young] {
        sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&mut conn)
            .await
            .expect("a database can be created");
    }

    let test = TestDatabase::empty().await.expect("DATABASE_URL is set");

    assert!(!exists(&mut conn, &stale).await, "the stale database stays");
    assert!(
        exists(&mut conn, &young).await,
        "the young database is dropped"
    );

    sqlx::query(AssertSqlSafe(format!("DROP DATABASE {young}")))
        .execute(&mut conn)
        .await
        .expect("a database can be dropped");
    test.drop().await;
}
