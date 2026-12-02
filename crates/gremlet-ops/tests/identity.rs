//! Identity (US-03, IAM-2, IAM-4): invitations by link with a role, role changes, and what
//! a member who is not an owner or an admin sees of private projects, teams, and issues.

use gremlet_core::ErrorCode;
use gremlet_core::id::OrganizationId;
use gremlet_core::model::{ClientKind, Role, Via};
use gremlet_core::principal::Principal;
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use gremlet_ops::{AcceptInvitationInput, InvitationTokenInput, SignInInput, SignedIn};
use serde_json::{Value, json};

async fn call(
    test: &TestPlatform,
    principal: &Principal,
    name: &str,
    input: Value,
) -> gremlet_core::Result<Value> {
    test.platform
        .call(principal.clone(), Via::Api, name, input)
        .await
}

async fn ok(test: &TestPlatform, principal: &Principal, name: &str, input: Value) -> Value {
    call(test, principal, name, input)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

async fn refused(
    test: &TestPlatform,
    principal: &Principal,
    name: &str,
    input: Value,
) -> gremlet_core::Error {
    call(test, principal, name, input).await.expect_err(name)
}

fn acceptance(
    token: &str,
    email: &str,
    name: Option<&str>,
    password: &str,
) -> AcceptInvitationInput {
    AcceptInvitationInput {
        token: token.to_owned(),
        email: email.to_owned(),
        name: name.map(str::to_owned),
        password: password.to_owned(),
        client: ClientKind::Cli,
        client_name: None,
    }
}

async fn accept(
    test: &TestPlatform,
    token: &str,
    email: &str,
    name: Option<&str>,
    password: &str,
) -> gremlet_core::Result<SignedIn> {
    test.platform
        .accept_invitation(acceptance(token, email, name, password), "198.51.100.7")
        .await
        .map(|grant| grant.signed_in)
}

/// The principal of the person a grant signed in, in one organization.
fn principal_in(grant: &SignedIn, org: OrganizationId) -> Principal {
    let membership = grant
        .organizations
        .iter()
        .find(|membership| membership.id == org)
        .expect("a membership in the organization");
    Principal::Member {
        org_id: org,
        member_id: membership.member_id,
        user_id: grant.user.id,
        role: membership.role,
    }
}

fn token(created: &Value) -> String {
    created["token"].as_str().expect("token").to_owned()
}

/// A member of the organization with a role, made by an invitation as people are.
async fn invited(
    test: &TestPlatform,
    org: &TestOrganization,
    role: Role,
    email: &str,
) -> Principal {
    let created = ok(
        test,
        &org.principal,
        "invitation.create",
        json!({ "role": role.as_str() }),
    )
    .await;
    let grant = accept(
        test,
        &token(&created),
        email,
        Some(email),
        "a long password 1",
    )
    .await
    .expect("accepted");
    principal_in(&grant, org.id)
}

/// Q2, answered by the owner on 2026-12-02: a managing team sees a private team under it only
/// through access someone gives, so a private team placed under a managing team offers its
/// responsible member ticked and grants nothing by itself.
#[tokio::test]
async fn a_private_team_under_a_managing_team_offers_its_responsible_member_the_tick() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let owner = org.principal.clone();
    let ada = invited(&test, &org, Role::Admin, "ada@example.com").await;
    let lead =
        |name: &str| json!({ "name": name, "model": "claude-sonnet-5-5", "effort": "medium" });
    let project = ok(
        &test,
        &owner,
        "project.create",
        json!({ "name": "Open", "key": "OPEN" }),
    )
    .await;
    let managing = ok(
        &test,
        &owner,
        "team.create",
        json!({ "project_id": project["id"], "name": "Managing", "harness": "codex",
            "lead": lead("Oak"), "reports_to_member_id": ada.member_id() }),
    )
    .await;
    let inner = ok(
        &test,
        &owner,
        "team.create",
        json!({ "project_id": project["id"], "name": "Inner", "harness": "codex",
            "lead": lead("Ink"), "visibility": "private" }),
    )
    .await;
    let alone = ok(
        &test,
        &owner,
        "access_grant.list",
        json!({ "team_id": inner["id"] }),
    )
    .await;
    assert_eq!(
        alone["suggested"],
        json!([]),
        "a private team on its own names nobody to tick: {alone}"
    );

    ok(
        &test,
        &owner,
        "team.move",
        json!({ "team_id": inner["id"], "parent_team_id": managing["id"] }),
    )
    .await;
    let placed = ok(
        &test,
        &owner,
        "access_grant.list",
        json!({ "team_id": inner["id"] }),
    )
    .await;
    assert_eq!(
        placed["items"],
        json!([]),
        "the tick grants nothing by itself: {placed}"
    );
    assert_eq!(
        placed["suggested"],
        json!([{ "member_id": ada.member_id().to_string(), "name": "ada@example.com",
            "reason": "responsible for the managing team above it" }]),
        "{placed}"
    );
    test.drop().await;
}

