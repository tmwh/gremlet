//! Platforms and organizations for tests, here and in the role crates.

use std::sync::Arc;

use gremlet_core::id::{EnrollmentTokenId, MemberId, OrganizationId, UserId};
use gremlet_core::model::Role;
use gremlet_core::principal::Principal;
use gremlet_core::worker::{NewPairing, Registration, WorkerStore};
use gremlet_db::testing::TestDatabase;
use time::{Duration, OffsetDateTime};

use crate::{Platform, Registry, new_session_token};

pub struct TestPlatform {
    pub platform: Arc<Platform>,
    database: TestDatabase,
}

/// An organization with one owner, signed in.
pub struct TestOrganization {
    pub id: OrganizationId,
    pub principal: Principal,
    /// The owner's session token.
    pub token: String,
}

impl TestPlatform {
    /// A platform on its own migrated database, with every operation, or `None`
    /// when there is no Postgres to use (see [`TestDatabase`]).
    pub async fn new() -> Option<Self> {
        Self::with_registry(Registry::standard()).await
    }

    pub async fn with_registry(registry: Registry) -> Option<Self> {
        let database = TestDatabase::migrated().await?;
        Some(Self {
            platform: Arc::new(Platform::new(database.db.clone(), registry)),
            database,
        })
    }

    pub async fn organization(&self, slug: &str, issue_prefix: &str) -> TestOrganization {
        let system = self.platform.db().system();
        let id = OrganizationId::new();
        let user_id = UserId::new();
        let member_id = MemberId::new();
        let session = new_session_token();
        system
            .create_user(user_id.uuid(), &format!("owner@{slug}.example"), slug, None)
            .await
            .expect("a user is created");
        system
            .create_session(
                uuid_v7(),
                user_id.uuid(),
                &session.hash,
                "cli",
                OffsetDateTime::now_utc() + Duration::days(1),
            )
            .await
            .expect("a session is created");
        system
            .create_organization(id.uuid(), slug, slug, issue_prefix)
            .await
            .expect("an organization is created");
        system
            .add_member(
                member_id.uuid(),
                id.uuid(),
                user_id.uuid(),
                Role::Owner.as_str(),
            )
            .await
            .expect("a member is added");
        TestOrganization {
            id,
            principal: Principal::Member {
                org_id: id,
                member_id,
                user_id,
                role: Role::Owner,
            },
            token: session.token,
        }
    }

    /// A machine waiting for a member to confirm `code` (eight characters, no
    /// separator), as the gateway stores it. The public key is derived from the
    /// code, so each code is a different machine.
    pub async fn open_worker_pairing(&self, code: &str, hostname: &str) {
        let mut public_key = [7; 32];
        public_key[..code.len()].copy_from_slice(code.as_bytes());
        let now = std::time::SystemTime::now();
        self.platform
            .db()
            .create_pairing(NewPairing {
                id: uuid_v7(),
                code: code.to_owned(),
                poll_secret_hash: [1; 32],
                registration: Registration {
                    public_key,
                    hostname: hostname.to_owned(),
                    os: "linux".to_owned(),
                    arch: "x86_64".to_owned(),
                    worker_version: "0.0.0".to_owned(),
                },
                created_at: now,
                expires_at: now + std::time::Duration::from_secs(600),
            })
            .await
            .expect("a pairing is stored");
    }

    /// An enrollment token of `org` with the id `id` (`enr_…`), such as the one
    /// in enrollment_token.revoke's example. Its token is never shown.
    pub async fn enrollment_token_fixture(&self, org: OrganizationId, id: &str) {
        let id: EnrollmentTokenId = id.parse().expect("an enrollment token id");
        let mut tenant = self
            .platform
            .db()
            .begin_tenant(org.uuid())
            .await
            .expect("a tenant transaction");
        tenant
            .create_enrollment_token(&gremlet_db::NewEnrollmentToken {
                id: id.uuid(),
                token_hash: id.uuid().as_bytes().repeat(2).as_slice(),
                description: "fixture",
                pool: None,
                labels: &serde_json::json!({}),
                max_uses: 1,
                expires_at: OffsetDateTime::now_utc() + Duration::hours(1),
                created_by_member_id: None,
            })
            .await
            .expect("an enrollment token is stored");
        tenant.commit().await.expect("commit");
    }

    pub fn database(&self) -> &gremlet_db::Db {
        &self.database.db
    }

    pub async fn drop(self) {
        self.database.drop().await;
    }
}

fn uuid_v7() -> uuid::Uuid {
    uuid::Uuid::now_v7()
}
