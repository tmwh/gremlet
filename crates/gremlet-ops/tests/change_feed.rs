//! The change feed's horizon (architecture section 11.3, ADR-0039): a transaction still
//! running in this database holds the feed back, so nothing is released out of order, and a
//! transaction running in another database on the same server does not.

use gremlet_core::model::Via;
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use serde_json::json;
use sqlx::{Connection, PgConnection};

/// A connection holding a transaction open with an id assigned, until it is dropped or
/// committed.
async fn held_transaction(url: &str) -> PgConnection {
    let mut connection = PgConnection::connect(url).await.expect("a connection");
    sqlx::query("BEGIN")
        .execute(&mut connection)
        .await
        .expect("begin");
    sqlx::query("SELECT pg_current_xact_id()")
        .execute(&mut connection)
        .await
        .expect("a transaction id");
    connection
}

async fn create_issue(test: &TestPlatform, org: &TestOrganization, title: &str) -> String {
    let issue = test
        .platform
        .call(
            org.principal.clone(),
            Via::Api,
            "issue.create",
            json!({ "title": title }),
        )
        .await
        .expect("issue.create");
    issue["id"].as_str().expect("an id").to_owned()
}

async fn released(test: &TestPlatform, org: &TestOrganization, after: i64) -> Vec<String> {
    test.platform
        .feed(&org.principal, after)
        .await
        .expect("the feed")
        .changes
        .into_iter()
        .filter(|change| change.change.entity_type == "issue")
        .map(|change| change.change.entity_id)
        .collect()
}

#[tokio::test]
async fn a_transaction_open_in_another_database_does_not_hold_the_feed_back() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("alpha", "ALP").await;
    let elsewhere = std::env::var("DATABASE_URL").expect("DATABASE_URL is set");
    let held = held_transaction(&elsewhere).await;
    let start = test
        .platform
        .feed_start(&org.principal, None)
        .await
        .expect("a start");

    let issue = create_issue(&test, &org, "Released").await;
    assert_eq!(
        released(&test, &org, start.position).await,
        [issue],
        "a transaction of another database cannot write this feed, so it does not delay it"
    );
    drop(held);
    test.drop().await;
}

#[tokio::test]
async fn a_transaction_open_in_this_database_holds_the_feed_back_until_it_ends() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("alpha", "ALP").await;
    let start = test
        .platform
        .feed_start(&org.principal, None)
        .await
        .expect("a start");
    let held = held_transaction(&test.database_url()).await;

    let issue = create_issue(&test, &org, "Held back").await;
    assert_eq!(
        released(&test, &org, start.position).await,
        Vec::<String>::new(),
        "an older transaction of this database may still write a change before it"
    );
    held.close().await.expect("the held transaction ends");
    assert_eq!(released(&test, &org, start.position).await, [issue]);
    test.drop().await;
}
