//! Web push straight from the instance (architecture section 12.3), with no relay: a payload is
//! encrypted to the browser's subscription (RFC 8291, the aes128gcm coding of RFC 8188), signed
//! with the instance's VAPID key (RFC 8292), and posted to the endpoint the browser's push service
//! gave. Push services see only ciphertext.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use gremlet_core::address::forbidden;
use hkdf::Hkdf;
use ring::rand::{SecureRandom as _, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair as _};
use ring::{aead, agreement};
use sha2::Sha256;
use time::OffsetDateTime;
use url::Url;
use zeroize::Zeroizing;

/// An uncompressed P-256 point: the browser's `p256dh` key and the VAPID public key.
pub const PUBLIC_KEY_LEN: usize = 65;
/// The browser's `auth` secret.
pub const AUTH_SECRET_LEN: usize = 16;
/// The one record a push message is (RFC 8291, section 4).
const RECORD_SIZE: u32 = 4096;
const SALT_LEN: usize = 16;
const HEADER_LEN: usize = SALT_LEN + 4 + 1 + PUBLIC_KEY_LEN;
/// The largest payload one record carries: the record less the header, the tag, and the
/// delimiter.
pub const MAX_PAYLOAD: usize = RECORD_SIZE as usize - HEADER_LEN - 16 - 1;
/// How long a push service keeps a message for a device that is offline.
const TTL_SECONDS: u32 = 24 * 60 * 60;

#[derive(Debug, thiserror::Error)]
pub enum WebPushError {
    #[error("the subscription's keys are not a P-256 public key and a 16-byte secret")]
    InvalidSubscriptionKeys,
    #[error("the VAPID key cannot be read")]
    InvalidVapidKey,
    #[error("a push payload is at most {MAX_PAYLOAD} bytes")]
    PayloadTooLarge,
    #[error("the push endpoint is not an absolute http or https URL")]
    InvalidEndpoint,
    #[error("the push endpoint is {0}, which the instance does not reach")]
    ForbiddenEndpoint(&'static str),
    #[error("a cryptographic operation failed")]
    Crypto,
    #[error("the push client cannot be built: {0}")]
    Client(String),
}

impl From<ring::error::Unspecified> for WebPushError {
    fn from(_: ring::error::Unspecified) -> Self {
        Self::Crypto
    }
}

/// The instance's VAPID key pair (RFC 8292): ECDSA on P-256.
pub struct VapidKey {
    pair: EcdsaKeyPair,
}

impl std::fmt::Debug for VapidKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VapidKey")
            .field("public_key", &self.public_key_base64())
            .finish_non_exhaustive()
    }
}

impl VapidKey {
    /// A new private key, as PKCS#8, to keep as an instance secret.
    pub fn generate() -> Result<Zeroizing<Vec<u8>>, WebPushError> {
        let document =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())?;
        Ok(Zeroizing::new(document.as_ref().to_vec()))
    }

    pub fn from_pkcs8(der: &[u8]) -> Result<Self, WebPushError> {
        let pair =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, der, &SystemRandom::new())
                .map_err(|_| WebPushError::InvalidVapidKey)?;
        Ok(Self { pair })
    }

    /// The uncompressed public key a browser subscribes with (`applicationServerKey`).
    pub fn public_key(&self) -> &[u8] {
        self.pair.public_key().as_ref()
    }

    pub fn public_key_base64(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.public_key())
    }

    /// The signed token for the push service of `endpoint`, valid until `expires` (at most a
    /// day ahead, RFC 8292 section 2). `subject` is a mailto: or https: contact for the push
    /// service's operator.
    pub fn token(
        &self,
        endpoint: &Url,
        subject: &str,
        expires: OffsetDateTime,
    ) -> Result<String, WebPushError> {
        let audience = endpoint.origin().ascii_serialization();
        let header = URL_SAFE_NO_PAD.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = serde_json::json!({
            "aud": audience,
            "exp": expires.unix_timestamp(),
            "sub": subject,
        });
        let claims = URL_SAFE_NO_PAD.encode(claims.to_string());
        let signing_input = format!("{header}.{claims}");
        let signature = self
            .pair
            .sign(&SystemRandom::new(), signing_input.as_bytes())?;
        Ok(format!(
            "{signing_input}.{}",
            URL_SAFE_NO_PAD.encode(signature.as_ref())
        ))
    }
}

