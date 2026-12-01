//! The company structure's constraints that live in the database (architecture
//! section 8.4): the org chart is a tree, and nothing refers across organizations.

use gremlet_db::testing::TestDatabase;
use gremlet_db::{Db, NewProject, NewTeam, Tenant, team_tree_violation};
use uuid::Uuid;

async fn organization(db: &Db, slug: &str) -> (Uuid, Uuid) {
    let system = db.system();
    let (org, user, member) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    system
        .create_user(user, &format!("{slug}@example.com"), slug, None)
        .await
        .expect("user");
    system
        .create_organization(org, slug, slug, "ORG")
        .await
        .expect("organization");
    system
        .add_member(member, org, user, "owner")
        .await
        .expect("member");
    (org, member)
}

async fn project(tenant: &mut Tenant, key: &str, member: Uuid) -> Uuid {
    let id = Uuid::now_v7();
    tenant
        .insert_project(&NewProject {
            id,
            key,
            name: key,
            instructions: "",
            default_pool: None,
            visibility: "organization",
            settings: &serde_json::json!({}),
            created_by_member_id: Some(member),
        })
        .await
        .expect("project");
    id
}

async fn team(
    tenant: &mut Tenant,
    project: Uuid,
    member: Uuid,
    slug: &str,
    parent: Option<Uuid>,
) -> Result<Uuid, gremlet_db::Error> {
    let id = Uuid::now_v7();
    tenant
        .insert_team(&NewTeam {
            id,
            project_id: project,
            parent_team_id: parent,
            reports_to_member_id: parent.is_none().then_some(member),
            name: slug,
            slug,
            purpose: "",
            harness: "codex",
            harness_version_pin: None,
            disciplines: &[],
            instructions: "",
            repo_access: "none",
            origin: "standing",
            target_worker_id: None,
            target_pool: None,
            responsible_member_id: member,
            visibility: "organization",
            settings: &serde_json::json!({}),
        })
        .await?;
    Ok(id)
}

#[tokio::test]
async fn the_team_tree_refuses_cycles_and_depth_beyond_sixteen() {
    let Some(test) = TestDatabase::migrated().await else {
        return;
    };
    let (org, member) = organization(&test.db, "tree").await;
    let mut tenant = test.db.begin_tenant(org).await.expect("tenant");
    let project = project(&mut tenant, "TREE", member).await;

    let top = team(&mut tenant, project, member, "level-1", None)
        .await
        .expect("a team at the top");
    let mut chain = vec![top];
    for level in 2..=16 {
        let parent = *chain.last().expect("parent");
        chain.push(
            team(
                &mut tenant,
                project,
                member,
                &format!("level-{level}"),
                Some(parent),
            )
            .await
            .expect("a team within sixteen levels"),
        );
    }
    let sixteenth = *chain.last().expect("deepest");
    sqlx::query("SAVEPOINT depth")
        .execute(tenant.connection())
        .await
        .expect("savepoint");
    let too_deep = team(&mut tenant, project, member, "level-17", Some(sixteenth)).await;
    let message = team_tree_violation(&too_deep.expect_err("a seventeenth level is refused"))
        .expect("the tree trigger refused it");
    assert!(message.contains("16"), "{message}");
    sqlx::query("ROLLBACK TO SAVEPOINT depth")
        .execute(tenant.connection())
        .await
        .expect("rollback");

    let cycle = sqlx::query(
        "UPDATE team SET parent_team_id = $1, reports_to_member_id = NULL WHERE id = $2",
    )
    .bind(sixteenth)
    .bind(top)
    .execute(tenant.connection())
    .await
    .expect_err("a team cannot report to its own subordinate");
    assert!(team_tree_violation(&cycle).is_some(), "{cycle}");
    sqlx::query("ROLLBACK TO SAVEPOINT depth")
        .execute(tenant.connection())
        .await
        .expect("rollback");

    let own = sqlx::query(
        "UPDATE team SET parent_team_id = id, reports_to_member_id = NULL WHERE id = $1",
    )
    .bind(top)
    .execute(tenant.connection())
    .await
    .expect_err("a team cannot report to itself");
    assert!(team_tree_violation(&own).is_some(), "{own}");
    sqlx::query("ROLLBACK TO SAVEPOINT depth")
        .execute(tenant.connection())
        .await
        .expect("rollback");

    let root = team(&mut tenant, project, member, "other-root", None)
        .await
        .expect("another root");
    let deep_move = sqlx::query(
        "UPDATE team SET parent_team_id = $1, reports_to_member_id = NULL WHERE id = $2",
    )
    .bind(sixteenth)
    .bind(root)
    .execute(tenant.connection())
    .await
    .expect_err("moving a root under the deepest team exceeds the depth");
    assert!(team_tree_violation(&deep_move).is_some(), "{deep_move}");
    drop(tenant);
    test.drop().await;
}

#[tokio::test]
async fn a_team_cannot_reach_into_another_organization() {
    let Some(test) = TestDatabase::migrated().await else {
        return;
    };
    let (alpha, alpha_member) = organization(&test.db, "alpha").await;
    let (bravo, bravo_member) = organization(&test.db, "bravo").await;
    let mut tenant = test.db.begin_tenant(bravo).await.expect("tenant");
    let bravo_project = project(&mut tenant, "BRV", bravo_member).await;
    let bravo_team = team(&mut tenant, bravo_project, bravo_member, "secret", None)
        .await
        .expect("bravo team");
    tenant.commit().await.expect("commit");

    let mut tenant = test.db.begin_tenant(alpha).await.expect("tenant");
    let alpha_project = project(&mut tenant, "ALP", alpha_member).await;
    tenant.commit().await.expect("commit");

    let mut tenant = test.db.begin_tenant(alpha).await.expect("tenant");
    let foreign_project = team(&mut tenant, bravo_project, alpha_member, "x", None).await;
    assert!(
        foreign_project.is_err(),
        "a team cannot join another organization's project"
    );
    drop(tenant);

    let mut tenant = test.db.begin_tenant(alpha).await.expect("tenant");
    let foreign_parent = team(
        &mut tenant,
        alpha_project,
        alpha_member,
        "y",
        Some(bravo_team),
    )
    .await;
    assert!(
        foreign_parent.is_err(),
        "a team cannot report to another organization's team"
    );
    drop(tenant);
    test.drop().await;
}