/// US-03 test 1: an invitation by link and one by email each create a member with the chosen
/// role. The link works once and lasts seven days; its token is stored only as a hash.
#[tokio::test]
async fn us_03_1_invitations_by_link_and_by_email_create_members_with_their_role() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;

    let by_link = ok(
        &test,
        &org.principal,
        "invitation.create",
        json!({ "role": "member" }),
    )
    .await;
    let link_token = token(&by_link);
    assert_eq!(by_link["path"], format!("/invite/{link_token}"));
    assert_eq!(by_link["invitation"]["email"], Value::Null);
    let lifetime = time::OffsetDateTime::parse(
        by_link["invitation"]["expires_at"]
            .as_str()
            .expect("expires_at"),
        &time::format_description::well_known::Rfc3339,
    )
    .expect("a timestamp")
        - time::OffsetDateTime::parse(
            by_link["invitation"]["created_at"]
                .as_str()
                .expect("created_at"),
            &time::format_description::well_known::Rfc3339,
        )
        .expect("a timestamp");
    assert_eq!(lifetime.whole_days(), 7, "a link lasts seven days");
    let stored: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM invitation WHERE token_hash = sha256(convert_to($1, 'UTF8')) AND NOT (invitation::text LIKE '%' || $1 || '%')",
    )
    .bind(&link_token)
    .fetch_one(test.database().pool())
    .await
    .expect("count");
    assert_eq!(stored, 1, "the token is stored only as its hash");

    let preview = test
        .platform
        .invitation_preview(InvitationTokenInput {
            token: link_token.clone(),
        })
        .await
        .expect("preview");
    assert_eq!(preview.organization_name, "acme");
    assert_eq!(preview.role, Role::Member);
    assert_eq!(preview.invited_by, "acme");

    let dana = accept(
        &test,
        &link_token,
        "dana@example.com",
        Some("Dana"),
        "a long password 1",
    )
    .await
    .expect("accepted");
    let dana = principal_in(&dana, org.id);
    assert_eq!(dana.role(), Role::Member);
    let again = accept(
        &test,
        &link_token,
        "eve@example.com",
        Some("Eve"),
        "a long password 2",
    )
    .await
    .expect_err("a used link");
    assert_eq!(again.code, ErrorCode::NotFound, "{again}");
    let gone = test
        .platform
        .invitation_preview(InvitationTokenInput { token: link_token })
        .await
        .expect_err("a used link");
    assert_eq!(
        gone.message, again.message,
        "a used link answers as an unknown one"
    );
    let unknown = accept(
        &test,
        "not-a-token",
        "eve@example.com",
        Some("Eve"),
        "a long password 2",
    )
    .await
    .expect_err("an unknown link");
    assert_eq!(unknown.message, again.message);

    let by_email = ok(
        &test,
        &org.principal,
        "invitation.create",
        json!({ "role": "admin", "email": "Fay@Example.com" }),
    )
    .await;
    let email_token = token(&by_email);
    let other = accept(
        &test,
        &email_token,
        "eve@example.com",
        Some("Eve"),
        "a long password 2",
    )
    .await
    .expect_err("another email");
    assert_eq!(
        (other.code, &other.message),
        (unknown.code, &unknown.message),
        "another address answers as an unknown link does"
    );
    let fay = accept(
        &test,
        &email_token,
        "fay@example.com",
        Some("Fay"),
        "a long password 3",
    )
    .await
    .expect("the bound email accepts, in any case");
    assert_eq!(principal_in(&fay, org.id).role(), Role::Admin);

    let members = ok(&test, &org.principal, "member.list", json!({})).await;
    let roles: Vec<(&str, &str)> = members["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|member| {
            (
                member["name"].as_str().unwrap(),
                member["role"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        roles,
        [("acme", "owner"), ("Dana", "member"), ("Fay", "admin")]
    );
    assert_eq!(
        ok(&test, &org.principal, "invitation.list", json!({})).await["items"],
        json!([]),
        "accepted invitations are no longer pending"
    );

    let revoked = ok(
        &test,
        &org.principal,
        "invitation.create",
        json!({ "role": "member" }),
    )
    .await;
    ok(
        &test,
        &org.principal,
        "invitation.revoke",
        json!({ "invitation_id": revoked["invitation"]["id"] }),
    )
    .await;
    let error = accept(
        &test,
        &token(&revoked),
        "gil@example.com",
        Some("Gil"),
        "a long password 4",
    )
    .await
    .expect_err("a revoked link");
    assert_eq!(error.code, ErrorCode::NotFound);

    let expired = ok(
        &test,
        &org.principal,
        "invitation.create",
        json!({ "role": "member" }),
    )
    .await;
    sqlx::query("UPDATE invitation SET created_at = now() - interval '8 days', expires_at = now() - interval '1 day' WHERE token_hash = sha256(convert_to($1, 'UTF8'))")
        .bind(token(&expired))
        .execute(test.database().pool())
        .await
        .expect("expire");
    let error = accept(
        &test,
        &token(&expired),
        "gil@example.com",
        Some("Gil"),
        "a long password 4",
    )
    .await
    .expect_err("an expired link");
    assert_eq!(error.code, ErrorCode::NotFound);
    test.drop().await;
}

/// Accepting never signs anyone in by an email alone: an email that already has an account
/// joins only with that account's password, and a person already in the organization does
/// not join twice.
#[tokio::test]
async fn an_existing_account_joins_only_with_its_own_password() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let acme = test.organization("acme", "ACM").await;
    let globex = test.organization("globex", "GLX").await;
    let first = ok(
        &test,
        &acme.principal,
        "invitation.create",
        json!({ "role": "member" }),
    )
    .await;
    let dana = accept(
        &test,
        &token(&first),
        "dana@example.com",
        Some("Dana"),
        "dana's password",
    )
    .await
    .expect("accepted");

    let second = ok(
        &test,
        &globex.principal,
        "invitation.create",
        json!({ "role": "member" }),
    )
    .await;
    let wrong = accept(
        &test,
        &token(&second),
        "DANA@example.com",
        Some("Mallory"),
        "a guessed password",
    )
    .await
    .expect_err("a wrong password");
    assert_eq!(wrong.code, ErrorCode::Unauthenticated, "{wrong}");
    let joined = accept(
        &test,
        &token(&second),
        "dana@example.com",
        None,
        "dana's password",
    )
    .await
    .expect("the account's own password");
    assert_eq!(joined.user.id, dana.user.id, "no second account");
    assert_eq!(joined.user.name, "Dana");
    assert_eq!(joined.organizations.len(), 2);

    let third = ok(
        &test,
        &acme.principal,
        "invitation.create",
        json!({ "role": "admin" }),
    )
    .await;
    let twice = accept(
        &test,
        &token(&third),
        "dana@example.com",
        None,
        "dana's password",
    )
    .await
    .expect_err("already a member");
    assert_eq!(twice.code, ErrorCode::Conflict, "{twice}");
    assert_eq!(
        principal_in(&dana, acme.id).role(),
        Role::Member,
        "the role is unchanged"
    );
    test.drop().await;
}

