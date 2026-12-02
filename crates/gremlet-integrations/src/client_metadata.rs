//! Client ID Metadata Documents (architecture section 9.4): an MCP client may name itself by the
//! https address of a JSON document that says what it is called and where it may be sent back
//! to. The platform reads that document itself, so a client named this way is the one its
//! address's owner published.

use std::time::Duration;

use serde::Deserialize;
use url::Url;

use crate::webpush::checked_client;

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

/// Reads client metadata documents through a client that follows no redirect and reaches no
/// address inside the instance's network.
#[derive(Debug, Clone)]
pub struct MetadataFetcher {
    http: reqwest::Client,
    allow_private: bool,
}

impl MetadataFetcher {
    /// A fetcher that gives each document `timeout`. It reads plain http and private addresses
    /// only with `allow_private`, which only a test sets.
    pub fn new(timeout: Duration, allow_private: bool) -> Result<Self, String> {
        Ok(Self {
            http: checked_client(timeout, allow_private)?,
            allow_private,
        })
    }

    /// Reads the document at `address` and checks that it names that address as its client id.
    /// Every failure is a sentence for the person, since the authorization stops there.
    pub async fn fetch(&self, address: &Url) -> Result<ClientMetadata, String> {
        if address.scheme() != "https" && !(self.allow_private && address.scheme() == "http") {
            return Err("a client named by an address must use https".to_owned());
        }
        let mut response = self
            .http
            .get(address.clone())
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|error| {
                format!("the client's metadata document could not be read: {error}")
            })?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(format!(
                "the client's metadata document answered {}, not 200",
                response.status().as_u16()
            ));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| format!("the client's metadata document could not be read: {error}"))?
        {
            if body.len() + chunk.len() > MAX_DOCUMENT_BYTES {
                return Err(format!(
                    "the client's metadata document is longer than {} KB",
                    MAX_DOCUMENT_BYTES / 1024
                ));
            }
            body.extend_from_slice(&chunk);
        }
        let document: ClientMetadata = serde_json::from_slice(&body).map_err(|error| {
            format!("the client's metadata document is not one this server reads: {error}")
        })?;
        if document.client_id != address.as_str() {
            return Err(
                "the client's metadata document names another client id than its own address"
                    .to_owned(),
            );
        }
        if document.redirect_uris.is_empty() {
            return Err("the client's metadata document lists no redirect_uris".to_owned());
        }
        if document
            .token_endpoint_auth_method
            .as_deref()
            .is_some_and(|method| method != "none")
        {
            return Err(
                "the client's metadata document asks for a client secret; this server serves \
                 public clients only (token_endpoint_auth_method none)"
                    .to_owned(),
            );
        }
        Ok(document)
    }
}
