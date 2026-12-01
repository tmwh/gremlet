use super::*;

const TEST_BYTES: Bytes = Bytes::from_static(b"document bytes");

async fn backend_contract(store: &BlobStore) {
    let org = OrganizationId::new();
    let other = OrganizationId::new();
    let hash = BlobHash::digest(&TEST_BYTES);

    assert!(
        !store
            .exists(org, hash)
            .await
            .expect("HEAD for missing blob")
    );
    assert_eq!(
        store.get(org, hash).await.expect("GET for missing blob"),
        None
    );
    assert!(matches!(
        store
            .put(org, hash, Bytes::from_static(b"wrong bytes"))
            .await,
        Err(BlobError::HashMismatch)
    ));
    assert!(
        !store
            .exists(org, hash)
            .await
            .expect("bad upload created no blob")
    );

    let (first, second) = tokio::join!(
        store.put(org, hash, TEST_BYTES),
        store.put(org, hash, TEST_BYTES),
    );
    first.expect("atomic create or matching duplicate");
    second.expect("atomic create or matching duplicate");
    assert!(store.exists(org, hash).await.expect("HEAD after upload"));
    assert_eq!(
        store.get(org, hash).await.expect("GET after upload"),
        Some(TEST_BYTES),
    );

    assert!(!store.exists(other, hash).await.expect("other tenant HEAD"));
    assert_eq!(
        store.get(other, hash).await.expect("other tenant GET"),
        None
    );
    store
        .put(other, hash, TEST_BYTES)
        .await
        .expect("same content in other tenant");

    let tampered = Bytes::from_static(b"corrupt bytes!");
    let path = BlobStore::path(org, hash);
    store
        .objects
        .put(&path, tampered.clone().into())
        .await
        .expect("inject corrupt object");
    assert!(matches!(
        store.get(org, hash).await,
        Err(BlobError::IntegrityMismatch)
    ));
    assert!(matches!(
        store.put(org, hash, TEST_BYTES).await,
        Err(BlobError::IntegrityMismatch),
    ));
    assert_eq!(
        store
            .objects
            .get(&path)
            .await
            .expect("raw GET")
            .bytes()
            .await
            .expect("raw bytes"),
        tampered,
        "a conditional create must not overwrite an object, even if it is corrupt",
    );
    assert_eq!(
        store
            .get(other, hash)
            .await
            .expect("other tenant's stored blob"),
        Some(TEST_BYTES),
    );
}

#[tokio::test]
async fn local_backend_contract() {
    let temp = tempfile::tempdir().expect("temp directory");
    let root = temp.path().join("objects");
    let store = BlobStore::local(&root).expect("create local store");
    backend_contract(&store).await;
}

#[tokio::test]
async fn local_backend_reopens_persisted_bytes() {
    let temp = tempfile::tempdir().expect("temp directory");
    let root = temp.path().join("objects");
    let org = OrganizationId::new();
    let hash = BlobHash::digest(&TEST_BYTES);
    {
        let store = BlobStore::local(&root).expect("create local store");
        store.put(org, hash, TEST_BYTES).await.expect("write blob");
    }
    let store = BlobStore::local(&root).expect("reopen local store");
    assert_eq!(
        store.get(org, hash).await.expect("read persisted blob"),
        Some(TEST_BYTES)
    );
    assert_eq!(
        std::fs::read(root.join(org.to_string()).join(hash.to_string()))
            .expect("read tenant-qualified file"),
        TEST_BYTES
    );
}

#[test]
fn local_backend_rejects_a_file_as_root() {
    let file = tempfile::NamedTempFile::new().expect("temp file");
    assert!(matches!(
        BlobStore::local(file.path()),
        Err(BlobError::LocalRoot(_))
    ));
}

#[cfg(unix)]
#[test]
fn local_backend_creates_private_directories_without_rewriting_existing_modes() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempfile::tempdir().expect("temp directory");
    let existing = temp.path().join("existing");
    std::fs::create_dir(&existing).expect("create existing directory");
    std::fs::set_permissions(&existing, std::fs::Permissions::from_mode(0o750))
        .expect("set mode of existing directory");
    let root = existing.join("parent").join("objects");
    BlobStore::local(&root).expect("create local store");
    BlobStore::local(&existing).expect("open an existing root");
    for path in [&root, &existing.join("parent")] {
        assert_eq!(
            path.metadata()
                .expect("object directory metadata")
                .permissions()
                .mode()
                & 0o077,
            0
        );
    }
    assert_eq!(
        existing
            .metadata()
            .expect("existing directory metadata")
            .permissions()
            .mode()
            & 0o777,
        0o750
    );
}

fn test_s3_config(endpoint: &str) -> S3Config {
    S3Config {
        bucket: "storage-contract".into(),
        region: "us-east-1".into(),
        endpoint: Some(endpoint.into()),
        access_key_id: Some("contract-test-access".into()),
        secret_access_key: Some("contract-test-secret".into()),
        session_token: None,
        allow_http: false,
    }
}

#[test]
fn s3_config_validates_without_disclosing_secrets() {
    for endpoint in [
        "ftp://localhost",
        "https:localhost",
        "http://127.0.0.1:7070",
        "https://access:do-not-log@localhost",
        "https://localhost?token=do-not-log",
        "https://localhost#token=do-not-log",
        "not a URL: do-not-log",
    ] {
        let error = BlobStore::s3(test_s3_config(endpoint))
            .err()
            .expect("invalid S3 endpoint");
        assert!(matches!(error, BlobError::S3Config(_)));
        assert!(!format!("{error:?} {error}").contains("do-not-log"));
    }
    let mut config = test_s3_config("https://localhost");
    config.secret_access_key = None;
    assert!(matches!(BlobStore::s3(config), Err(BlobError::S3Config(_))));

    for bucket in [" ", "Uppercase", "127.0.0.1", "a..bucket", "abc/bucket"] {
        let mut config = test_s3_config("https://localhost");
        config.bucket = bucket.into();
        assert!(matches!(BlobStore::s3(config), Err(BlobError::S3Config(_))));
    }
    assert!(BlobStore::s3(test_s3_config("https://localhost")).is_ok());
}

#[tokio::test]
#[ignore = "requires the disposable S3 server provisioned in storage.yml"]
async fn s3_backend_contract_us14_3_us16_2_us22_2() {
    let endpoint = std::env::var("GREMLET_TEST_S3_ENDPOINT").expect("S3 contract endpoint");
    let mut config = test_s3_config(&endpoint);
    config.allow_http = true;
    config.access_key_id =
        Some(std::env::var("GREMLET_TEST_S3_ACCESS").expect("S3 contract access key"));
    config.secret_access_key =
        Some(std::env::var("GREMLET_TEST_S3_SECRET").expect("S3 contract secret key"));
    let store = BlobStore::s3(config).expect("create S3 store");
    backend_contract(&store).await;
}