/// US-03 test 2: an admin can change a member's role; a member cannot change roles. Only an
/// owner makes an owner, nobody changes their own role, and the last owner stays.
#[tokio::test]
async fn us_03_2_admins_change_roles_and_members_do_not() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let admin = invited(&test, &org, Role::Admin, "ada@example.com").await;
    let member = invited(&test, &org, Role::Member, "dana@example.com").await;
    let change =
        |who: &Principal, role: &str| json!({ "member_id": who.member_id(), "role": role });

    let error = refused(&test, &member, "member.update", change(&admin, "member")).await;
    assert_eq!(error.code, ErrorCode::Forbidden, "{error}");
    let error = refused(
        &test,
        &member,
        "invitation.create",
        json!({ "role": "member" }),
    )
    .await;
    assert_eq!(
        error.code,
        ErrorCode::Forbidden,
        "a member does not invite: {error}"
    );
    let error = refused(
        &test,
        &admin,
        "invitation.create",
        json!({ "role": "owner" }),
    )
    .await;
    assert_eq!(
        error.code,
        ErrorCode::Forbidden,
        "an admin does not invite an owner: {error}"
    );

    let updated = ok(&test, &admin, "member.update", change(&member, "admin")).await;
    assert_eq!(updated["role"], "admin");
    ok(&test, &admin, "member.update", change(&member, "member")).await;

    let error = refused(&test, &admin, "member.update", change(&member, "owner")).await;
    assert_eq!(
        error.code,
        ErrorCode::Forbidden,
        "only owners make owners: {error}"
    );
    let error = refused(
        &test,
        &admin,
        "member.update",
        change(&org.principal, "member"),
    )
    .await;
    assert_eq!(
        error.code,
        ErrorCode::Forbidden,
        "an admin leaves an owner alone: {error}"
    );
    let error = refused(&test, &admin, "member.update", change(&admin, "member")).await;
    assert_eq!(
        error.code,
        ErrorCode::Forbidden,
        "nobody changes their own role: {error}"
    );

    ok(
        &test,
        &org.principal,
        "member.update",
        change(&admin, "owner"),
    )
    .await;
    let ada = Principal::Member {
        org_id: org.id,
        member_id: admin.member_id(),
        user_id: match admin {
            Principal::Member { user_id, .. } => user_id,
            Principal::Team(_) => unreachable!(),
        },
        role: Role::Owner,
    };
    ok(
        &test,
        &ada,
        "member.update",
        change(&org.principal, "admin"),
    )
    .await;
    let roles = ok(&test, &ada, "member.list", json!({})).await;
    assert_eq!(
        roles["items"]
            .as_array()
            .expect("items")
            .iter()
            .filter(|member| member["role"] == "owner")
            .count(),
        1
    );
    let error = refused(&test, &ada, "member.update", change(&ada, "admin")).await;
    assert_eq!(error.code, ErrorCode::Forbidden, "{error}");
    test.drop().await;
}

