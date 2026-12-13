//! Loopback integration tests against an in-process mock, not live providers.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use agker_proxy::{ProxyConfig, ProxyState, Upstream, UpstreamKind, router};
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::StreamExt;
use serde_json::{Value, json};

#[derive(Clone, Default)]
struct Mock {
    bodies: Arc<Mutex<Vec<Value>>>,
    auth: Arc<Mutex<Vec<String>>>,
}

fn client() -> reqwest::Client {
    // Ambient proxy env vars must not hijack loopback calls.
    reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("client")
}

async fn spawn(app: Router) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve");
    });
    addr
}

fn config_for(upstream: SocketAddr) -> ProxyConfig {
    ProxyConfig {
        listen_port: 0,
        upstream: Upstream {
            base_url: format!("http://{upstream}/v1"),
            api_key: "upstream-secret".to_string(),
            kind: UpstreamKind::OpenAiChat,
        },
    }
}

async fn start_proxy(upstream: SocketAddr, token: Option<String>) -> SocketAddr {
    let config = config_for(upstream);
    let state = ProxyState::with_client(config, token, client());
    spawn(router(state)).await
}

async fn mock_models() -> Json<Value> {
    Json(json!({
        "object": "list",
        "data": [{ "id": "gpt-4o", "object": "model" }]
    }))
}

async fn mock_chat(State(mock): State<Mock>, headers: HeaderMap, body: Bytes) -> Json<Value> {
    let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    mock.bodies.lock().expect("lock").push(parsed);
    if let Some(auth) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
        mock.auth.lock().expect("lock").push(auth.to_string());
    }
    Json(json!({
        "id": "chatcmpl-1",
        "object": "chat.completion",
        "model": "gpt-4o",
        "choices": [{
            "index": 0,
            "message": { "role": "assistant", "content": "hi there" },
            "finish_reason": "stop"
        }],
        "usage": { "prompt_tokens": 5, "completion_tokens": 3 }
    }))
}

async fn mock_chat_stream(body: Bytes) -> Response {
    let _ = body;
    let sse = concat!(
        "data: {\"id\":\"chatcmpl-9\",\"model\":\"gpt-4o\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\"}}]}\n\n",
        "data: {\"id\":\"chatcmpl-9\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hello\"}}]}\n\n",
        "data: {\"id\":\"chatcmpl-9\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" world\"}}]}\n\n",
        "data: {\"id\":\"chatcmpl-9\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":7,\"completion_tokens\":2}}\n\n",
        "data: [DONE]\n\n"
    );
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "text/event-stream")
        .body(Body::from(sse))
        .expect("sse response")
}

fn event_names(sse: &str) -> Vec<String> {
    sse.lines()
        .filter_map(|line| line.strip_prefix("event: "))
        .map(|name| name.trim().to_string())
        .collect()
}

#[tokio::test]
async fn models_are_forwarded() {
    let upstream = spawn(Router::new().route("/v1/models", get(mock_models))).await;
    let proxy = start_proxy(upstream, None).await;

    let resp = client()
        .get(format!("http://{proxy}/v1/models"))
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), 200);
    let body: Value = resp.json().await.expect("json");
    assert_eq!(body["data"][0]["id"], "gpt-4o");
}

#[tokio::test]
async fn chat_completions_passthrough_and_replaces_authorization() {
    let mock = Mock::default();
    let upstream = spawn(
        Router::new()
            .route("/v1/chat/completions", post(mock_chat))
            .with_state(mock.clone()),
    )
    .await;
    let proxy = start_proxy(upstream, None).await;

    let payload = json!({
        "model": "gpt-4o",
        "messages": [{ "role": "user", "content": "hello" }]
    });
    let resp = client()
        .post(format!("http://{proxy}/v1/chat/completions"))
        .header("authorization", "Bearer local-junk")
        .json(&payload)
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), 200);
    let body: Value = resp.json().await.expect("json");
    assert_eq!(body["choices"][0]["message"]["content"], "hi there");

    let seen_auth = mock.auth.lock().expect("lock").clone();
    assert_eq!(seen_auth, vec!["Bearer upstream-secret".to_string()]);
    let seen_bodies = mock.bodies.lock().expect("lock").clone();
    assert_eq!(seen_bodies[0]["messages"][0]["content"], "hello");
}

