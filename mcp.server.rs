use axum::{
    Router,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header, uri::Authority},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use rmcp::{
    ServerHandler, ServiceExt,
    transport::{
        stdio,
        streamable_http_server::{
            StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
        },
    },
};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

pub struct McpHttpOptions {
    pub path: String,
    pub hosts: Vec<String>,
    pub origins: Vec<String>,
    pub stateful: bool,
}

impl Default for McpHttpOptions {
    fn default() -> Self {
        Self {
            path: "/mcp".into(),
            hosts: Vec::new(),
            origins: Vec::new(),
            stateful: true,
        }
    }
}

pub struct McpServer<T> {
    handler: T,
}

impl<T: ServerHandler + Clone> McpServer<T> {
    pub fn new(handler: T) -> Self {
        Self { handler }
    }

    pub async fn serve_stdio(&self) -> Result<(), String> {
        self.handler
            .clone()
            .serve(stdio())
            .await
            .map_err(|error| error.to_string())?
            .waiting()
            .await
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    pub fn http_router(&self, options: McpHttpOptions) -> Result<Router, String> {
        if !options.path.starts_with('/')
            || options.path.contains(['?', '#', '{', '}', '*', '\\'])
            || options.path.chars().any(char::is_whitespace)
        {
            return Err("invalid MCP endpoint path".into());
        }
        let handler = self.handler.clone();
        let service = StreamableHttpService::new(
            move || Ok(handler.clone()),
            Arc::new(LocalSessionManager::default()),
            StreamableHttpServerConfig {
                stateful_mode: options.stateful,
                ..Default::default()
            },
        );
        Ok(Router::new().route_service(&options.path, service).layer(
            middleware::from_fn_with_state(Arc::new(options), validate_origin),
        ))
    }

    pub async fn serve_http(
        &self,
        listener: tokio::net::TcpListener,
        options: McpHttpOptions,
        stop: CancellationToken,
    ) -> Result<(), String> {
        let router = self.http_router(options)?;
        axum::serve(listener, router)
            .with_graceful_shutdown(stop.cancelled_owned())
            .await
            .map_err(|error| error.to_string())
    }
}

async fn validate_origin(
    State(options): State<Arc<McpHttpOptions>>,
    request: Request,
    next: Next,
) -> Response {
    let headers = request.headers();
    let host = match single(headers, header::HOST) {
        Ok(Some(host)) => Some(host),
        Ok(None) => request.uri().authority().map(Authority::as_str),
        Err(()) => None,
    };
    let Some(host) = host else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let host_allowed = if options.hosts.is_empty() {
        host.parse::<Authority>().ok().is_some_and(|authority| {
            ["localhost", "127.0.0.1", "[::1]"]
                .iter()
                .any(|host| authority.host().eq_ignore_ascii_case(host))
        })
    } else {
        options
            .hosts
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(host))
    };
    let origin_allowed = single(headers, header::ORIGIN).is_ok_and(|origin| {
        origin.is_none_or(|value| options.origins.iter().any(|allowed| allowed == value))
    });
    if !host_allowed || !origin_allowed {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(request).await
}

fn single(headers: &HeaderMap, key: axum::http::HeaderName) -> Result<Option<&str>, ()> {
    let mut values = headers.get_all(key).iter();
    let first = values
        .next()
        .map(|value| value.to_str().map_err(|_| ()))
        .transpose()?;
    if values.next().is_some() {
        return Err(());
    }
    Ok(first)
}