/// Encrypts `payload` to a subscription's `p256dh` key and `auth` secret: the whole body of a
/// push message.
pub fn encrypt(p256dh: &[u8], auth: &[u8], payload: &[u8]) -> Result<Vec<u8>, WebPushError> {
    if p256dh.len() != PUBLIC_KEY_LEN || auth.len() != AUTH_SECRET_LEN {
        return Err(WebPushError::InvalidSubscriptionKeys);
    }
    if payload.len() > MAX_PAYLOAD {
        return Err(WebPushError::PayloadTooLarge);
    }
    let rng = SystemRandom::new();
    let private = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng)?;
    let sender_public = private.compute_public_key()?;
    let mut salt = [0; SALT_LEN];
    rng.fill(&mut salt)?;
    let receiver = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, p256dh);
    let shared =
        agreement::agree_ephemeral(private, &receiver, |secret| Zeroizing::new(secret.to_vec()))
            .map_err(|_| WebPushError::InvalidSubscriptionKeys)?;
    seal(
        &shared,
        p256dh,
        sender_public.as_ref(),
        auth,
        &salt,
        payload,
    )
}

/// The content key and nonce of RFC 8291 section 3.4.
fn content_keys(
    shared: &[u8],
    receiver_public: &[u8],
    sender_public: &[u8],
    auth: &[u8],
    salt: &[u8],
) -> Result<([u8; 16], [u8; 12]), WebPushError> {
    let mut key_info = Vec::with_capacity(14 + 2 * PUBLIC_KEY_LEN);
    key_info.extend_from_slice(b"WebPush: info\0");
    key_info.extend_from_slice(receiver_public);
    key_info.extend_from_slice(sender_public);
    let mut ikm = Zeroizing::new([0; 32]);
    Hkdf::<Sha256>::new(Some(auth), shared)
        .expand(&key_info, ikm.as_mut())
        .map_err(|_| WebPushError::Crypto)?;
    let content = Hkdf::<Sha256>::new(Some(salt), ikm.as_ref());
    let mut cek = [0; 16];
    let mut nonce = [0; 12];
    content
        .expand(b"Content-Encoding: aes128gcm\0", &mut cek)
        .and_then(|()| content.expand(b"Content-Encoding: nonce\0", &mut nonce))
        .map_err(|_| WebPushError::Crypto)?;
    Ok((cek, nonce))
}

fn seal(
    shared: &[u8],
    receiver_public: &[u8],
    sender_public: &[u8],
    auth: &[u8],
    salt: &[u8; SALT_LEN],
    payload: &[u8],
) -> Result<Vec<u8>, WebPushError> {
    let (cek, nonce) = content_keys(shared, receiver_public, sender_public, auth, salt)?;
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek)?);
    let mut record = Vec::with_capacity(payload.len() + 17);
    record.extend_from_slice(payload);
    record.push(2);
    key.seal_in_place_append_tag(
        aead::Nonce::assume_unique_for_key(nonce),
        aead::Aad::empty(),
        &mut record,
    )?;
    let mut body = Vec::with_capacity(HEADER_LEN + record.len());
    body.extend_from_slice(salt);
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(PUBLIC_KEY_LEN as u8);
    body.extend_from_slice(sender_public);
    body.extend_from_slice(&record);
    Ok(body)
}