/// US-03 test 3: a private project and its teams are invisible to a member outside them, in
/// lists and by id, and fetching one answers exactly as a missing one does. An issue follows
/// its project and its team. A grant opens a private project; a grant on a team counts only
/// with its project. Owners and admins see every one.
#[tokio::test]
async fn us_03_3_private_projects_and_teams_are_invisible_to_members_outside_them() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let owner = org.principal.clone();
    let admin = invited(&test, &org, Role::Admin, "ada@example.com").await;
    let member = invited(&test, &org, Role::Member, "dana@example.com").await;
    let lead =
        |name: &str| json!({ "name": name, "model": "claude-sonnet-5-5", "effort": "medium" });

    let shared = ok(
        &test,
        &owner,
        "project.create",
        json!({ "name": "Open", "key": "OPEN" }),
    )
    .await;
    let private = ok(
        &test,
        &owner,
        "project.create",
        json!({ "name": "Closed", "key": "SHUT", "visibility": "private" }),
    )
    .await;
    let hidden_team = ok(
        &test,
        &owner,
        "team.create",
        json!({ "project_id": private["id"], "name": "Quiet", "harness": "codex", "lead": lead("Hush") }),
    )
    .await;
    let private_team = ok(
        &test,
        &owner,
        "team.create",
        json!({ "project_id": shared["id"], "name": "Inner", "harness": "codex",
            "lead": lead("Ink"), "visibility": "private" }),
    )
    .await;
    let open_team = ok(
        &test,
        &owner,
        "team.create",
        json!({ "project_id": shared["id"], "name": "Outer", "harness": "codex", "lead": lead("Oak") }),
    )
    .await;
    let in_private = ok(
        &test,
        &owner,
        "issue.create",
        json!({ "title": "In the closed project", "project_id": private["id"] }),
    )
    .await;
    let on_private_team = ok(
        &test,
        &owner,
        "issue.create",
        json!({ "title": "On the inner team", "project_id": shared["id"],
            "assignee_team_id": private_team["id"] }),
    )
    .await;
    let open_issue = ok(
        &test,
        &owner,
        "issue.create",
        json!({ "title": "Open work", "project_id": shared["id"], "assignee_team_id": open_team["id"] }),
    )
    .await;

    let names = |page: &Value, field: &str| -> Vec<String> {
        let mut names: Vec<String> = page["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|item| item[field].as_str().expect(field).to_owned())
            .collect();
        names.sort();
        names
    };
    let projects = |who: Principal| {
        let test = &test;
        async move { names(&ok(test, &who, "project.list", json!({})).await, "name") }
    };
    let teams = |who: Principal| {
        let test = &test;
        async move { names(&ok(test, &who, "team.list", json!({})).await, "name") }
    };
    let issues = |who: Principal| {
        let test = &test;
        async move { names(&ok(test, &who, "issue.list", json!({})).await, "title") }
    };
    let every_project = ["Closed", "Open", "acme"];
    let every_team = ["Inner", "Outer", "Quiet"];
    let every_issue = ["In the closed project", "On the inner team", "Open work"];
    for who in [owner.clone(), admin.clone()] {
        assert_eq!(projects(who.clone()).await, every_project);
        assert_eq!(teams(who.clone()).await, every_team);
        assert_eq!(issues(who).await, every_issue);
    }
    assert_eq!(projects(member.clone()).await, ["Open", "acme"]);
    assert_eq!(teams(member.clone()).await, ["Outer"]);
    assert_eq!(
        issues(member.clone()).await,
        ["On the inner team", "Open work"],
        "an issue in a shared project stays visible while its private team hides the issue \
         itself: what a team hides follows with the run-reach work, which reads a project's \
         and a team's visibility together"
    );

    let missing_project = "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6dff";
    let missing_team = "team_019ad6a0c3e47b2a9f1d5e8c4b7a6dff";
    let missing_issue = "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6dff";
    for (name, input, missing) in [
        (
            "project.get",
            json!({ "project_id": private["id"] }),
            json!({ "project_id": missing_project }),
        ),
        (
            "team.get",
            json!({ "team_id": hidden_team["id"] }),
            json!({ "team_id": missing_team }),
        ),
        (
            "team.get",
            json!({ "team_id": private_team["id"] }),
            json!({ "team_id": missing_team }),
        ),
        (
            "issue.get",
            json!({ "issue": in_private["id"] }),
            json!({ "issue": missing_issue }),
        ),
        (
            "issue.get",
            json!({ "issue": in_private["key"] }),
            json!({ "issue": "SHUT-99" }),
        ),
        (
            "access_grant.list",
            json!({ "project_id": private["id"] }),
            json!({ "project_id": missing_project }),
        ),
    ] {
        let hidden = refused(&test, &member, name, input.clone()).await;
        let absent = refused(&test, &member, name, missing).await;
        assert_eq!(hidden.code, ErrorCode::NotFound, "{name} {input}: {hidden}");
        assert_eq!(
            (hidden.code, hidden.message),
            (absent.code, absent.message),
            "{name} {input} answers as a missing one"
        );
        ok(&test, &admin, name, input).await;
    }
    ok(
        &test,
        &member,
        "issue.get",
        json!({ "issue": open_issue["id"] }),
    )
    .await;
    // Its project is shared, so its issue is read until the run-reach work hides an issue with
    // its private team.
    ok(
        &test,
        &member,
        "issue.get",
        json!({ "issue": on_private_team["id"] }),
    )
    .await;

    let error = refused(
        &test,
        &member,
        "access_grant.add",
        json!({ "project_id": shared["id"], "member_id": member.member_id() }),
    )
    .await;
    assert_eq!(
        error.code,
        ErrorCode::Forbidden,
        "a member gives no access: {error}"
    );

    let grant_team = json!({ "team_id": hidden_team["id"], "member_id": member.member_id() });
    ok(&test, &admin, "access_grant.add", grant_team.clone()).await;
    assert_eq!(
        teams(member.clone()).await,
        ["Outer"],
        "a team grant counts only with its project"
    );
    let granted = ok(
        &test,
        &admin,
        "access_grant.add",
        json!({ "project_id": private["id"], "member_id": member.member_id() }),
    )
    .await;
    assert_eq!(granted["items"][0]["name"], "dana@example.com");
    // The grant opens the project it names and what is in it, through the same reads a
    // colleague's role opens a shared one.
    assert_eq!(
        projects(member.clone()).await,
        ["Closed", "Open", "acme"],
        "a granted private project is listed"
    );
    assert_eq!(
        teams(member.clone()).await,
        ["Outer", "Quiet"],
        "the private team of the granted project comes with it, through the grant on the team"
    );
    assert_eq!(
        issues(member.clone()).await,
        ["In the closed project", "On the inner team", "Open work"]
    );
    let listed = ok(
        &test,
        &member,
        "access_grant.list",
        json!({ "project_id": private["id"] }),
    )
    .await;
    assert_eq!(
        listed["items"][0]["name"], "dana@example.com",
        "a member who sees the project reads who else it is open to: {listed}"
    );

    ok(
        &test,
        &admin,
        "access_grant.add",
        json!({ "team_id": private_team["id"], "member_id": member.member_id() }),
    )
    .await;
    assert_eq!(teams(member.clone()).await, ["Inner", "Outer", "Quiet"]);
    assert_eq!(
        issues(member.clone()).await,
        ["In the closed project", "On the inner team", "Open work"]
    );

    let left = ok(
        &test,
        &admin,
        "access_grant.remove",
        json!({ "project_id": private["id"], "member_id": member.member_id() }),
    )
    .await;
    assert_eq!(left["items"], json!([]));
    assert_eq!(
        projects(member.clone()).await,
        ["Open", "acme"],
        "taking the grant back closes the project again"
    );
    assert_eq!(
        teams(member.clone()).await,
        ["Inner", "Outer"],
        "the team of the granted project closes with it, and the granted team stays"
    );
    assert_eq!(
        issues(member.clone()).await,
        ["On the inner team", "Open work"]
    );
    test.drop().await;
}

