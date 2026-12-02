//! The Postgres worker store's enrollment and availability (architecture
//! sections 4.2 and 12.5), against a real database.

use std::time::{Duration, SystemTime};

use gremlet_core::id::{OrganizationId, WorkerId};
use gremlet_core::model::WorkerAvailability;
use gremlet_core::worker::{
    Connection, Enrollment, Presence, Registration, WorkerCredential, WorkerStore,
};
use gremlet_db::testing::TestDatabase;
use gremlet_db::{Db, NewEnrollmentToken};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use uuid::Uuid;

fn registration(byte: u8) -> Registration {
    Registration {
        public_key: [byte; 32],
        hostname: format!("host-{byte}"),
        os: "linux".to_owned(),
        arch: "x86_64".to_owned(),
        worker_version: "0.0.0".to_owned(),
    }
}

async fn organization(db: &Db, slug: &str) -> Uuid {
    let id = Uuid::now_v7();
    db.system()
        .create_organization(id, slug, slug, &slug.to_uppercase()[..3])
        .await
        .expect("organization");
    id
}

/// Store a token and return its hash.
async fn token(
    db: &Db,
    org: Uuid,
    secret: &str,
    max_uses: i32,
    expires_in: time::Duration,
) -> [u8; 32] {
    let hash: [u8; 32] = Sha256::digest(secret.as_bytes()).into();
    let mut tenant = db.begin_tenant(org).await.expect("tenant");
    tenant
        .create_enrollment_token(&NewEnrollmentToken {
            id: Uuid::now_v7(),
            token_hash: &hash,
            description: secret,
            pool: Some("linux"),
            labels: &serde_json::json!({ "rack": "a1" }),
            max_uses,
            expires_at: OffsetDateTime::now_utc() + expires_in,
            created_by_member_id: None,
        })
        .await
        .expect("token");
    tenant.commit().await.expect("commit");
    hash
}

#[tokio::test]
async fn enrollment_uses_a_token_of_its_organization_until_it_is_used_up() {
    let Some(test) = TestDatabase::migrated().await else {
        return;
    };
    let db = &test.db;
    let alpha = organization(db, "alpha").await;
    let bravo = organization(db, "bravo").await;
    let hour = time::Duration::hours(1);
    let two_uses = token(db, alpha, "two", 2, hour).await;
    let expired = token(db, alpha, "expired", 5, -hour).await;
    let revoked = token(db, alpha, "revoked", 5, hour).await;
    let now = SystemTime::now();
    let enroll = |org: Uuid, hash: [u8; 32], key: u8| {
        db.enroll(
            OrganizationId::from_uuid(org),
            hash,
            WorkerId::new(),
            registration(key),
            now,
        )
    };

    let Enrollment::Enrolled(first) = enroll(alpha, two_uses, 1).await.expect("enroll") else {
        panic!("the first machine enrolls");
    };
    assert_eq!(first.organization_id.uuid(), alpha);
    assert_eq!(
        enroll(alpha, two_uses, 1).await.expect("enroll"),
        Enrollment::KeyTaken
    );
    assert_eq!(
        enroll(bravo, two_uses, 2).await.expect("enroll"),
        Enrollment::Refused,
        "a token is looked up only in the organization it names"
    );
    assert!(matches!(
        enroll(alpha, two_uses, 2).await.expect("enroll"),
        Enrollment::Enrolled(_)
    ));
    assert_eq!(
        enroll(alpha, two_uses, 3).await.expect("enroll"),
        Enrollment::Refused,
        "used up"
    );
    assert_eq!(
        enroll(alpha, expired, 3).await.expect("enroll"),
        Enrollment::Refused
    );
    let mut tenant = db.begin_tenant(alpha).await.expect("tenant");
    let tokens = tenant.list_enrollment_tokens(None, 10).await.expect("list");
    let revoked_id = tokens
        .iter()
        .find(|token| token.description == "revoked")
        .expect("revoked token")
        .id;
    let used = tokens
        .iter()
        .find(|token| token.description == "two")
        .expect("two");
    assert_eq!((used.uses, used.max_uses), (2, 2));
    tenant
        .revoke_enrollment_token(revoked_id)
        .await
        .expect("revoke")
        .expect("found");
    tenant.commit().await.expect("commit");
    assert_eq!(
        enroll(alpha, revoked, 3).await.expect("enroll"),
        Enrollment::Refused
    );

    let mut tenant = db.begin_tenant(alpha).await.expect("tenant");
    let workers = tenant.list_workers(None, 10).await.expect("workers");
    assert_eq!(workers.len(), 2);
    for worker in &workers {
        assert_eq!(worker.pool.as_deref(), Some("linux"));
        assert_eq!(worker.labels, serde_json::json!({ "rack": "a1" }));
        assert_eq!(worker.owner_member_id, None);
        assert_eq!(worker.availability, "accepting");
    }
    assert!(
        tenant
            .revoke_enrollment_token(Uuid::now_v7())
            .await
            .expect("revoke")
            .is_none()
    );
    tenant.commit().await.expect("commit");
    let mut tenant = db.begin_tenant(bravo).await.expect("tenant");
    assert!(
        tenant
            .list_workers(None, 10)
            .await
            .expect("workers")
            .is_empty()
    );
    assert!(
        tenant
            .list_enrollment_tokens(None, 10)
            .await
            .expect("tokens")
            .is_empty()
    );
    assert!(
        tenant
            .revoke_enrollment_token(revoked_id)
            .await
            .expect("revoke")
            .is_none(),
        "bravo cannot revoke alpha's token"
    );
    tenant.commit().await.expect("commit");
    test.drop().await;
}