/// Opens a push message as the browser does: for tests that read what was sent.
#[cfg(any(test, feature = "testing"))]
pub fn decrypt(
    receiver: agreement::EphemeralPrivateKey,
    receiver_public: &[u8],
    auth: &[u8],
    body: &[u8],
) -> Result<Vec<u8>, WebPushError> {
    if body.len() < HEADER_LEN + 17 || usize::from(body[SALT_LEN + 4]) != PUBLIC_KEY_LEN {
        return Err(WebPushError::Crypto);
    }
    let salt = &body[..SALT_LEN];
    let sender_public = &body[SALT_LEN + 5..HEADER_LEN];
    let sender = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, sender_public);
    let shared = agreement::agree_ephemeral(receiver, &sender, <[u8]>::to_vec)?;
    open(
        &shared,
        receiver_public,
        sender_public,
        auth,
        salt,
        &body[HEADER_LEN..],
    )
}

#[cfg(any(test, feature = "testing"))]
fn open(
    shared: &[u8],
    receiver_public: &[u8],
    sender_public: &[u8],
    auth: &[u8],
    salt: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>, WebPushError> {
    let (cek, nonce) = content_keys(shared, receiver_public, sender_public, auth, salt)?;
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek)?);
    let mut record = ciphertext.to_vec();
    let plain = key.open_in_place(
        aead::Nonce::assume_unique_for_key(nonce),
        aead::Aad::empty(),
        &mut record,
    )?;
    let end = plain
        .iter()
        .rposition(|byte| *byte != 0)
        .ok_or(WebPushError::Crypto)?;
    if plain[end] != 2 {
        return Err(WebPushError::Crypto);
    }
    Ok(plain[..end].to_vec())
}

/// How soon a push should reach the device (RFC 8030 section 5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urgency {
    Normal,
    High,
}

/// One subscription to push to.
#[derive(Debug, Clone, Copy)]
pub struct Subscription<'a> {
    pub endpoint: &'a str,
    pub p256dh: &'a [u8],
    pub auth: &'a [u8],
}

/// What the push service answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushOutcome {
    Delivered,
    /// 404 or 410: the push service no longer knows the subscription.
    Gone,
    /// Any other answer, no answer in time, or a payload that could not be encrypted.
    Failed(String),
}

/// Sends web push for the instance.
#[derive(Debug)]
pub struct WebPush {
    http: reqwest::Client,
    vapid: VapidKey,
    subject: String,
    allow_private: bool,
}

/// Resolves a push service's name and fails when any of its addresses is one the instance does
/// not reach (`gremlet_core::address`). The client connects only to the addresses it returns,
/// for whatever form of the name it asks about, so a name that rebinds to a private address
/// between registration and a push is refused at the push.
pub(crate) struct CheckedResolver {
    /// Reach loopback addresses, and only those of the forbidden ones. Tests only.
    pub(crate) allow_loopback: bool,
}

/// Why an address may not be reached, if it may not; a loopback one may be with
/// `allow_loopback`.
pub(crate) fn refused(ip: std::net::IpAddr, allow_loopback: bool) -> Option<&'static str> {
    forbidden(ip).filter(|_| !(allow_loopback && ip.to_canonical().is_loopback()))
}

/// An HTTP client for addresses someone outside the instance chose: it follows no redirect,
/// uses no proxy, gives up after `timeout`, and resolves names through `resolver` when one is
/// given, so it reaches no address inside the instance's network.
pub(crate) fn checked_client(
    timeout: Duration,
    resolver: Option<CheckedResolver>,
) -> Result<reqwest::Client, String> {
    use rustls_platform_verifier::BuilderVerifierExt as _;
    let failed = |error: rustls::Error| error.to_string();
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(failed)?
        .with_platform_verifier()
        .map_err(failed)?
        .with_no_client_auth();
    let mut http = reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .user_agent(concat!("gremlet/", env!("CARGO_PKG_VERSION")))
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy();
    if let Some(resolver) = resolver {
        http = http.dns_resolver(Arc::new(resolver));
    }
    http.build().map_err(|error| error.to_string())
}