/// Failed accepts count against the link and the caller's address, apart from sign-in: a link
/// stops after ten failures, even for the right address, and made-up links never lock an
/// account out of signing in.
#[tokio::test]
async fn failed_accepts_are_limited_per_link_and_never_lock_sign_in() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    invited(&test, &org, Role::Member, "ada@example.com").await;
    for attempt in 0..12 {
        let refused = accept(
            &test,
            &format!("made-up-link-{attempt}"),
            "ada@example.com",
            None,
            "a long password 1",
        )
        .await
        .expect_err("a made-up link");
        assert_eq!(refused.code, ErrorCode::NotFound, "{refused}");
    }
    test.platform
        .sign_in(
            SignInInput {
                email: "ada@example.com".to_owned(),
                password: "a long password 1".to_owned(),
                client: ClientKind::Cli,
                client_name: None,
            },
            "198.51.100.7",
        )
        .await
        .expect("made-up links did not lock the account out of signing in");

    let bound = ok(
        &test,
        &org.principal,
        "invitation.create",
        json!({ "role": "member", "email": "gil@example.com" }),
    )
    .await;
    let link = token(&bound);
    for _ in 0..10 {
        let refused = accept(
            &test,
            &link,
            "guess@example.com",
            Some("Guess"),
            "a long password 4",
        )
        .await
        .expect_err("another address");
        assert_eq!(refused.code, ErrorCode::NotFound, "{refused}");
    }
    let stopped = accept(
        &test,
        &link,
        "gil@example.com",
        Some("Gil"),
        "a long password 4",
    )
    .await
    .expect_err("the link has used up its failures");
    assert_eq!(stopped.code, ErrorCode::RateLimited, "{stopped}");
}

