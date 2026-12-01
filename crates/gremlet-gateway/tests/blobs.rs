use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use ed25519_dalek::{Signer as _, SigningKey};
use gremlet_core::blob::{BlobHash, MAX_WORKER_BLOB_BYTES};
use gremlet_core::id::{OrganizationId, WorkerId};
use gremlet_core::model::Via;
use gremlet_core::worker::{WorkerCredential, WorkerStore as _};
use gremlet_gateway::{Gateway, GatewayConfig};
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use gremlet_ops::{BlobReadAuthorization, BlobServiceError, BlobStore, Platform, Registry};
use gremlet_proto::v1::{EnrollRequest, TokenRequest};
use gremlet_proto::{auth_message, paths};
use gremlet_worker::{Api, ApiError};
use serde_json::json;
use sha2::{Digest, Sha256};
use tower::ServiceExt as _;

struct Grant {
    hash: BlobHash,
    workers: Mutex<Vec<(OrganizationId, WorkerId)>>,
}

#[async_trait]
impl BlobReadAuthorization for Grant {
    async fn may_read(
        &self,
        worker: &WorkerCredential,
        hash: BlobHash,
    ) -> Result<bool, BlobServiceError> {
        Ok(hash == self.hash
            && self
                .workers
                .lock()
                .expect("grant state")
                .contains(&(worker.organization_id, worker.worker_id)))
    }
}

async fn register(
    test: &TestPlatform,
    org: &TestOrganization,
    key: &SigningKey,
    host: &str,
) -> EnrollRequest {
    let issued = test
        .platform
        .call(
            org.principal.clone(),
            Via::Api,
            "enrollment_token.create",
            json!({}),
        )
        .await
        .expect("enrollment token");
    let token = issued["token"].as_str().expect("token field");
    EnrollRequest {
        enrollment_token: token.to_owned(),
        public_key: key.verifying_key().to_bytes().to_vec(),
        hostname: host.to_owned(),
        os: "linux".into(),
        arch: "x86_64".into(),
        worker_version: "0.0.0".into(),
    }
}

async fn authorize(api: &Api, id: WorkerId, instance: &str, key: &SigningKey) -> String {
    let challenge = api.challenge(&id.to_string()).await.expect("challenge");
    let signature = key.sign(&auth_message(instance, &challenge.nonce));
    api.token(&TokenRequest {
        worker_id: id.to_string(),
        nonce: challenge.nonce,
        signature: signature.to_bytes().to_vec(),
    })
    .await
    .expect("worker token")
    .access_token
}

async fn raw(
    router: &Router,
    method: Method,
    path: &str,
    token: &str,
    body: impl Into<Body>,
) -> StatusCode {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(body.into())
        .expect("request");
    router
        .clone()
        .oneshot(request)
        .await
        .expect("response")
        .status()
}