impl reqwest::dns::Resolve for CheckedResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        let allow_loopback = self.allow_loopback;
        Box::pin(async move {
            let addrs: Vec<SocketAddr> =
                tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            if let Some(kind) = addrs
                .iter()
                .find_map(|addr| refused(addr.ip(), allow_loopback))
            {
                return Err(format!(
                    "{host} resolves to {kind}, which the instance does not reach"
                )
                .into());
            }
            if addrs.is_empty() {
                return Err(format!("{host} has no address").into());
            }
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

impl WebPush {
    /// A sender signing with `vapid`, naming `subject` as the contact, and giving each push
    /// service `timeout` to answer. It reaches loopback, private, link-local, and reserved
    /// addresses only with `allow_private`, which only a test sets.
    pub fn new(
        vapid: VapidKey,
        subject: String,
        timeout: Duration,
        allow_private: bool,
    ) -> Result<Self, WebPushError> {
        let resolver = (!allow_private).then_some(CheckedResolver {
            allow_loopback: false,
        });
        let http = checked_client(timeout, resolver).map_err(WebPushError::Client)?;
        Ok(Self {
            http,
            vapid,
            subject,
            allow_private,
        })
    }

    pub fn vapid(&self) -> &VapidKey {
        &self.vapid
    }

    /// Encrypts `payload` for `subscription` and posts it to its push service.
    pub async fn send(
        &self,
        subscription: Subscription<'_>,
        payload: &[u8],
        urgency: Urgency,
    ) -> PushOutcome {
        match self.request(subscription, payload, urgency) {
            Ok(request) => match request.send().await {
                Ok(response) => match response.status().as_u16() {
                    200..=299 => PushOutcome::Delivered,
                    404 | 410 => PushOutcome::Gone,
                    status => PushOutcome::Failed(format!("the push service answered {status}")),
                },
                Err(error) if error.is_timeout() => {
                    PushOutcome::Failed("the push service did not answer in time".to_owned())
                }
                Err(error) => PushOutcome::Failed(error.to_string()),
            },
            Err(error) => PushOutcome::Failed(error.to_string()),
        }
    }

    fn request(
        &self,
        subscription: Subscription<'_>,
        payload: &[u8],
        urgency: Urgency,
    ) -> Result<reqwest::RequestBuilder, WebPushError> {
        let endpoint: Url = subscription
            .endpoint
            .parse()
            .map_err(|_| WebPushError::InvalidEndpoint)?;
        let ip = match endpoint.host() {
            Some(url::Host::Ipv4(ip)) => Some(std::net::IpAddr::V4(ip)),
            Some(url::Host::Ipv6(ip)) => Some(std::net::IpAddr::V6(ip)),
            Some(url::Host::Domain(_)) => None,
            None => return Err(WebPushError::InvalidEndpoint),
        };
        if !matches!(endpoint.scheme(), "https" | "http") {
            return Err(WebPushError::InvalidEndpoint);
        }
        if let Some(kind) = ip.and_then(forbidden).filter(|_| !self.allow_private) {
            return Err(WebPushError::ForbiddenEndpoint(kind));
        }
        let body = encrypt(subscription.p256dh, subscription.auth, payload)?;
        let token = self.vapid.token(
            &endpoint,
            &self.subject,
            OffsetDateTime::now_utc() + time::Duration::hours(12),
        )?;
        Ok(self
            .http
            .post(endpoint)
            .header(
                "authorization",
                format!("vapid t={token}, k={}", self.vapid.public_key_base64()),
            )
            .header("content-encoding", "aes128gcm")
            .header("content-type", "application/octet-stream")
            .header("ttl", TTL_SECONDS.to_string())
            .header(
                "urgency",
                match urgency {
                    Urgency::Normal => "normal",
                    Urgency::High => "high",
                },
            )
            .body(body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};

    fn b64(text: &str) -> Vec<u8> {
        URL_SAFE_NO_PAD
            .decode(text.split_whitespace().collect::<String>())
            .expect("base64url")
    }

    /// The example of RFC 8291 section 5 and its intermediate values in appendix A.
    #[test]
    fn the_rfc_8291_example_encrypts_and_opens() {
        let shared = b64("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs");
        let receiver = b64("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcx
            aOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4");
        let sender = b64("BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIg
            Dll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8");
        let auth = b64("BTBZMqHH6r4Tts7J_aSIgg");
        let salt: [u8; 16] = b64("DGv6ra1nlYgDCS1FRnbzlw").try_into().expect("16 bytes");
        let expected = b64(
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml
            mlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPT
            pK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN",
        );
        let plaintext = b"When I grow up, I want to be a watermelon";

        let (cek, nonce) =
            content_keys(&shared, &receiver, &sender, &auth, &salt).expect("content keys");
        assert_eq!(cek.to_vec(), b64("oIhVW04MRdy2XN9CiKLxTg"));
        assert_eq!(nonce.to_vec(), b64("4h_95klXJ5E_qnoN"));
        let body = seal(&shared, &receiver, &sender, &auth, &salt, plaintext).expect("sealed");
        assert_eq!(body, expected);
        let opened = open(
            &shared,
            &receiver,
            &sender,
            &auth,
            &salt,
            &expected[HEADER_LEN..],
        )
        .expect("opened");
        assert_eq!(opened, plaintext);
    }

    #[test]
    fn a_browser_opens_what_is_encrypted_to_it() {
        let rng = SystemRandom::new();
        let receiver =
            agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).expect("key");
        let receiver_public = receiver.compute_public_key().expect("public key");
        let mut auth = [0; AUTH_SECRET_LEN];
        rng.fill(&mut auth).expect("auth");
        let payload = br#"{"kind":"ask","issue":"WEB-12"}"#;
        let body = encrypt(receiver_public.as_ref(), &auth, payload).expect("encrypted");
        assert_eq!(body.len(), HEADER_LEN + payload.len() + 1 + 16);
        let opened = decrypt(receiver, receiver_public.as_ref(), &auth, &body).expect("opened");
        assert_eq!(opened, payload);
        assert!(matches!(
            encrypt(receiver_public.as_ref(), &auth, &[0; MAX_PAYLOAD + 1]),
            Err(WebPushError::PayloadTooLarge)
        ));
        assert!(matches!(
            encrypt(&[4; PUBLIC_KEY_LEN], &auth, payload),
            Err(WebPushError::InvalidSubscriptionKeys)
        ));
    }

    #[test]
    fn the_vapid_token_is_signed_for_the_push_service_origin() {
        let key = VapidKey::from_pkcs8(&VapidKey::generate().expect("generated")).expect("key");
        assert_eq!(key.public_key().len(), PUBLIC_KEY_LEN);
        let endpoint: Url = "https://push.example.net:8443/push/abc"
            .parse()
            .expect("url");
        let expires = OffsetDateTime::from_unix_timestamp(1_800_000_000).expect("time");
        let token = key
            .token(&endpoint, "mailto:ops@example.com", expires)
            .expect("token");
        let parts: Vec<&str> = token.split('.').collect();
        assert_eq!(parts.len(), 3);
        let claims: serde_json::Value =
            serde_json::from_slice(&b64(parts[1])).expect("claims are JSON");
        assert_eq!(
            claims,
            serde_json::json!({
                "aud": "https://push.example.net:8443",
                "exp": 1_800_000_000,
                "sub": "mailto:ops@example.com",
            })
        );
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, key.public_key())
            .verify(
                format!("{}.{}", parts[0], parts[1]).as_bytes(),
                &b64(parts[2]),
            )
            .expect("the signature verifies with the public key");
    }
}
