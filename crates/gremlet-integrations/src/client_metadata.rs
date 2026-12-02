//! Client ID Metadata Documents (architecture section 9.4): an MCP client may name itself by the
//! https address of a JSON document that says what it is called and where it may be sent back
//! to. The platform reads that document itself, so a client named this way is the one its
//! address's owner published.

use std::net::IpAddr;
use std::time::Duration;

use serde::Deserialize;
use url::Url;

use crate::webpush::{CheckedResolver, checked_client, refused};

/// The largest document read; a longer one is refused.
pub const MAX_DOCUMENT_BYTES: usize = 64 * 1024;

/// What a client's metadata document says about it, as far as the platform uses it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ClientMetadata {
    /// The address the document was read from; it must be the document's own address.
    pub client_id: String,
    /// What to call the client. A document without one is named by its address.
    #[serde(default)]
    pub client_name: Option<String>,
    /// The addresses an authorization may send the person back to.
    #[serde(default)]
    pub redirect_uris: Vec<String>,
    /// How the client authenticates at the token endpoint; only none, a public client, is
    /// accepted.
    #[serde(default)]
    pub token_endpoint_auth_method: Option<String>,
}

/// Why a document could not be used. The detail is for the instance's log; a person is shown
/// one fixed sentence whatever went wrong, so a failure says nothing about what lies behind an
/// address.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    /// The address is, or resolves to, one inside the instance's network; nothing was sent.
    #[error("the address is {0}, which the instance does not reach")]
    Refused(&'static str),
    /// No answer, or an answer that is not a document.
    #[error("{0}")]
    Failed(String),
    /// A document that is not one the platform accepts.
    #[error("{0}")]
    Invalid(String),
}

/// Reads client metadata documents through a client that follows no redirect and reaches no
/// address inside the instance's network.
#[derive(Debug, Clone)]
pub struct MetadataFetcher {
    http: reqwest::Client,
    allow_loopback: bool,
}

impl MetadataFetcher {
    /// A fetcher that gives each document \`timeout\`. It reads loopback addresses, and plain
    /// http, only with \`allow_loopback\`, which only a test sets; every other address inside the
    /// instance's network is refused either way.
    pub fn new(timeout: Duration, allow_loopback: bool) -> Result<Self, String> {
        Ok(Self {
            http: checked_client(timeout, Some(CheckedResolver { allow_loopback }))?,
            allow_loopback,
        })
    }

    /// Reads the document at \`address\` and checks that it names that address as its client id.
    /// An address whose host is an IP literal is checked here, since no name is resolved for it.
    pub async fn fetch(&self, address: &Url) -> Result<ClientMetadata, FetchError> {
        if address.scheme() != "https" && !(self.allow_loopback && address.scheme() == "http") {
            return Err(FetchError::Invalid(
                "a client named by an address must use https".to_owned(),
            ));
        }
        let literal = match address.host() {
            Some(url::Host::Ipv4(ip)) => Some(IpAddr::V4(ip)),
            Some(url::Host::Ipv6(ip)) => Some(IpAddr::V6(ip)),
            Some(url::Host::Domain(_)) => None,
            None => return Err(FetchError::Invalid("the address names no host".to_owned())),
        };
        if let Some(kind) = literal.and_then(|ip| refused(ip, self.allow_loopback)) {
            return Err(FetchError::Refused(kind));
        }
        let failed = |error: reqwest::Error| FetchError::Failed(error.to_string());
        let mut response = self
            .http
            .get(address.clone())
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(failed)?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(FetchError::Failed(format!(
                "the document answered {}, not 200",
                response.status().as_u16()
            )));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(failed)? {
            if body.len() + chunk.len() > MAX_DOCUMENT_BYTES {
                return Err(FetchError::Invalid(format!(
                    "the document is longer than {} KB",
                    MAX_DOCUMENT_BYTES / 1024
                )));
            }
            body.extend_from_slice(&chunk);
        }
        let document: ClientMetadata = serde_json::from_slice(&body)
            .map_err(|error| FetchError::Invalid(format!("the document is not one: {error}")))?;
        if document.client_id != address.as_str() {
            return Err(FetchError::Invalid(
                "the document names another client id than its own address".to_owned(),
            ));
        }
        if document.redirect_uris.is_empty() {
            return Err(FetchError::Invalid(
                "the document lists no redirect_uris".to_owned(),
            ));
        }
        if document
            .token_endpoint_auth_method
            .as_deref()
            .is_some_and(|method| method != "none")
        {
            return Err(FetchError::Invalid(
                "the document asks for a client secret; only public clients are served".to_owned(),
            ));
        }
        Ok(document)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_address_inside_the_network_is_refused_before_anything_is_sent() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let fetcher = MetadataFetcher::new(Duration::from_secs(5), false).expect("a fetcher");
        for address in [
            "https://10.0.0.5:6379/".to_owned(),
            format!("https://127.0.0.1:{port}/client.json"),
            "https://169.254.10.1/client.json".to_owned(),
            "https://169.254.169.254/latest/meta-data/".to_owned(),
            "https://[::1]/client.json".to_owned(),
            "https://[fe80::1]/client.json".to_owned(),
            "https://[::ffff:10.0.0.5]/client.json".to_owned(),
        ] {
            let refused = fetcher
                .fetch(&Url::parse(&address).expect("an address"))
                .await;
            assert!(
                matches!(refused, Err(FetchError::Refused(_))),
                "{address}: {refused:?}"
            );
        }
        let accepted = tokio::time::timeout(Duration::from_millis(200), listener.accept()).await;
        assert!(accepted.is_err(), "no connection was made");
    }

    #[tokio::test]
    async fn a_test_reaches_only_loopback_of_the_forbidden_addresses() {
        let fetcher = MetadataFetcher::new(Duration::from_secs(5), true).expect("a fetcher");
        let refused = fetcher
            .fetch(&Url::parse("http://10.0.0.5:6379/").expect("an address"))
            .await;
        assert!(
            matches!(refused, Err(FetchError::Refused(_))),
            "{refused:?}"
        );
    }
}
