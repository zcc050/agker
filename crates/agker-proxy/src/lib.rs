//! Local three-protocol model proxy (M3 core).
//!
//! Agents speak three wire protocols (OpenAI Chat Completions, Anthropic
//! Messages, OpenAI Responses). We translate all of them onto a single
//! upstream wire — for now OpenAI Chat — so a CLI that only speaks one protocol
//! can still be driven by any OpenAI-compatible endpoint.

pub mod catalog;
pub mod config;
pub use catalog::{CatalogError, CatalogModel, discover_models};
pub mod error;
pub mod state;
pub mod stream;
pub mod translate;

mod routes;

pub use config::{ProxyConfig, Upstream, UpstreamKind};
pub use routes::router;
pub use state::ProxyState;

/// A private, immutable upstream snapshot owned by one CLI invocation.
/// Dropping it closes its listener; other invocations never share routing state.
pub struct IsolatedProxy {
    pub base_url: String,
    pub token: String,
    task: tokio::task::JoinHandle<()>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}

impl IsolatedProxy {
    pub async fn start(upstream: Upstream, token: String) -> std::io::Result<Self> {
        if token.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "isolated proxy requires a token",
            ));
        }
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| std::io::Error::other("cannot prepare isolated HTTP client"))?;
        let state = ProxyState::with_client(
            ProxyConfig {
                listen_port: port,
                upstream,
            },
            Some(token.clone()),
            http,
        );
        let app = router(state);
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            // Axum signals accepted connection tasks too, not only the listener.
            // Never log upstream errors, which can contain credential-bearing URLs.
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = stopped.await;
                })
                .await;
        });
        Ok(Self {
            base_url: format!("http://127.0.0.1:{port}"),
            token,
            task,
            stop: Some(stop),
        })
    }
}

impl Drop for IsolatedProxy {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        self.task.abort();
    }
}

/// Bind the configured port and serve until the process ends.
///
/// Bound to loopback: the proxy fronts a user's own API key and must never be
/// reachable from the LAN.
pub async fn serve(config: ProxyConfig) -> std::io::Result<()> {
    serve_with_token(config, None).await
}

/// Same, with the local token fixed by the supervisor instead of the environment.
pub async fn serve_with_token(config: ProxyConfig, token: Option<String>) -> std::io::Result<()> {
    let port = config.listen_port;
    let state = ProxyState::with_token(config, token);
    let app = router(state);
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}