#[tokio::test]
async fn availability_is_recorded_for_the_current_connection_only() {
    let Some(test) = TestDatabase::migrated().await else {
        return;
    };
    let db = &test.db;
    let alpha = organization(db, "alpha").await;
    let hash = token(db, alpha, "one", 1, time::Duration::hours(1)).await;
    let Enrollment::Enrolled(enrolled) = db
        .enroll(
            OrganizationId::from_uuid(alpha),
            hash,
            WorkerId::new(),
            registration(9),
            SystemTime::now(),
        )
        .await
        .expect("enroll")
    else {
        panic!("enrolled");
    };
    let credential = WorkerCredential {
        worker_id: enrolled.worker_id,
        organization_id: enrolled.organization_id,
        public_key: [9; 32],
        revoked_at: None,
        shared: true,
        owner_deactivated: false,
    };
    let connection = Uuid::now_v7();
    db.connected(
        &credential,
        Connection {
            connection_id: connection,
            gateway_replica: "replica".to_owned(),
            at: SystemTime::now(),
            worker_version: "0.0.0".to_owned(),
            availability: WorkerAvailability::Paused,
            features: vec!["workspace.shared.v1".to_owned()],
            protocol_minor: 1,
        },
    )
    .await
    .expect("connected");
    let availability = |db: &Db| {
        let db = db.clone();
        async move {
            let mut tenant = db.begin_tenant(alpha).await.expect("tenant");
            let workers = tenant.list_workers(None, 1).await.expect("workers");
            tenant.commit().await.expect("commit");
            workers[0].availability.clone()
        }
    };
    assert_eq!(availability(db).await, "paused");
    let mut tenant = db.begin_tenant(alpha).await.expect("tenant");
    let workers = tenant.list_workers(None, 1).await.expect("workers");
    tenant.commit().await.expect("commit");
    assert_eq!(workers[0].features, ["workspace.shared.v1"]);
    assert_eq!(
        db.set_availability(&credential, connection, WorkerAvailability::Accepting)
            .await
            .expect("set"),
        Presence::Current
    );
    assert_eq!(availability(db).await, "accepting");
    assert_eq!(
        db.set_availability(&credential, Uuid::now_v7(), WorkerAvailability::Draining)
            .await
            .expect("set"),
        Presence::Replaced
    );
    assert_eq!(availability(db).await, "accepting");
    db.disconnected(
        &credential,
        connection,
        SystemTime::now() + Duration::from_secs(1),
    )
    .await
    .expect("disconnected");
    assert_eq!(availability(db).await, "accepting");
    test.drop().await;
}
