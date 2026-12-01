use super::*;

const MASTER: [u8; KEY_BYTES] = [7; KEY_BYTES];
const PLAINTEXT: &[u8] = b"plaintext-marker-5d1f";

fn keys(master: &MasterKey, org: OrganizationId, versions: &[i32]) -> OrganizationKeys {
    OrganizationKeys::new(
        org,
        versions
            .iter()
            .map(|&version| master.generate(org, version).expect("a data key").0),
    )
    .expect("at least one key")
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[test]
fn master_keys_parse_from_base64_and_errors_repeat_nothing() {
    let text = STANDARD.encode(MASTER);
    let parsed = MasterKey::parse(&format!("  {text}\n")).expect("padded base64");
    assert_eq!(parsed.id(), MasterKey::from_bytes(&MASTER).id());
    let unpadded = STANDARD_NO_PAD.encode(MASTER);
    assert_eq!(
        MasterKey::parse(&unpadded).expect("unpadded base64").id(),
        parsed.id()
    );
    for bad in [
        String::new(),
        "not-base64-marker!".to_owned(),
        STANDARD.encode([7u8; 31]),
        STANDARD.encode([7u8; 33]),
        format!("{text}junkmarker"),
    ] {
        let error = MasterKey::parse(&bad).expect_err("malformed");
        assert_eq!(error, EnvelopeError::MalformedMasterKey);
        let shown = format!("{error} {error:?}");
        assert!(
            !shown.contains("marker") && !shown.contains(&text),
            "{shown}"
        );
    }
    let shown = format!("{parsed:?}");
    assert!(!shown.contains(&text) && !shown.contains("0707"), "{shown}");
}

#[test]
fn a_wrapped_data_key_opens_only_for_its_organization_version_and_master_key() {
    let master = MasterKey::from_bytes(&MASTER);
    let org = OrganizationId::new();
    let (key, wrapped) = master.generate(org, 1).expect("a data key");
    assert_eq!(wrapped.master_key_id, master.id());
    assert!(!contains(&wrapped.ciphertext, key.key.as_ref()));
    let unwrapped = master.unwrap(org, 1, &wrapped).expect("unwraps");
    assert_eq!(*unwrapped.key, *key.key);
    assert!(!format!("{unwrapped:?}").contains("7, 7"));

    let other_master = MasterKey::from_bytes(&[8; KEY_BYTES]);
    assert_ne!(other_master.id(), master.id());
    assert_eq!(
        other_master.unwrap(org, 1, &wrapped).err(),
        Some(EnvelopeError::Authentication)
    );
    let mut relabelled = wrapped.clone();
    relabelled.master_key_id = other_master.id();
    assert!(other_master.unwrap(org, 1, &relabelled).is_err());
    assert!(master.unwrap(OrganizationId::new(), 1, &wrapped).is_err());
    assert!(master.unwrap(org, 2, &wrapped).is_err());
}

#[test]
fn values_open_only_with_their_identity_and_survive_rotation() {
    let master = MasterKey::from_bytes(&MASTER);
    let org = OrganizationId::new();
    let identity: &[&[u8]] = &[b"row-1", b"NAME"];
    let first = keys(&master, org, &[1]);
    let sealed = first.seal_value(identity, PLAINTEXT).expect("seals");
    assert_eq!(sealed.key_version, 1);
    assert!(!contains(&sealed.ciphertext, PLAINTEXT));
    assert_eq!(
        first
            .open_value(identity, &sealed)
            .expect("opens")
            .as_slice(),
        PLAINTEXT
    );
    assert_ne!(
        first.seal_value(identity, PLAINTEXT).expect("seals").nonce,
        sealed.nonce,
        "every seal takes a fresh nonce"
    );

    assert!(first.open_value(&[b"row-2", b"NAME"], &sealed).is_err());
    assert!(first.open_value(&[b"row-1", b"OTHER"], &sealed).is_err());
    assert!(first.open_value(&[b"row-1NAME"], &sealed).is_err());
    let mut tampered = sealed.clone();
    tampered.ciphertext[0] ^= 1;
    assert_eq!(
        first.open_value(identity, &tampered).err(),
        Some(EnvelopeError::Authentication)
    );
    let mut relabelled = sealed.clone();
    relabelled.key_version = 2;
    assert_eq!(
        first.open_value(identity, &relabelled).err(),
        Some(EnvelopeError::UnknownKeyVersion(2))
    );
    let other_org = keys(&master, OrganizationId::new(), &[1]);
    assert!(other_org.open_value(identity, &sealed).is_err());

    let (old, old_wrapped) = master.generate(org, 1).expect("version 1");
    let (new, _) = master.generate(org, 2).expect("version 2");
    let before = OrganizationKeys::new(org, [master.unwrap(org, 1, &old_wrapped).expect("v1")])
        .expect("keys");
    let sealed = before
        .seal_value(identity, PLAINTEXT)
        .expect("seals under 1");
    let rotated = OrganizationKeys::new(org, [old, new]).expect("keys");
    assert_eq!(rotated.current_version(), 2);
    assert_eq!(
        rotated
            .open_value(identity, &sealed)
            .expect("old version opens")
            .as_slice(),
        PLAINTEXT
    );
    assert_eq!(
        rotated
            .seal_value(identity, PLAINTEXT)
            .expect("seals")
            .key_version,
        2
    );
}

#[test]
fn objects_are_sealed_with_a_header_and_bound_to_tenant_and_hash() {
    let master = MasterKey::from_bytes(&MASTER);
    let org = OrganizationId::new();
    let hash = BlobHash::digest(PLAINTEXT);
    let keys = keys(&master, org, &[1, 3]);
    let sealed = keys.seal_object(hash, PLAINTEXT).expect("seals");
    assert_eq!(&sealed[..4], b"GRE1");
    assert_eq!(OrganizationKeys::object_version(&sealed), Some(3));
    assert_eq!(
        sealed.len(),
        OBJECT_HEADER_BYTES + PLAINTEXT.len() + TAG_BYTES
    );
    assert!(!contains(&sealed, PLAINTEXT));
    assert_eq!(keys.open_object(hash, &sealed).expect("opens"), PLAINTEXT);

    assert!(
        keys.open_object(BlobHash::digest(b"other"), &sealed)
            .is_err()
    );
    let other = self::keys(&master, OrganizationId::new(), &[3]);
    assert!(other.open_object(hash, &sealed).is_err());
    for index in [4, 10, sealed.len() - 1] {
        let mut tampered = sealed.clone();
        tampered[index] ^= 1;
        assert!(keys.open_object(hash, &tampered).is_err(), "byte {index}");
    }
    assert_eq!(OrganizationKeys::object_version(PLAINTEXT), None);
    assert_eq!(
        keys.open_object(hash, PLAINTEXT).err(),
        Some(EnvelopeError::MalformedObject)
    );
    let mut zero = sealed.clone();
    zero[4..8].copy_from_slice(&0i32.to_be_bytes());
    assert_eq!(OrganizationKeys::object_version(&zero), None);
}

#[test]
fn an_instance_secret_opens_only_under_its_name_and_master_key() {
    let master = MasterKey::from_bytes(&MASTER);
    let sealed = master
        .seal_instance_secret("github_app.private_key", PLAINTEXT)
        .expect("sealed");
    assert!(!contains(&sealed.ciphertext, PLAINTEXT));
    assert_eq!(
        master
            .open_instance_secret("github_app.private_key", &sealed)
            .expect("opened")
            .as_slice(),
        PLAINTEXT
    );
    assert_eq!(
        master.open_instance_secret("github_app.webhook_secret", &sealed),
        Err(EnvelopeError::Authentication)
    );
    let other = MasterKey::from_bytes(&[8; KEY_BYTES]);
    assert_eq!(
        other.open_instance_secret("github_app.private_key", &sealed),
        Err(EnvelopeError::Authentication)
    );
    let mut forged = sealed.clone();
    forged.master_key_id = other.id();
    assert_eq!(
        other.open_instance_secret("github_app.private_key", &forged),
        Err(EnvelopeError::Authentication)
    );
}
