//! Standalone runner so the proxy can be smoke-tested and, later, supervised by `agker serve`.
use agker_proxy::{ProxyConfig, Upstream, UpstreamKind, serve};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port: u16 = std::env::var("AGKER_PROXY_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3426);
    let base_url = std::env::var("AGKER_UPSTREAM_BASE_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:19090/v1".into());
    let api_key = std::env::var("AGKER_UPSTREAM_KEY").unwrap_or_default();
    let config = ProxyConfig {
        listen_port: port,
        upstream: Upstream {
            base_url,
            api_key,
            kind: UpstreamKind::OpenAiChat,
        },
    };
    println!("[agker-proxy] listening on 127.0.0.1:{port}");
    serve(config).await?;
    Ok(())
}
