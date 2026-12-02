//! Throwaway databases for tests. Each test gets its own database, created from
//! `DATABASE_URL`. Without `DATABASE_URL` the tests skip locally and fail in CI.
//!
//! A test database is dropped when the test ends, also when it panics. The first test database
//! a process creates also drops what earlier runs left behind on the server: test databases
//! older than `STALE_AFTER` with no connection, from processes that were killed or interrupted.
//! Leftover databases are not free: the server keeps statistics for every table of every
//! database in shared memory.

use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, PgConnection};
use uuid::Uuid;

use crate::Db;

/// How old a test database with no connection must be before another test process drops it. A
/// live one is never without a connection after its first second: its pool keeps one open.
const STALE_AFTER: Duration = Duration::from_secs(60);

/// Whether this process has dropped the leftovers on the server yet.
static SWEPT: AtomicBool = AtomicBool::new(false);

pub struct TestDatabase {
    pub db: Db,
    admin: PgConnectOptions,
    name: String,
    dropped: bool,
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
        if !SWEPT.swap(true, Ordering::Relaxed) {
            sweep(&mut conn).await;
        }
        sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&mut conn)
            .await
            .expect("a test database can be created");
        conn.close().await.ok();
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .min_connections(1)
            .connect_with(admin.clone().database(&name))
            .await
            .expect("the test database accepts connections");
        Some(Self {
            db: Db::from_pool(pool),
            admin,
            name,
            dropped: false,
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

    /// Drops the database.
    pub async fn drop(mut self) {
        self.db.close().await;
        drop_database(&self.admin, &self.name)
            .await
            .expect("the test database can be dropped");
        self.dropped = true;
    }
}

impl Drop for TestDatabase {
    /// Drops the database of a test that panicked or ended without `drop`, on a thread of its
    /// own, because the test's runtime may be the one unwinding.
    fn drop(&mut self) {
        if self.dropped {
            return;
        }
        let (admin, name) = (self.admin.clone(), self.name.clone());
        std::thread::spawn(move || {
            if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                runtime.block_on(drop_database(&admin, &name)).ok();
            }
        })
        .join()
        .ok();
    }
}

async fn drop_database(admin: &PgConnectOptions, name: &str) -> Result<(), sqlx::Error> {
    let mut conn: PgConnection = admin.connect().await?;
    sqlx::query(AssertSqlSafe(format!(
        "DROP DATABASE IF EXISTS {name} WITH (FORCE)"
    )))
    .execute(&mut conn)
    .await?;
    conn.close().await
}

/// Drops the test databases that earlier runs left behind: those older than `STALE_AFTER`, by
/// the time in their name, that nobody is connected to. One that someone connects to meanwhile
/// stays.
async fn sweep(conn: &mut PgConnection) {
    let Ok(idle) = sqlx::query_scalar::<_, String>(
        "SELECT datname FROM pg_database d WHERE datname LIKE 'gremlet\\_test\\_%' \
         AND NOT EXISTS (SELECT 1 FROM pg_stat_activity a WHERE a.datid = d.oid)",
    )
    .fetch_all(&mut *conn)
    .await
    else {
        return;
    };
    let now = SystemTime::now();
    for id in idle
        .iter()
        .filter_map(|name| name.strip_prefix("gremlet_test_"))
        .filter_map(|id| Uuid::try_parse(id).ok())
    {
        let created = id.get_timestamp().map(|at| {
            let (seconds, nanos) = at.to_unix();
            UNIX_EPOCH + Duration::new(seconds, nanos)
        });
        if created.is_some_and(|created| {
            now.duration_since(created)
                .is_ok_and(|age| age > STALE_AFTER)
        }) {
            sqlx::query(AssertSqlSafe(format!(
                "DROP DATABASE IF EXISTS gremlet_test_{}",
                id.simple()
            )))
            .execute(&mut *conn)
            .await
            .ok();
        }
    }
}