#[tokio::test]
async fn anthropic_messages_non_stream_translates_request_and_response() {
    let mock = Mock::default();
    let upstream = spawn(
        Router::new()
            .route("/v1/chat/completions", post(mock_chat))
            .with_state(mock.clone()),
    )
    .await;
    let proxy = start_proxy(upstream, None).await;

    let anthropic = json!({
        "model": "claude-3-7-sonnet",
        "max_tokens": 128,
        "system": "You are terse.",
        "messages": [
            { "role": "user", "content": "ping" }
        ],
        "tools": [
            { "name": "lookup", "description": "look something up", "input_schema": { "type": "object", "properties": {} } }
        ]
    });

    let resp = client()
        .post(format!("http://{proxy}/v1/messages"))
        .json(&anthropic)
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), 200);

    // Upstream must have received an OpenAI-shaped chat request.
    let seen = mock.bodies.lock().expect("lock").clone();
    let forwarded = &seen[0];
    assert_eq!(forwarded["messages"][0]["role"], "system");
    assert_eq!(forwarded["messages"][0]["content"], "You are terse.");
    assert_eq!(forwarded["messages"][1]["role"], "user");
    assert_eq!(forwarded["messages"][1]["content"], "ping");
    assert_eq!(forwarded["max_tokens"], 128);
    assert_eq!(forwarded["tools"][0]["type"], "function");
    assert_eq!(forwarded["tools"][0]["function"]["name"], "lookup");

    // Caller must get an Anthropic-shaped response.
    let body: Value = resp.json().await.expect("json");
    assert_eq!(body["type"], "message");
    assert_eq!(body["role"], "assistant");
    assert_eq!(body["content"][0]["type"], "text");
    assert_eq!(body["content"][0]["text"], "hi there");
    assert_eq!(body["stop_reason"], "end_turn");
    assert_eq!(body["usage"]["input_tokens"], 5);
    assert_eq!(body["usage"]["output_tokens"], 3);
}

#[tokio::test]
async fn anthropic_messages_stream_emits_ordered_sse_events() {
    let upstream = spawn(Router::new().route("/v1/chat/completions", post(mock_chat_stream))).await;
    let proxy = start_proxy(upstream, None).await;

    let anthropic = json!({
        "model": "claude-3-7-sonnet",
        "max_tokens": 64,
        "stream": true,
        "messages": [{ "role": "user", "content": "hi" }]
    });

    let resp = client()
        .post(format!("http://{proxy}/v1/messages"))
        .json(&anthropic)
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), 200);
    assert_eq!(
        resp.headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or(""),
        "text/event-stream"
    );

    let text = resp.text().await.expect("body");
    let events = event_names(&text);
    assert_eq!(
        events,
        vec![
            "message_start",
            "content_block_start",
            "content_block_delta",
            "content_block_delta",
            "content_block_stop",
            "message_delta",
            "message_stop",
        ]
    );
    assert!(text.contains("\"type\":\"text_delta\""));
    assert!(text.contains("Hello"));
    assert!(text.contains(" world"));
}

#[tokio::test]
async fn streaming_messages_reject_non_streaming_upstream() {
    let upstream = spawn(
        Router::new()
            .route("/v1/chat/completions", post(mock_chat))
            .with_state(Mock::default()),
    )
    .await;
    let proxy = start_proxy(upstream, None).await;
    let response = client()
        .post(format!("http://{proxy}/v1/messages"))
        .json(&json!({
            "model": "test-model",
            "stream": true,
            "messages": [{ "role": "user", "content": "hi" }]
        }))
        .send()
        .await
        .expect("send");
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    let body: Value = response.json().await.expect("error response");
    assert_eq!(
        body["error"]["message"],
        "upstream did not return text/event-stream for a streaming request"
    );
}

#[tokio::test]
async fn wrong_local_token_is_rejected() {
    let upstream = spawn(Router::new().route("/v1/models", get(mock_models))).await;
    let proxy = start_proxy(upstream, Some("secret".to_string())).await;

    let denied = client()
        .get(format!("http://{proxy}/v1/models"))
        .header("authorization", "Bearer wrong")
        .send()
        .await
        .expect("send");
    assert_eq!(denied.status(), 401);

    let missing = client()
        .get(format!("http://{proxy}/v1/models"))
        .send()
        .await
        .expect("send");
    assert_eq!(missing.status(), 401);

    let allowed = client()
        .get(format!("http://{proxy}/v1/models"))
        .header("authorization", "Bearer secret")
        .send()
        .await
        .expect("send");
    assert_eq!(allowed.status(), 200);
}

