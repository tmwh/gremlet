//! Attachments through the operation registry (story US-14.3: an image attached to a comment
//! shows in place; its rendering waits for the web client).

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use gremlet_core::ErrorCode;
use gremlet_core::model::Via;
use gremlet_core::principal::Principal;
use gremlet_ops::testing::TestPlatform;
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

#[tokio::test]
async fn an_attachment_is_stored_listed_and_read_back_by_the_members_who_see_its_issue() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let issue = call(
        &test,
        &org.principal,
        "issue.create",
        json!({ "title": "Pictures" }),
    )
    .await
    .expect("issue");
    let comment = call(
        &test,
        &org.principal,
        "comment.add",
        json!({ "issue": issue["id"], "body": "See the screenshot." }),
    )
    .await
    .expect("comment");
    let content = [0x89, b'P', b'N', b'G', 0, 1, 2, 3, 255];
    let added = call(
        &test,
        &org.principal,
        "attachment.add",
        json!({
            "issue": issue["key"],
            "comment_id": comment["comment"]["id"],
            "filename": "shot.png",
            "media_type": "image/png",
            "content_base64": STANDARD.encode(content),
        }),
    )
    .await
    .expect("attach");
    assert_eq!(added["comment_id"], comment["comment"]["id"]);
    assert_eq!(added["size"], content.len());
    assert_eq!(added["sha256"].as_str().expect("hash").len(), 64);

    let page = call(
        &test,
        &org.principal,
        "attachment.list",
        json!({ "issue": issue["id"] }),
    )
    .await
    .expect("list");
    assert_eq!(page["items"].as_array().expect("items").len(), 1);
    assert_eq!(page["items"][0]["filename"], "shot.png");
    assert!(page["items"][0].get("content_base64").is_none());

    let read = call(
        &test,
        &org.principal,
        "attachment.read",
        json!({ "attachment_id": added["id"] }),
    )
    .await
    .expect("read");
    assert_eq!(
        STANDARD
            .decode(read["content_base64"].as_str().expect("content"))
            .expect("base64"),
        content
    );
    assert_eq!(read["attachment"]["media_type"], "image/png");
    test.drop().await;
}

#[tokio::test]
async fn an_svg_is_kept_as_plain_bytes_so_it_can_never_be_opened_as_a_page() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let issue = call(
        &test,
        &org.principal,
        "issue.create",
        json!({ "title": "Pictures" }),
    )
    .await
    .expect("issue");
    let svg = b"<svg xmlns='http://www.w3.org/2000/svg'><script>window.pwned = 1</script></svg>";
    for media_type in ["image/svg+xml", "IMAGE/SVG+XML; charset=utf-8", "text/html"] {
        let added = call(
            &test,
            &org.principal,
            "attachment.add",
            json!({
                "issue": issue["key"],
                "filename": "logo.svg",
                "media_type": media_type,
                "content_base64": STANDARD.encode(svg),
            }),
        )
        .await
        .expect("the file is kept");
        assert_eq!(
            added["media_type"], "application/octet-stream",
            "{media_type}"
        );
        let read = call(
            &test,
            &org.principal,
            "attachment.read",
            json!({ "attachment_id": added["id"] }),
        )
        .await
        .expect("read");
        assert_eq!(read["attachment"]["media_type"], "application/octet-stream");
        assert_eq!(
            STANDARD
                .decode(read["content_base64"].as_str().expect("content"))
                .expect("base64"),
            svg
        );
    }
    for media_type in ["text/plain,text/html", "text/plain, image/svg+xml", "text"] {
        let error = call(
            &test,
            &org.principal,
            "attachment.add",
            json!({
                "issue": issue["key"],
                "filename": "notes.txt",
                "media_type": media_type,
                "content_base64": STANDARD.encode(b"x"),
            }),
        )
        .await
        .expect_err("a list of types is refused");
        assert_eq!(
            error.code,
            ErrorCode::InvalidInput,
            "{media_type}: {}",
            error.message
        );
    }
    test.drop().await;
}

#[tokio::test]
async fn bad_attachments_are_refused_and_other_organizations_see_nothing() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let bravo = test.organization("bravo", "BRV").await;
    let issue = call(
        &test,
        &alpha.principal,
        "issue.create",
        json!({ "title": "Mine" }),
    )
    .await
    .expect("issue");
    let other = call(
        &test,
        &alpha.principal,
        "issue.create",
        json!({ "title": "Other" }),
    )
    .await
    .expect("issue");
    let comment_on_other = call(
        &test,
        &alpha.principal,
        "comment.add",
        json!({ "issue": other["id"], "body": "Elsewhere" }),
    )
    .await
    .expect("comment");
    let add = |principal: Principal, issue: Value, filename: &str, content: &str| {
        let test = &test;
        let filename = filename.to_owned();
        let content = content.to_owned();
        async move {
            call(
                test,
                &principal,
                "attachment.add",
                json!({ "issue": issue, "filename": filename, "media_type": "text/plain",
                    "content_base64": content }),
            )
            .await
        }
    };
    let ok = STANDARD.encode(b"hello");
    for (filename, content) in [
        ("../etc/passwd", ok.as_str()),
        ("", ok.as_str()),
        ("a.txt", "not base64!"),
        ("a.txt", ""),
    ] {
        let error = add(
            alpha.principal.clone(),
            issue["id"].clone(),
            filename,
            content,
        )
        .await
        .expect_err("refused");
        assert_eq!(error.code, ErrorCode::InvalidInput, "{filename:?}: {error}");
    }
    let too_big = STANDARD.encode(vec![0u8; 10 * 1024 * 1024 + 1]);
    let error = add(
        alpha.principal.clone(),
        issue["id"].clone(),
        "big.bin",
        &too_big,
    )
    .await
    .expect_err("too big");
    assert_eq!(error.code, ErrorCode::InvalidInput);
    let error = call(
        &test,
        &alpha.principal,
        "attachment.add",
        json!({ "issue": issue["id"], "comment_id": comment_on_other["comment"]["id"],
            "filename": "a.txt", "media_type": "text/plain", "content_base64": ok }),
    )
    .await
    .expect_err("a comment of another issue");
    assert_eq!(error.code, ErrorCode::NotFound);

    let added = add(alpha.principal.clone(), issue["id"].clone(), "a.txt", &ok)
        .await
        .expect("attach");
    let error = add(bravo.principal.clone(), issue["id"].clone(), "b.txt", &ok)
        .await
        .expect_err("another organization's issue");
    assert_eq!(error.code, ErrorCode::NotFound);
    let error = call(
        &test,
        &bravo.principal,
        "attachment.list",
        json!({ "issue": issue["id"] }),
    )
    .await
    .expect_err("list");
    assert_eq!(error.code, ErrorCode::NotFound);
    let error = call(
        &test,
        &bravo.principal,
        "attachment.read",
        json!({ "attachment_id": added["id"] }),
    )
    .await
    .expect_err("read");
    assert_eq!(error.code, ErrorCode::NotFound);
    test.drop().await;
}