/// Another organization's member, project, and invitation are not found by member.update,
/// access_grant.*, and invitation.revoke, and stay as they were.
#[tokio::test]
async fn another_organizations_ids_are_not_found_and_stay_as_they_were() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let bravo = test.organization("bravo", "BRV").await;
    let ours = ok(
        &test,
        &alpha.principal,
        "project.create",
        json!({ "name": "Ours", "key": "OURS", "visibility": "private" }),
    )
    .await;
    let theirs = ok(
        &test,
        &bravo.principal,
        "project.create",
        json!({ "name": "Theirs", "key": "THEIRS", "visibility": "private" }),
    )
    .await;
    let invitation = ok(
        &test,
        &bravo.principal,
        "invitation.create",
        json!({ "role": "member" }),
    )
    .await;
    let bravo_member = bravo.principal.member_id().to_string();
    let alpha_member = alpha.principal.member_id().to_string();
    for (name, input) in [
        (
            "member.update",
            json!({ "member_id": bravo_member, "role": "member" }),
        ),
        (
            "access_grant.add",
            json!({ "project_id": theirs["id"], "member_id": alpha_member }),
        ),
        (
            "access_grant.add",
            json!({ "project_id": ours["id"], "member_id": bravo_member }),
        ),
        (
            "access_grant.remove",
            json!({ "project_id": theirs["id"], "member_id": bravo_member }),
        ),
        ("access_grant.list", json!({ "project_id": theirs["id"] })),
        (
            "invitation.revoke",
            json!({ "invitation_id": invitation["invitation"]["id"] }),
        ),
    ] {
        let error = refused(&test, &alpha.principal, name, input).await;
        assert_eq!(error.code, ErrorCode::NotFound, "{name}: {error}");
    }
    let members = ok(&test, &bravo.principal, "member.list", json!({})).await;
    assert_eq!(members["items"][0]["role"], "owner", "{members}");
    let pending = ok(&test, &bravo.principal, "invitation.list", json!({})).await;
    assert_eq!(pending["items"][0]["id"], invitation["invitation"]["id"]);
    let grants = ok(
        &test,
        &bravo.principal,
        "access_grant.list",
        json!({ "project_id": theirs["id"] }),
    )
    .await;
    assert!(
        !grants.to_string().contains(&alpha_member),
        "no grant of bravo's names alpha's member: {grants}"
    );
}