#[tokio::test]
async fn responses_endpoint_wraps_chat_output() {
    let mock = Mock::default();
    let upstream = spawn(
        Router::new()
            .route("/v1/chat/completions", post(mock_chat))
            .with_state(mock.clone()),
    )
    .await;
    let proxy = start_proxy(upstream, None).await;

    let resp = client()
        .post(format!("http://{proxy}/v1/responses"))
        .json(&json!({
            "model": "gpt-4o",
            "input": "hello",
            "instructions": "be nice"
        }))
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), 200);

    let seen = mock.bodies.lock().expect("lock").clone();
    assert_eq!(seen[0]["messages"][0]["role"], "system");
    assert_eq!(seen[0]["messages"][1]["content"], "hello");

    let body: Value = resp.json().await.expect("json");
    assert_eq!(body["object"], "response");
    assert_eq!(body["output"][0]["type"], "message");
    assert_eq!(body["output"][0]["content"][0]["type"], "output_text");
    assert_eq!(body["output"][0]["content"][0]["text"], "hi there");
}

#[tokio::test]
async fn responses_stream_rejects_non_streaming_upstream() {
    let upstream = spawn(
        Router::new()
            .route("/v1/chat/completions", post(mock_chat))
            .with_state(Mock::default()),
    )
    .await;
    let proxy = start_proxy(upstream, None).await;

    let resp = client()
        .post(format!("http://{proxy}/v1/responses"))
        .json(&json!({ "model": "gpt-4o", "input": "hello", "stream": true }))
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), StatusCode::BAD_GATEWAY);
    let body: Value = resp.json().await.expect("error body");
    assert_eq!(
        body["error"]["message"],
        "upstream did not return text/event-stream for a streaming request"
    );
}

#[test]
fn new_picks_up_token_from_environment() {
    // This is the only test that reads AGKER_PROXY_TOKEN, so mutating it is safe.
    unsafe {
        std::env::set_var("AGKER_PROXY_TOKEN", "env-token");
    }
    let config = ProxyConfig {
        listen_port: 0,
        upstream: Upstream {
            base_url: "http://127.0.0.1:1/v1".to_string(),
            api_key: "k".to_string(),
            kind: UpstreamKind::OpenAiChat,
        },
    };
    let state = ProxyState::new(config);
    assert_eq!(state.token().as_deref(), Some("env-token"));
    unsafe {
        std::env::remove_var("AGKER_PROXY_TOKEN");
    }
}

// Silence unused-import warnings for IntoResponse in some cfgs.
#[allow(dead_code)]
fn _assert_into_response<T: IntoResponse>(_t: T) {}

#[tokio::test]
async fn anthropic_same_wire_preserves_request_and_stream() {
    async fn native(headers: HeaderMap, body: Bytes) -> Response {
        assert_eq!(headers["x-api-key"], "upstream-secret");
        assert_eq!(headers["anthropic-version"], "2023-06-01");
        assert_eq!(headers["anthropic-beta"], "test-beta");
        assert!(!headers.contains_key("authorization"));
        let parsed: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(parsed["tools"][0]["name"], "read");
        Response::builder()
            .header("content-type", "text/event-stream")
            .body(Body::from(
                "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
            ))
            .unwrap()
    }
    let upstream = spawn(Router::new().route("/v1/messages", post(native))).await;
    let mut config = config_for(upstream);
    config.upstream.kind = UpstreamKind::Anthropic;
    let proxy = spawn(router(ProxyState::with_client(
        config,
        Some("local-secret".into()),
        client(),
    )))
    .await;
    let response = client()
        .post(format!("http://{proxy}/v1/messages"))
        .bearer_auth("local-secret")
        .header("anthropic-beta", "test-beta")
        .json(&json!({"model":"test","stream":true,"tools":[{"name":"read"}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    assert!(
        response
            .text()
            .await
            .unwrap()
            .contains("event: message_stop")
    );
}

#[test]
fn translated_stream_keeps_fragmented_tool_calls() {
    let chunks = [
        json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"read","arguments":"{\"path\":"}}]}}]}),
        json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"README\"}"}}]},"finish_reason":"tool_calls"}]}),
    ];
    let body = chunks
        .iter()
        .map(|chunk| format!("data: {chunk}\n\n"))
        .collect::<String>();
    let translated = agker_proxy::translate::chat_sse_to_anthropic_sse(body.as_bytes(), "test");
    let frames: Vec<Value> = translated
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .map(|data| serde_json::from_str(data).unwrap())
        .collect();
    let start = frames
        .iter()
        .find(|frame| frame.pointer("/content_block/type") == Some(&json!("tool_use")))
        .unwrap();
    assert_eq!(start["content_block"]["id"], "call_1");
    assert_eq!(start["content_block"]["name"], "read");
    let delta = frames
        .iter()
        .find(|frame| frame.pointer("/delta/type") == Some(&json!("input_json_delta")))
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(delta["delta"]["partial_json"].as_str().unwrap()).unwrap(),
        json!({"path":"README"})
    );
    assert!(
        frames
            .iter()
            .any(|frame| frame.pointer("/delta/stop_reason") == Some(&json!("tool_use")))
    );
}

