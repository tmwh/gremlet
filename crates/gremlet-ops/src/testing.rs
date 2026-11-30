//! Platforms and organizations for tests, here and in the role crates.

use std::sync::Arc;

use gremlet_core::id::{MemberId, OrganizationId, UserId};
use gremlet_core::model::Role;
use gremlet_core::principal::Principal;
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
            .create_user(user_id.uuid(), &format!("owner@{slug}.example"), slug)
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
