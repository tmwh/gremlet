use object_store::aws::{AmazonS3, AmazonS3Builder, AmazonS3ConfigKey, S3ConditionalPut};
use url::Url;

use crate::BlobError;

/// Connection settings for an existing S3-compatible bucket.
///
/// The backend must implement conditional PutObject (`If-None-Match: *`). This
/// type intentionally does not implement `Debug` because it holds credentials.
pub struct S3Config {
    pub bucket: String,
    pub region: String,
    pub endpoint: Option<String>,
    pub access_key_id: Option<String>,
    pub secret_access_key: Option<String>,
    pub session_token: Option<String>,
    /// Allow a custom HTTP endpoint, for local development or CI.
    pub allow_http: bool,
}

impl S3Config {
    pub(crate) fn build(self) -> Result<AmazonS3, BlobError> {
        if !valid_bucket(&self.bucket) {
            return Err(BlobError::S3Config("bucket name must be DNS-compatible"));
        }
        if self.region.is_empty()
            || !self
                .region
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        {
            return Err(BlobError::S3Config("invalid signing region"));
        }

        let mut builder = AmazonS3Builder::new()
            .with_bucket_name(self.bucket)
            .with_region(self.region)
            .with_conditional_put(S3ConditionalPut::ETagMatch);
        if let Some(endpoint) = self.endpoint {
            if !(endpoint.starts_with("https://") || endpoint.starts_with("http://"))
                || endpoint.chars().any(char::is_whitespace)
            {
                return Err(BlobError::S3Config(
                    "endpoint must be an absolute HTTP(S) URL",
                ));
            }
            let url = Url::parse(&endpoint)
                .map_err(|_| BlobError::S3Config("endpoint must be an absolute HTTP(S) URL"))?;
            if url.host().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
                || !matches!(url.scheme(), "http" | "https")
            {
                return Err(BlobError::S3Config(
                    "endpoint must be an HTTP(S) URL without credentials, query, or fragment",
                ));
            }
            if url.scheme() == "http" && !self.allow_http {
                return Err(BlobError::S3Config(
                    "HTTP endpoint requires explicit opt-in",
                ));
            }
            builder = builder
                .with_endpoint(url.as_str().trim_end_matches('/'))
                .with_allow_http(url.scheme() == "http");
        }

        let (access_key, secret_key, token) = match (self.access_key_id, self.secret_access_key) {
            (None, None) if self.session_token.is_none() => (
                std::env::var("AWS_ACCESS_KEY_ID").ok(),
                std::env::var("AWS_SECRET_ACCESS_KEY").ok(),
                std::env::var("AWS_SESSION_TOKEN").ok(),
            ),
            (access_key, secret_key) => (access_key, secret_key, self.session_token),
        };
        match (access_key, secret_key, token) {
            (Some(access), Some(secret), token)
                if valid_credential(&access)
                    && valid_credential(&secret)
                    && token.as_deref().is_none_or(valid_credential) =>
            {
                builder = builder
                    .with_access_key_id(access)
                    .with_secret_access_key(secret);
                if let Some(token) = token {
                    builder = builder.with_token(token);
                }
            }
            (None, None, None) => {
                for (variable, key) in [
                    (
                        "AWS_WEB_IDENTITY_TOKEN_FILE",
                        AmazonS3ConfigKey::WebIdentityTokenFile,
                    ),
                    ("AWS_ROLE_ARN", AmazonS3ConfigKey::RoleArn),
                    ("AWS_ROLE_SESSION_NAME", AmazonS3ConfigKey::RoleSessionName),
                    (
                        "AWS_CONTAINER_CREDENTIALS_RELATIVE_URI",
                        AmazonS3ConfigKey::ContainerCredentialsRelativeUri,
                    ),
                    (
                        "AWS_CONTAINER_CREDENTIALS_FULL_URI",
                        AmazonS3ConfigKey::ContainerCredentialsFullUri,
                    ),
                    (
                        "AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE",
                        AmazonS3ConfigKey::ContainerAuthorizationTokenFile,
                    ),
                ] {
                    if let Ok(value) = std::env::var(variable) {
                        builder = builder.with_config(key, value);
                    }
                }
            }
            _ => {
                return Err(BlobError::S3Config(
                    "credentials must be a nonempty key pair with an optional nonempty token",
                ));
            }
        }

        let _ = rustls::crypto::ring::default_provider().install_default();
        builder
            .build()
            .map_err(|_| BlobError::S3Config("could not build the S3 client"))
    }
}

fn valid_bucket(bucket: &str) -> bool {
    (3..=63).contains(&bucket.len())
        && bucket.parse::<std::net::Ipv4Addr>().is_err()
        && bucket.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
}

fn valid_credential(credential: &str) -> bool {
    !credential.is_empty() && credential.bytes().all(|byte| byte.is_ascii_graphic())
}
