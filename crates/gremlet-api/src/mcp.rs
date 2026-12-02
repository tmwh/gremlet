//! The remote MCP server at /mcp (architecture section 9.4): the registry's operations served on
//! the remote surface, over Streamable HTTP with rmcp, to a member's OAuth access token or
//! personal access token for MCP. Every request carries its credential and is answered on its
//! own, so any replica answers it; clients of the earlier, session-based revisions are answered
//! the same way, without a session.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;
use gremlet_core::{Error, ErrorCode};
use gremlet_ops::Platform;
use gremlet_ops::authorization::{MCP_PATH, PROTECTED_RESOURCE_PATH};
use gremlet_ops::credentials::{self, Audience, Caller};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::{Value, json};

use crate::oauth::base;
use crate::problem::problem;
use crate::session::authenticate;

/// The MCP server's answers, given the caller the request authenticated as.
#[derive(Clone)]
struct Tools {
    platform: Arc<Platform>,
}

/// The caller the authentication in front of the server found for this request.
fn caller(context: &RequestContext<RoleServer>) -> Result<Caller, ErrorData> {
    context
        .extensions
        .get::<Parts>()
        .and_then(|parts| parts.extensions.get::<Caller>())
        .cloned()
        .ok_or_else(|| ErrorData::internal_error("the request carries no caller", None))
}

impl ServerHandler for Tools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("gremlet", env!("CARGO_PKG_VERSION")))
            .with_instructions(
                "Gremlet's operations as tools, acting as the member who signed in, in their \
                 organization, within their role and the scopes they granted.",
            )
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let caller = caller(&context)?;
        let tools = self
            .platform
            .remote_tools(&caller)
            .into_iter()
            .map(serde_json::from_value::<Tool>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
        Ok(ListToolsResult {
            tools,
            ..Default::default()
        })
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let caller = caller(&context)?;
        let input = request.arguments.map_or_else(|| json!({}), Value::Object);
        let result = match self
            .platform
            .call_remote_tool(&caller, &request.name, input)
            .await
        {
            Ok(output) => CallToolResult::structured(output),
            Err(error) => CallToolResult::structured_error(json!({
                "code": error.code.as_str(),
                "message": error.message,
            })),
        };
        Ok(result.into())
    }
}

/// The Streamable HTTP service behind /mcp. It keeps no sessions and answers JSON when it can.
/// The instance checks the credential, so the transport's own checks of Host and Origin, made
/// for servers on the machine a browser runs on, are left off.
pub(crate) fn service(
    platform: Arc<Platform>,
) -> StreamableHttpService<impl ServerHandler + Clone, NeverSessionManager> {
    let tools = Tools { platform };
    StreamableHttpService::new(
        move || Ok(tools.clone()),
        Arc::new(NeverSessionManager::default()),
        StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .disable_allowed_hosts()
            .disable_allowed_origins(),
    )
}

/// Admits a request to /mcp only with a live OAuth access token or personal access token whose
/// audience includes MCP, and hands the server the member it acts as. Anything else is 401 with
/// the address of the protected resource metadata (RFC 9728 section 5.1), which tells a client
/// where to sign in.
pub(crate) async fn authenticated(
    State(platform): State<Arc<Platform>>,
    mut request: Request,
    next: Next,
) -> Response {
    let headers = request.headers().clone();
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|token| credentials::is_token(token));
    let challenge = |description: Option<&str>| {
        let metadata = format!(
            "{}{PROTECTED_RESOURCE_PATH}{MCP_PATH}",
            base(&platform, &headers)
        );
        let value = match description {
            Some(description) => format!(
                "Bearer error=\"invalid_token\", error_description=\"{}\", \
                 resource_metadata=\"{metadata}\"",
                description.replace('"', "'")
            ),
            None => format!("Bearer resource_metadata=\"{metadata}\""),
        };
        let mut response = problem(&Error::unauthenticated(
            "send an OAuth access token or a personal access token for MCP as \
             Authorization: Bearer <token>",
        ));
        if let Ok(value) = HeaderValue::from_str(&value) {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, value);
        }
        response
    };
    let Some(token) = token else {
        return challenge(None);
    };
    let caller = authenticate(
        &platform,
        &headers,
        request.extensions(),
        token,
        None,
        Audience::Mcp,
    )
    .await;
    match caller {
        Ok(caller) => {
            request.extensions_mut().insert(caller);
            next.run(request).await
        }
        Err(error) if error.code == ErrorCode::Unauthenticated => challenge(Some(&error.message)),
        Err(error) => problem(&error),
    }
}
