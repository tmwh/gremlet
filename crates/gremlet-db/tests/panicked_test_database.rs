//! A test that panics does not leave its database behind on the server.

use gremlet_db::testing::TestDatabase;

#[tokio::test]
async fn the_database_of_a_test_that_panics_is_dropped() {
    let Some(probe) = TestDatabase::empty().await else {
        return;
    };
    let (sender, receiver) = std::sync::mpsc::channel();
    let failed = tokio::spawn(async move {
        let test = TestDatabase::empty().await.expect("a second test database");
        sender.send(test.url()).expect("the name is sent");
        panic!("the test fails");
    })
    .await;
    assert!(failed.is_err_and(|error| error.is_panic()));
    let url = receiver.recv().expect("the test database was created");
    let name = url.rsplit('/').next().expect("the URL names the database");

    let left: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1)")
            .bind(name)
            .fetch_one(probe.db.pool())
            .await
            .expect("pg_database can be read");
    assert!(!left, "{name} was left behind");
    probe.drop().await;
}