#[tokio::test]
async fn worker_blobs_are_immutable_and_downloads_require_a_tenant_manifest_grant() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let bravo = test.organization("bravo", "BRV").await;
    let scratch = tempfile::tempdir().expect("scratch directory");
    let objects = BlobStore::local(scratch.path()).expect("open blobs");
    let platform = Platform::new(
        test.database().clone(),
        Registry::standard(),
        gremlet_ops::Keyring::new(gremlet_ops::testing::master_key()),
    )
    .with_blob_store(objects);
    let instance = platform
        .instance_id()
        .await
        .expect("instance id")
        .to_string();
    let service = platform.blobs().expect("blob service");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let origin = format!("http://{}", listener.local_addr().expect("address"));
    let api = Api::new(&origin).expect("worker client");

    let bytes = b"one immutable chunk";
    let hash = BlobHash::digest(bytes);
    let grant = Arc::new(Grant {
        hash,
        workers: Mutex::new(Vec::new()),
    });
    let gateway = Gateway::with_blobs(
        GatewayConfig::new(instance.clone(), None),
        platform.worker_store(),
        service.clone().with_read_authorization(grant.clone()),
    );
    let router = gateway.router();
    let server = router.clone();
    let task = tokio::spawn(async move { axum::serve(listener, server).await.expect("serve") });

    let mut workers = Vec::new();
    for (n, org) in [(1, &alpha), (2, &alpha), (3, &bravo)] {
        let key = SigningKey::from_bytes(&[n; 32]);
        let request = register(&test, org, &key, &format!("worker-{n}")).await;
        let enrolled = api.enroll(&request).await.expect("enroll");
        let id: WorkerId = enrolled.worker_id.parse().expect("worker id");
        let token = authorize(&api, id, &instance, &key).await;
        workers.push((id, token));
    }
    let (uploader_id, uploader) = &workers[0];
    let (_, sibling) = &workers[1];
    let (outside_id, outside) = &workers[2];
    let path = format!("{}{hash}", paths::BLOB_PREFIX);

    assert!(matches!(
        api.head_blob("not-a-token", hash).await,
        Err(ApiError::Status { status: 401, .. })
    ));
    let expired = "expired-fixture-token";
    test.database()
        .create_token(
            Sha256::digest(expired.as_bytes()).into(),
            *uploader_id,
            SystemTime::now() - Duration::from_secs(1),
        )
        .await
        .expect("expired token fixture");
    assert!(matches!(
        api.head_blob(expired, hash).await,
        Err(ApiError::Status { status: 401, .. })
    ));
    assert!(
        !api.head_blob(uploader, hash)
            .await
            .expect("probe empty store")
    );
    assert_eq!(
        raw(&router, Method::PUT, &path, uploader, "wrong contents").await,
        StatusCode::UNPROCESSABLE_ENTITY,
    );
    assert!(
        !api.head_blob(uploader, hash)
            .await
            .expect("mismatch did not leave a receipt")
    );
    assert_eq!(
        raw(
            &router,
            Method::PUT,
            &path,
            uploader,
            vec![0_u8; MAX_WORKER_BLOB_BYTES + 1],
        )
        .await,
        StatusCode::PAYLOAD_TOO_LARGE,
    );
    let bad_path = format!("{}NOT-A-HASH", paths::BLOB_PREFIX);
    assert_eq!(
        raw(&router, Method::HEAD, &bad_path, uploader, Body::empty()).await,
        StatusCode::BAD_REQUEST,
    );

    api.put_blob(uploader, hash, bytes).await.expect("upload");
    api.put_blob(uploader, hash, bytes).await.expect("retry");
    assert!(api.head_blob(uploader, hash).await.expect("own upload"));
    for token in [sibling, outside] {
        assert!(
            !api.head_blob(token, hash)
                .await
                .expect("inaccessible chunk")
        );
    }
    assert_eq!(
        api.get_blob(uploader, hash, bytes.len())
            .await
            .expect("no grant"),
        None
    );

    grant
        .workers
        .lock()
        .expect("grant state")
        .extend([(alpha.id, *uploader_id), (bravo.id, *outside_id)]);
    assert_eq!(
        api.get_blob(uploader, hash, bytes.len())
            .await
            .expect("granted"),
        Some(bytes.to_vec())
    );
    assert_eq!(
        api.get_blob(sibling, hash, bytes.len())
            .await
            .expect("different worker"),
        None
    );
    assert_eq!(
        api.get_blob(outside, hash, bytes.len())
            .await
            .expect("different tenant"),
        None
    );
    assert!(
        !api.head_blob(outside, hash)
            .await
            .expect("foreign receipt is invisible")
    );

    grant.workers.lock().expect("grant state").clear();
    assert_eq!(
        api.get_blob(uploader, hash, bytes.len())
            .await
            .expect("grant withdrawn"),
        None
    );
    assert!(
        api.head_blob(uploader, hash)
            .await
            .expect("upload receipt remains")
    );
    task.abort();
    let _ = task.await;
    test.drop().await;
}