/// Links accepted at the same time join once: one person joins and every other accept answers
/// as a used link does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn accepts_of_one_link_at_the_same_time_join_once() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let created = ok(
        &test,
        &org.principal,
        "invitation.create",
        json!({ "role": "member" }),
    )
    .await;
    let link = token(&created);
    let attempts: Vec<_> = (0..8)
        .map(|n| {
            let platform = test.platform.clone();
            let input = acceptance(
                &link,
                &format!("racer{n}@example.com"),
                Some("Racer"),
                "a long password 5",
            );
            tokio::spawn(async move { platform.accept_invitation(input, "198.51.100.7").await })
        })
        .collect();
    let mut results = Vec::new();
    for attempt in attempts {
        results.push(attempt.await.expect("the accept ends"));
    }
    let joined = results.iter().filter(|result| result.is_ok()).count();
    assert_eq!(joined, 1, "exactly one accept joins");
    for error in results.iter().filter_map(|result| result.as_ref().err()) {
        assert_eq!(error.code, ErrorCode::NotFound, "{error}");
    }
}

/// Only an owner sees and revokes an invitation to the owner role: an admin neither lists it
/// nor finds it to revoke.
#[tokio::test]
async fn an_admin_neither_sees_nor_revokes_an_invitation_to_the_owner_role() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let admin = invited(&test, &org, Role::Admin, "ada@example.com").await;
    let to_owner = ok(
        &test,
        &org.principal,
        "invitation.create",
        json!({ "role": "owner" }),
    )
    .await;
    let id = to_owner["invitation"]["id"].clone();
    let listed = ok(&test, &admin, "invitation.list", json!({})).await;
    assert!(
        !listed.to_string().contains(id.as_str().unwrap()),
        "{listed}"
    );
    let error = refused(
        &test,
        &admin,
        "invitation.revoke",
        json!({ "invitation_id": id }),
    )
    .await;
    assert_eq!(error.code, ErrorCode::NotFound, "{error}");
    let listed = ok(&test, &org.principal, "invitation.list", json!({})).await;
    assert!(
        listed.to_string().contains(id.as_str().unwrap()),
        "{listed}"
    );
}