#[tokio::test]
async fn responses_native_stream_is_forwarded_with_tools() {
    async fn native(headers: HeaderMap, body: Bytes) -> Response {
        assert_eq!(headers["authorization"], "Bearer upstream-secret");
        let parsed: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(parsed["tools"][0]["name"], "read");
        Response::builder()
            .header("content-type", "text/event-stream")
            .body(Body::from("event: response.completed\ndata: {}\n\n"))
            .unwrap()
    }
    let upstream = spawn(Router::new().route("/v1/responses", post(native))).await;
    let mut config = config_for(upstream);
    config.upstream.kind = UpstreamKind::OpenAiResponses;
    let proxy = spawn(router(ProxyState::with_client(config, None, client()))).await;
    let response = client()
        .post(format!("http://{proxy}/v1/responses"))
        .json(&json!({"model":"test","stream":true,"tools":[{"type":"function","name":"read"}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert!(
        response
            .text()
            .await
            .unwrap()
            .contains("response.completed")
    );
}

#[tokio::test]
async fn token_rotation_requires_current_token() {
    let upstream = spawn(Router::new().route("/v1/models", get(mock_models))).await;
    let proxy = start_proxy(upstream, Some("original".into())).await;
    let url = format!("http://{proxy}/__token");
    assert_eq!(
        client()
            .put(&url)
            .body("attacker")
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        client()
            .put(&url)
            .bearer_auth("original")
            .body("rotated")
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    assert_eq!(
        client()
            .get(format!("http://{proxy}/v1/models"))
            .bearer_auth("original")
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        client()
            .get(format!("http://{proxy}/v1/models"))
            .bearer_auth("rotated")
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
}

#[tokio::test]
async fn translated_responses_keep_upstream_error_status() {
    async fn denied() -> (StatusCode, Json<Value>) {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":{"message":"bad key SECRET_UPSTREAM_DIAGNOSTIC"}})),
        )
    }
    let upstream = spawn(Router::new().route("/v1/chat/completions", post(denied))).await;
    let proxy = start_proxy(upstream, None).await;
    let response = client()
        .post(format!("http://{proxy}/v1/responses"))
        .json(&json!({"model":"test","input":"hi"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    assert_eq!(
        response.json::<Value>().await.unwrap()["error"]["message"],
        "upstream request failed"
    );
}

// Every case uses synthetic diagnostics, credentials and URLs confined to loopback.
async fn assert_upstream_errors_are_sanitized(kind: UpstreamKind, path: &str) {
    let upstream_path = match kind {
        UpstreamKind::Anthropic => "/v1/messages",
        UpstreamKind::OpenAiResponses => "/v1/responses",
        UpstreamKind::OpenAiChat => "/v1/chat/completions",
    };
    let http = client();
    let mut failures = Vec::new();
    for status in [401, 429, 500] {
        for content_type in ["application/json", "text/event-stream"] {
            let upstream = spawn(Router::new().route(
                upstream_path,
                post(move || async move {
                    let diagnostic = json!({"error":{"message":
                        "SECRET_UPSTREAM_DIAGNOSTIC Authorization: Bearer SECRET_API_KEY http://SECRET_USER:SECRET_PASSWORD@localhost/private?key=SECRET_QUERY"
                    }});
                    let body = if content_type == "text/event-stream" {
                        format!("event: error\ndata: {diagnostic}\n\n")
                    } else {
                        diagnostic.to_string()
                    };
                    Response::builder()
                        .status(status)
                        .header("content-type", content_type)
                        .header("x-api-key", "SECRET_HEADER")
                        .header("authorization", "Bearer SECRET_HEADER")
                        .header("location", "http://SECRET_USER:SECRET_PASSWORD@localhost/")
                        .body(Body::from(body))
                        .unwrap()
                }),
            ))
            .await;
            let mut config = config_for(upstream);
            config.upstream.kind = kind;
            config.upstream.api_key = "SECRET_API_KEY".into();
            let proxy = spawn(router(ProxyState::with_client(config, None, client()))).await;
            for stream in [false, true] {
                let payload = if path == "/v1/responses" {
                    json!({"model":"test","input":"hi","stream":stream})
                } else {
                    json!({"model":"test","max_tokens":16,"messages":[{"role":"user","content":"hi"}],"stream":stream})
                };
                let response = http
                    .post(format!("http://{proxy}{path}"))
                    .json(&payload)
                    .send()
                    .await
                    .unwrap();
                let actual_status = response.status().as_u16();
                let headers = response.headers().clone();
                let text = response.text().await.unwrap();
                let body = serde_json::from_str::<Value>(&text).ok();
                let valid_envelope = body.as_ref().is_some_and(|body| {
                    body["error"]["message"]
                        .as_str()
                        .is_some_and(|s| !s.is_empty())
                        && body["error"]["type"].is_string()
                        && (path != "/v1/messages" || body["type"] == "error")
                });
                if actual_status != status
                    || headers.get("content-type").and_then(|v| v.to_str().ok())
                        != Some("application/json")
                    || format!("{headers:?}{text}").contains("SECRET")
                    || !valid_envelope
                {
                    failures.push(format!(
                        "{kind:?} {path} stream={stream} upstream={status}/{content_type}: got {actual_status}, headers={headers:?}, body={text}"
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[tokio::test]
async fn same_wire_anthropic_errors_are_sanitized() {
    assert_upstream_errors_are_sanitized(UpstreamKind::Anthropic, "/v1/messages").await;
}

#[tokio::test]
async fn same_wire_responses_errors_are_sanitized() {
    assert_upstream_errors_are_sanitized(UpstreamKind::OpenAiResponses, "/v1/responses").await;
}

#[tokio::test]
async fn same_wire_chat_errors_are_sanitized() {
    assert_upstream_errors_are_sanitized(UpstreamKind::OpenAiChat, "/v1/chat/completions").await;
}

#[tokio::test]
async fn translated_anthropic_errors_are_sanitized() {
    assert_upstream_errors_are_sanitized(UpstreamKind::OpenAiChat, "/v1/messages").await;
}

#[tokio::test]
async fn translated_responses_errors_are_sanitized() {
    assert_upstream_errors_are_sanitized(UpstreamKind::OpenAiChat, "/v1/responses").await;
}

#[tokio::test]
async fn successful_upstream_content_is_not_sanitized() {
    for (kind, path, upstream_path) in [
        (
            UpstreamKind::OpenAiChat,
            "/v1/chat/completions",
            "/v1/chat/completions",
        ),
        (UpstreamKind::Anthropic, "/v1/messages", "/v1/messages"),
        (
            UpstreamKind::OpenAiResponses,
            "/v1/responses",
            "/v1/responses",
        ),
    ] {
        for content_type in ["application/json", "text/event-stream"] {
            let upstream = spawn(Router::new().route(
                upstream_path,
                post(move || async move {
                    Response::builder()
                        .status(StatusCode::CREATED)
                        .header("content-type", content_type)
                        .body(Body::from("SECRET is legitimate successful output"))
                        .unwrap()
                }),
            ))
            .await;
            let mut config = config_for(upstream);
            config.upstream.kind = kind;
            let proxy = spawn(router(ProxyState::with_client(config, None, client()))).await;
            for stream in [false, true] {
                let response = client()
                    .post(format!("http://{proxy}{path}"))
                    .json(&json!({"model":"test","stream":stream}))
                    .send()
                    .await
                    .unwrap();
                assert_eq!(response.status(), StatusCode::CREATED);
                assert_eq!(response.headers()["content-type"], content_type);
                assert_eq!(
                    response.text().await.unwrap(),
                    "SECRET is legitimate successful output"
                );
            }
        }
    }
}

#[tokio::test]
async fn upstream_errors_do_not_wait_for_unbounded_body() {
    let upstream = spawn(Router::new().route(
        "/v1/chat/completions",
        post(|| async {
            Response::builder()
                .status(StatusCode::TOO_MANY_REQUESTS)
                .header("content-type", "application/json")
                .body(Body::from_stream(futures_util::stream::pending::<
                    Result<Bytes, std::io::Error>,
                >()))
                .unwrap()
        }),
    ))
    .await;
    let proxy = start_proxy(upstream, None).await;
    for path in ["/v1/chat/completions", "/v1/messages", "/v1/responses"] {
        for stream in [false, true] {
            let result = tokio::time::timeout(std::time::Duration::from_secs(2), async {
                let response = client()
                    .post(format!("http://{proxy}{path}"))
                    .json(&json!({"model":"test","input":"hi","messages":[{"role":"user","content":"hi"}],"stream":stream}))
                    .send()
                    .await
                    .unwrap();
                let status = response.status();
                let body = response.json::<Value>().await.unwrap();
                (status, body)
            })
            .await
            .expect("an error response must not wait for upstream body completion");
            assert_eq!(result.0, StatusCode::TOO_MANY_REQUESTS);
            assert_eq!(result.1["error"]["message"], "upstream request failed");
        }
    }
}

async fn delayed_chat_stream() -> Response {
    use futures_util::stream;
    let first =
        "data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"first\"}}]}\n\n";
    let last = "data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"second\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
    let body =
        stream::once(async move { Ok::<_, std::io::Error>(Bytes::from_static(first.as_bytes())) })
            .chain(stream::once(async {
                tokio::time::sleep(std::time::Duration::from_millis(700)).await;
                Ok::<_, std::io::Error>(Bytes::from_static(last.as_bytes()))
            }));
    Response::builder()
        .header("content-type", "text/event-stream")
        .body(Body::from_stream(body))
        .unwrap()
}

#[tokio::test]
async fn first_anthropic_event_arrives_before_upstream_finishes() {
    let upstream =
        spawn(Router::new().route("/v1/chat/completions", post(delayed_chat_stream))).await;
    let proxy = start_proxy(upstream, None).await;
    let started = std::time::Instant::now();
    let mut response = client()
        .post(format!("http://{proxy}/v1/messages"))
        .json(&json!({"model":"m","stream":true,"messages":[{"role":"user","content":"hi"}]}))
        .send()
        .await
        .unwrap();
    let mut seen = String::new();
    while !seen.contains("first") {
        let chunk = response.chunk().await.unwrap().expect("stream ends early");
        seen.push_str(&String::from_utf8_lossy(&chunk));
    }
    assert!(
        started.elapsed() < std::time::Duration::from_millis(500),
        "first token waited for upstream"
    );
    while let Some(chunk) = response.chunk().await.unwrap() {
        seen.push_str(&String::from_utf8_lossy(&chunk));
    }
    assert!(seen.contains("second"));
    assert!(seen.contains("message_stop"));
}

async fn tool_chat_stream() -> Response {
    let sse = concat!(
        "data: {\"id\":\"c2\",\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_9\",\"function\":{\"name\":\"read\",\"arguments\":\"{\\\"p\\\":\"}}]}}]}\n\n",
        "data: {\"id\":\"c2\",\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"1}\"}}]},\"finish_reason\":\"tool_calls\"}],\"usage\":{\"prompt_tokens\":4,\"completion_tokens\":2}}\n\n",
        "data: [DONE]\n\n"
    );
    Response::builder()
        .header("content-type", "text/event-stream")
        .body(Body::from(sse))
        .unwrap()
}

#[tokio::test]
async fn responses_streaming_emits_tool_call_items() {
    let upstream = spawn(Router::new().route("/v1/chat/completions", post(tool_chat_stream))).await;
    let proxy = start_proxy(upstream, None).await;
    let response = client().post(format!("http://{proxy}/v1/responses"))
        .json(&json!({"model":"m","stream":true,"input":"hi","tools":[{"type":"function","name":"read"}]}))
        .send().await.unwrap();
    assert_eq!(response.status(), 200);
    let text = response.text().await.unwrap();
    assert!(text.contains("response.created"));
    assert!(text.contains("function_call"));
    assert!(text.contains("response.function_call_arguments.delta"));
    assert!(text.contains("{\"p\":1}") || text.contains("{\\\"p\\\":1}"));
    assert!(text.contains("response.completed"));
    assert!(text.contains("\"total_tokens\":6"));
}

#[tokio::test]
async fn streaming_abort_does_not_poison_proxy() {
    let upstream =
        spawn(Router::new().route("/v1/chat/completions", post(delayed_chat_stream))).await;
    let proxy = start_proxy(upstream, None).await;
    let response = client()
        .post(format!("http://{proxy}/v1/messages"))
        .json(&json!({"model":"m","stream":true,"messages":[{"role":"user","content":"hi"}]}))
        .send()
        .await
        .unwrap();
    drop(response);
    let again = client()
        .get(format!("http://{proxy}/v1/models"))
        .send()
        .await
        .unwrap();
    assert_eq!(again.status(), 200);
}
