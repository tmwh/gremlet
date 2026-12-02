use futures_util::TryStreamExt;

use super::*;

const TEST_BYTES: Bytes = Bytes::from_static(b"document bytes");
const MASTER: [u8; KEY_BYTES] = [9; KEY_BYTES];

fn keys(org: OrganizationId, versions: &[i32]) -> OrganizationKeys {
    let master = MasterKey::from_bytes(&MASTER);
    OrganizationKeys::new(
        org,
        versions
            .iter()
            .map(|&version| master.generate(org, version).expect("a data key").0),
    )
    .expect("keys")
}

/// The same data keys, unwrapped again, with any newer versions added.
fn rotate(org: OrganizationId, wrapped: &[(i32, WrappedKey)], new: i32) -> OrganizationKeys {
    let master = MasterKey::from_bytes(&MASTER);
    let mut all: Vec<_> = wrapped
        .iter()
        .map(|(version, key)| master.unwrap(org, *version, key).expect("unwraps"))
        .collect();
    all.push(master.generate(org, new).expect("a data key").0);
    OrganizationKeys::new(org, all).expect("keys")
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

async fn raw(store: &BlobStore, org: OrganizationId, hash: BlobHash) -> Bytes {
    store
        .objects
        .get(&BlobStore::path(org, hash))
        .await
        .expect("raw GET")
        .bytes()
        .await
        .expect("raw bytes")
}

async fn backend_contract(store: &BlobStore) {
    let org = OrganizationId::new();
    let other = OrganizationId::new();
    let org_keys = keys(org, &[1]);
    let other_keys = keys(other, &[1]);
    let hash = BlobHash::digest(&TEST_BYTES);

    assert!(
        !store
            .exists(org, hash)
            .await
            .expect("HEAD for missing blob")
    );
    assert_eq!(
        store
            .get(org, hash, 1, Some(&org_keys))
            .await
            .expect("GET for missing blob"),
        None
    );
    assert!(matches!(
        store
            .put(org, hash, Bytes::from_static(b"wrong bytes"), &org_keys)
            .await,
        Err(BlobError::HashMismatch)
    ));
    assert!(matches!(
        store.put(org, hash, TEST_BYTES, &other_keys).await,
        Err(BlobError::WrongOrganization)
    ));
    assert!(
        !store
            .exists(org, hash)
            .await
            .expect("bad upload created no blob")
    );

    let (first, second) = tokio::join!(
        store.put(org, hash, TEST_BYTES, &org_keys),
        store.put(org, hash, TEST_BYTES, &org_keys),
    );
    assert_eq!(first.expect("atomic create or matching duplicate"), 1);
    assert_eq!(second.expect("atomic create or matching duplicate"), 1);
    assert!(store.exists(org, hash).await.expect("HEAD after upload"));
    let stored = raw(store, org, hash).await;
    assert!(
        !contains(&stored, &TEST_BYTES),
        "the backend holds ciphertext, not the plaintext"
    );
    assert_eq!(OrganizationKeys::object_version(&stored), Some(1));
    assert_eq!(
        store
            .get(org, hash, 1, Some(&org_keys))
            .await
            .expect("GET after upload"),
        Some(TEST_BYTES),
    );
    assert!(matches!(
        store.get(org, hash, 1, None).await,
        Err(BlobError::KeysRequired)
    ));
    assert!(matches!(
        store.get(org, hash, 1, Some(&other_keys)).await,
        Err(BlobError::WrongOrganization)
    ));

    assert!(!store.exists(other, hash).await.expect("other tenant HEAD"));
    assert_eq!(
        store
            .get(other, hash, 1, Some(&other_keys))
            .await
            .expect("other tenant GET"),
        None
    );
    store
        .put(other, hash, TEST_BYTES, &other_keys)
        .await
        .expect("same content in other tenant");

    let moved = raw(store, other, hash).await;
    let path = BlobStore::path(org, hash);
    store
        .objects
        .put(&path, moved.clone().into())
        .await
        .expect("move another tenant's object here");
    assert!(
        matches!(
            store.get(org, hash, 1, Some(&org_keys)).await,
            Err(BlobError::IntegrityMismatch)
        ),
        "another tenant's ciphertext does not open here"
    );

    let tampered = Bytes::from_static(b"corrupt bytes!");
    store
        .objects
        .put(&path, tampered.clone().into())
        .await
        .expect("inject corrupt object");
    assert!(matches!(
        store.get(org, hash, 1, Some(&org_keys)).await,
        Err(BlobError::IntegrityMismatch)
    ));
    assert!(matches!(
        store.get(org, hash, PLAINTEXT_KEY_VERSION, None).await,
        Err(BlobError::IntegrityMismatch)
    ));
    assert!(matches!(
        store.put(org, hash, TEST_BYTES, &org_keys).await,
        Err(BlobError::IntegrityMismatch),
    ));
    assert_eq!(
        raw(store, org, hash).await,
        tampered,
        "a conditional create must not overwrite an object, even if it is corrupt",
    );
    assert_eq!(
        store
            .get(other, hash, 1, Some(&other_keys))
            .await
            .expect("other tenant's stored blob"),
        Some(TEST_BYTES),
    );

    let listed = |before| async move {
        store
            .stored_before(org, before)
            .try_collect::<Vec<_>>()
            .await
            .expect("list objects")
    };
    let hour = std::time::Duration::from_secs(60 * 60);
    assert_eq!(
        listed(SystemTime::now() + hour).await,
        vec![hash],
        "only this tenant's object is listed"
    );
    assert!(
        listed(SystemTime::now() - hour).await.is_empty(),
        "an object written since is not listed"
    );

    store.delete(org, hash).await.expect("delete an object");
    assert!(!store.exists(org, hash).await.expect("HEAD after delete"));
    store
        .delete(org, hash)
        .await
        .expect("deleting a missing object is not an error");
    assert!(
        store
            .exists(other, hash)
            .await
            .expect("other tenant HEAD after delete"),
        "deleting one tenant's object leaves another's with the same content"
    );

    plaintext_objects_stay_readable(store).await;
    rotation_keeps_older_versions_readable(store).await;
}

/// Objects written before envelope encryption are key version zero: they read without
/// keys, and putting the same content again keeps them as they are.
async fn plaintext_objects_stay_readable(store: &BlobStore) {
    let org = OrganizationId::new();
    let org_keys = keys(org, &[1]);
    let hash = BlobHash::digest(&TEST_BYTES);
    store
        .objects
        .put(&BlobStore::path(org, hash), TEST_BYTES.into())
        .await
        .expect("a plaintext object from before encryption");
    assert_eq!(
        store
            .get(org, hash, PLAINTEXT_KEY_VERSION, None)
            .await
            .expect("plaintext read"),
        Some(TEST_BYTES)
    );
    assert_eq!(
        store
            .put(org, hash, TEST_BYTES, &org_keys)
            .await
            .expect("a duplicate of a plaintext object"),
        PLAINTEXT_KEY_VERSION
    );
    assert_eq!(raw(store, org, hash).await, TEST_BYTES);
    assert!(
        matches!(
            store.get(org, hash, 1, Some(&org_keys)).await,
            Err(BlobError::IntegrityMismatch)
        ),
        "a plaintext object is not accepted where the index records a sealed one"
    );
}

/// After a new key version, objects under the older one still open, new objects are
/// sealed under the new one, and a duplicate keeps its original version.
async fn rotation_keeps_older_versions_readable(store: &BlobStore) {
    let org = OrganizationId::new();
    let master = MasterKey::from_bytes(&MASTER);
    let (first, wrapped) = master.generate(org, 1).expect("version 1");
    let before = OrganizationKeys::new(org, [first]).expect("keys");
    let old = BlobHash::digest(&TEST_BYTES);
    assert_eq!(
        store
            .put(org, old, TEST_BYTES, &before)
            .await
            .expect("stored under 1"),
        1
    );

    let after = rotate(org, &[(1, wrapped)], 2);
    assert_eq!(after.current_version(), 2);
    assert_eq!(
        store
            .get(org, old, 1, Some(&after))
            .await
            .expect("version 1 still opens"),
        Some(TEST_BYTES)
    );
    assert_eq!(
        store
            .put(org, old, TEST_BYTES, &after)
            .await
            .expect("duplicate"),
        1
    );
    let fresh_bytes = Bytes::from_static(b"written after rotation");
    let fresh = BlobHash::digest(&fresh_bytes);
    assert_eq!(
        store
            .put(org, fresh, fresh_bytes.clone(), &after)
            .await
            .expect("stored under 2"),
        2
    );
    assert_eq!(
        OrganizationKeys::object_version(&raw(store, org, fresh).await),
        Some(2)
    );
    assert_eq!(
        store
            .get(org, fresh, 2, Some(&after))
            .await
            .expect("version 2 opens"),
        Some(fresh_bytes)
    );
    assert!(matches!(
        store.get(org, fresh, 2, Some(&before)).await,
        Err(BlobError::Envelope(EnvelopeError::UnknownKeyVersion(2)))
    ));
    assert!(matches!(
        store.get(org, fresh, 1, Some(&after)).await,
        Err(BlobError::IntegrityMismatch)
    ));
}

#[tokio::test]
async fn listing_an_organizations_objects_leaves_out_other_ones() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let store = BlobStore::local(dir.path()).expect("open objects");
    let org = OrganizationId::new();
    let org_keys = keys(org, &[1]);
    let mut hashes = Vec::new();
    for n in 0..5 {
        let bytes = Bytes::from(format!("object {n}"));
        let hash = BlobHash::digest(&bytes);
        store.put(org, hash, bytes, &org_keys).await.expect("put");
        hashes.push(hash);
    }
    let after = SystemTime::now() + std::time::Duration::from_secs(60);
    let someone_else = OrganizationId::new();
    let mut listed: Vec<_> = store
        .stored_before(org, after)
        .try_collect()
        .await
        .expect("list");
    let mut expected = hashes.clone();
    listed.sort();
    expected.sort();
    assert_eq!(
        listed, expected,
        "every object of the organization, and none of another's"
    );
    listed.clear();
    listed.extend(
        store
            .stored_before(someone_else, after)
            .try_collect::<Vec<_>>()
            .await
            .expect("list another organization"),
    );
    assert!(listed.is_empty(), "another organization has no objects");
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
    let org_keys = keys(org, &[1]);
    let hash = BlobHash::digest(&TEST_BYTES);
    {
        let store = BlobStore::local(&root).expect("create local store");
        store
            .put(org, hash, TEST_BYTES, &org_keys)
            .await
            .expect("write blob");
    }
    let store = BlobStore::local(&root).expect("reopen local store");
    assert_eq!(
        store
            .get(org, hash, 1, Some(&org_keys))
            .await
            .expect("read persisted blob"),
        Some(TEST_BYTES)
    );
    let file = std::fs::read(root.join(org.to_string()).join(hash.to_string()))
        .expect("read tenant-qualified file");
    assert!(!contains(&file, &TEST_BYTES), "the file on disk is sealed");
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
