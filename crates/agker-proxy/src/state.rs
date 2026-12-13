//! Shared runtime state: upstream credential, local access token, models cache.

use std::sync::{Arc, RwLock};

use serde_json::{Value, json};

use crate::config::{ProxyConfig, Upstream};

/// Cheap to clone via `Arc`; handed to every request through axum `State`.
pub struct ProxyState {
    /// Swappable so the app can change provider without a restart; every request
    /// reads the current upstream once and holds no lock across an await.
    upstream: RwLock<Upstream>,
    /// When `Some`, callers must present this token as `Authorization: Bearer`.
    token: RwLock<Option<String>>,
    /// Last successful `/models` payload, replayed when the upstream is down.
    models_cache: RwLock<Option<Value>>,
    pub http: reqwest::Client,
}

impl ProxyState {
    /// Build from config, taking the local token from `AGKER_PROXY_TOKEN`.
    pub fn new(config: ProxyConfig) -> Arc<Self> {
        let token = std::env::var("AGKER_PROXY_TOKEN")
            .ok()
            .filter(|t| !t.is_empty());
        Self::with_token(config, token)
    }

    /// Build with an explicit token and a default HTTP client.
    pub fn with_token(config: ProxyConfig, token: Option<String>) -> Arc<Self> {
        let http = reqwest::Client::builder()
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self::with_client(config, token, http)
    }

    /// Build with an injected client (tests use this to bypass ambient proxies).
    pub fn with_client(
        config: ProxyConfig,
        token: Option<String>,
        http: reqwest::Client,
    ) -> Arc<Self> {
        Arc::new(Self {
            upstream: RwLock::new(config.upstream),
            token: RwLock::new(token),
            models_cache: RwLock::new(None),
            http,
        })
    }

    /// Snapshot of the current upstream; cloned so callers never hold the lock.
    pub fn upstream(&self) -> Upstream {
        self.upstream
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_else(|_| Upstream {
                base_url: String::new(),
                api_key: String::new(),
                kind: crate::config::UpstreamKind::OpenAiChat,
            })
    }

    /// Point the proxy at a different provider while it keeps listening.
    pub fn set_upstream(&self, upstream: Upstream) {
        if let Ok(mut guard) = self.upstream.write() {
            *guard = upstream;
        }
    }

    pub fn token(&self) -> Option<String> {
        self.token.read().ok().and_then(|t| t.clone())
    }

    pub fn set_token(&self, token: Option<String>) {
        if let Ok(mut guard) = self.token.write() {
            *guard = token;
        }
    }

    pub fn cache_models(&self, value: &Value) {
        if let Ok(mut guard) = self.models_cache.write() {
            *guard = Some(value.clone());
        }
    }

    /// Cached models if any, otherwise the empty list the spec requires.
    pub fn models_fallback(&self) -> Value {
        match self.models_cache.read() {
            Ok(guard) => guard.clone().unwrap_or_else(|| json!({ "data": [] })),
            Err(_) => json!({ "data": [] }),
        }
    }
}
