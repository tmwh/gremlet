//! Revoking a sign-in wins a race with a refresh that is already in flight (RFC 7009, TMW-290).
//! A refresh rotates its token and stores the pair it rotates in, in its own transaction, so a
//! revoke that ran while it held the row can leave that new pair live.

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use gremlet_db::{NewOAuthToken, Refresh};
use gremlet_ops::testing::TestPlatform;
use time::{Duration as Gap, OffsetDateTime};
use uuid::Uuid;

const CLIENT: &str = "grcl_test";

fn hash(seed: u8) -> [u8; 32] {
    [seed; 32]
}

/// A token family with one live pair, for the organization's owner.
async fn family(test: &TestPlatform, org: Uuid, member: Uuid, family: Uuid, seed: u8) {
    let mut tenant = test.database().begin_tenant(org).await.unwrap();
    let now = OffsetDateTime::now_utc();
    tenant
        .create_oauth_token(&NewOAuthToken {
            id: Uuid::now_v7(),
            member_id: member,
            client_id: CLIENT,
            family_id: family,
            access_hash: &hash(seed),
            refresh_hash: &hash(seed.wrapping_add(1)),
            audiences: &["api".to_owned()],
            scopes: &["read".to_owned()],
            signed_in_at: now,
            access_expires_at: now + Gap::hours(1),
            refresh_expires_at: now + Gap::days(30),
            family_expires_at: now + Gap::days(90),
        })
        .await
        .unwrap();
    tenant.commit().await.unwrap();
}

/// The live rows of a family: none means the revoke took everything.
async fn live(test: &TestPlatform, org: Uuid, family: Uuid) -> i64 {
    let mut tenant = test.database().begin_tenant(org).await.unwrap();
    let count = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM oauth_token WHERE family_id = $1 AND revoked_at IS NULL",
    )
    .bind(family)
    .fetch_one(tenant.connection())
    .await
    .unwrap();
    tenant.commit().await.unwrap();
    count
}

/// The refresh rotates its token and stores the rotated pair, holding the row until it commits.
/// A revoke that arrives meanwhile must end that pair too, or a leaked refresh token outlives the
/// revoke for as long as it keeps refreshing.
#[tokio::test]
async fn a_revoke_that_races_a_refresh_ends_the_pair_the_refresh_rotated_in() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let org_id = org.id.uuid();
    let member = org.principal.member_id().uuid();
    let family_id = Uuid::now_v7();
    family(&test, org_id, member, family_id, 11).await;

    let mut refresh = test.database().begin_tenant(org_id).await.unwrap();
    let Refresh::Rotated(rotated) = refresh.refresh_oauth_token(&hash(12)).await.unwrap() else {
        panic!("the refresh token is live");
    };
    let now = OffsetDateTime::now_utc();
    refresh
        .create_oauth_token(&NewOAuthToken {
            id: Uuid::now_v7(),
            member_id: member,
            client_id: CLIENT,
            family_id: rotated.family_id,
            access_hash: &hash(21),
            refresh_hash: &hash(22),
            audiences: &["api".to_owned()],
            scopes: &["read".to_owned()],
            signed_in_at: now,
            access_expires_at: now + Gap::hours(1),
            refresh_expires_at: now + Gap::days(30),
            family_expires_at: now + Gap::days(90),
        })
        .await
        .unwrap();

    let mut revoke = test.database().begin_tenant(org_id).await.unwrap();
    let revoked = tokio::join!(
        async {
            let any = revoke.revoke_oauth_family(family_id, None).await.unwrap();
            revoke.commit().await.unwrap();
            any
        },
        async {
            // The revoke's statement blocks on the row the refresh holds. Committing the refresh
            // releases it, and the rotated pair becomes visible only after that statement started.
            tokio::time::sleep(Duration::from_millis(200)).await;
            refresh.commit().await.unwrap();
        }
    );
    assert!(revoked.0, "the revoke ended a sign-in");

    assert_eq!(
        live(&test, org_id, family_id).await,
        0,
        "the pair the refresh rotated in is revoked as well"
    );
    let mut after = test.database().begin_tenant(org_id).await.unwrap();
    assert!(
        matches!(
            after.refresh_oauth_token(&hash(22)).await.unwrap(),
            Refresh::Invalid
        ),
        "the rotated refresh token is refused at its next use"
    );
    after.commit().await.unwrap();
    test.drop().await;
}

/// The same race for every sign-in a member has: what is left live is nothing.
#[tokio::test]
async fn revoking_a_member_s_sign_ins_ends_a_pair_a_refresh_rotated_in_at_the_same_time() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let org_id = org.id.uuid();
    let member = org.principal.member_id().uuid();
    let family_id = Uuid::now_v7();
    family(&test, org_id, member, family_id, 31).await;

    let mut refresh = test.database().begin_tenant(org_id).await.unwrap();
    let Refresh::Rotated(rotated) = refresh.refresh_oauth_token(&hash(32)).await.unwrap() else {
        panic!("the refresh token is live");
    };
    let now = OffsetDateTime::now_utc();
    refresh
        .create_oauth_token(&NewOAuthToken {
            id: Uuid::now_v7(),
            member_id: member,
            client_id: CLIENT,
            family_id: rotated.family_id,
            access_hash: &hash(41),
            refresh_hash: &hash(42),
            audiences: &["api".to_owned()],
            scopes: &["read".to_owned()],
            signed_in_at: now,
            access_expires_at: now + Gap::hours(1),
            refresh_expires_at: now + Gap::days(30),
            family_expires_at: now + Gap::days(90),
        })
        .await
        .unwrap();

    let mut revoke = test.database().begin_tenant(org_id).await.unwrap();
    let ended = tokio::join!(
        async {
            let families = revoke
                .revoke_member_oauth_tokens(member, member)
                .await
                .unwrap();
            revoke.commit().await.unwrap();
            families
        },
        async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            refresh.commit().await.unwrap();
        }
    );
    assert_eq!(ended.0, 1, "one sign-in ended");

    assert_eq!(live(&test, org_id, family_id).await, 0);
    let mut after = test.database().begin_tenant(org_id).await.unwrap();
    assert!(
        matches!(
            after.refresh_oauth_token(&hash(42)).await.unwrap(),
            Refresh::Invalid
        ),
        "the rotated refresh token is refused at its next use"
    );
    after.commit().await.unwrap();
    test.drop().await;
}
