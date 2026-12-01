//! Throwaway databases for tests. Each test gets its own database, created from
//! `DATABASE_URL`. Without `DATABASE_URL` the tests skip locally and fail in CI.

use std::str::FromStr;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, PgConnection};
use uuid::Uuid;

use crate::Db;

pub struct TestDatabase {
    pub db: Db,
    admin: PgConnectOptions,
    name: String,
}

impl TestDatabase {
    /// A new database with every migration applied, or `None` when there is no
    /// Postgres to use.
    pub async fn migrated() -> Option<Self> {
        let test = Self::empty().await?;
        test.db
            .migrate()
            .await
            .expect("migrations apply to a new database");
        Some(test)
    }

    /// A new database with nothing in it.
    pub async fn empty() -> Option<Self> {
        let Ok(url) = std::env::var("DATABASE_URL") else {
            assert!(
                std::env::var_os("CI").is_none(),
                "DATABASE_URL must be set in CI"
            );
            eprintln!("DATABASE_URL is not set; skipping");
            return None;
        };
        let admin = PgConnectOptions::from_str(&url).expect("DATABASE_URL is a Postgres URL");
        let name = format!("gremlet_test_{}", Uuid::now_v7().simple());
        let mut conn = admin
            .connect()
            .await
            .expect("Postgres accepts a connection");
        sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&mut conn)
            .await
            .expect("a test database can be created");
        conn.close().await.ok();
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(admin.clone().database(&name))
            .await
            .expect("the test database accepts connections");
        Some(Self {
            db: Db::from_pool(pool),
            admin,
            name,
        })
    }

    /// Makes a user an administrator of the instance, as the first-run setup makes its first
    /// person.
    pub async fn make_instance_admin(&self, user_id: Uuid) {
        sqlx::query("UPDATE app_user SET is_instance_admin = true WHERE id = $1")
            .bind(user_id)
            .execute(self.db.pool())
            .await
            .expect("an instance administrator");
    }

    /// Makes a worker the personal worker of a member, as enrolling it with a personal token does.
    pub async fn make_personal(&self, worker_id: Uuid, member_id: Uuid) {
        sqlx::query("UPDATE worker SET owner_member_id = $2 WHERE id = $1")
            .bind(worker_id)
            .bind(member_id)
            .execute(self.db.pool())
            .await
            .expect("a personal worker");
    }

    /// The URL of this database, for a second connection pool or another process.
    pub fn url(&self) -> String {
        let url = std::env::var("DATABASE_URL").expect("DATABASE_URL is set");
        let (base, query) = url
            .split_once('?')
            .map_or((url.as_str(), None), |(b, q)| (b, Some(q)));
        let server = base.rsplit_once('/').map_or(base, |(server, _)| server);
        match query {
            Some(query) => format!("{server}/{}?{query}", self.name),
            None => format!("{server}/{}", self.name),
        }
    }

    /// Drops the database. A test that panics leaves its database behind.
    pub async fn drop(self) {
        self.db.close().await;
        let mut conn: PgConnection = self
            .admin
            .connect()
            .await
            .expect("Postgres accepts a connection");
        sqlx::query(AssertSqlSafe(format!(
            "DROP DATABASE IF EXISTS {} WITH (FORCE)",
            self.name
        )))
        .execute(&mut conn)
        .await
        .expect("the test database can be dropped");
    }
}
