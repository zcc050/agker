//! Configuration handed to the proxy at startup.

use serde::{Deserialize, Serialize};

/// Upstream wire protocol. Matching-wire forwarding preserves native SSE.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpstreamKind {
    OpenAiChat,
    Anthropic,
    OpenAiResponses,
}

/// One upstream endpoint plus the credential the proxy injects on its behalf.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Upstream {
    /// Root that already contains the version segment, e.g. `https://api.openai.com/v1`.
    pub base_url: String,
    /// Sent to the upstream as `Authorization: Bearer <api_key>`.
    pub api_key: String,
    pub kind: UpstreamKind,
}

/// Everything the proxy needs to listen and forward.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyConfig {
    pub listen_port: u16,
    pub upstream: Upstream,
}
