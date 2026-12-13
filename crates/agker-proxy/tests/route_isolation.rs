//! Immutable, authenticated per-invocation routing, with loopback fixtures only.
use agker_proxy::{IsolatedProxy, Upstream, UpstreamKind};
use axum::{Json, Router, http::HeaderMap, routing::post};
use serde_json::{Value, json};

async fn upstream() -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let router = Router::new().route("/v1/chat/completions", post(|headers: HeaderMap, Json(body): Json<Value>| async move {
        Json(json!({"auth":headers.get("authorization").unwrap().to_str().unwrap(),"model":body["model"]}))
    }));
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    (url, task)
}

#[tokio::test]
async fn simultaneous_routes_keep_distinct_keys_and_models_and_reject_cross_tokens() {
    let (base, server) = upstream().await;
    let key_a = "fixture-key-a";
    let key_b = "fixture-key-b";
    let a = IsolatedProxy::start(
        Upstream {
            base_url: base.clone(),
            api_key: key_a.into(),
            kind: UpstreamKind::OpenAiChat,
        },
        "local-a".into(),
    )
    .await
    .unwrap();
    let b = IsolatedProxy::start(
        Upstream {
            base_url: base,
            api_key: key_b.into(),
            kind: UpstreamKind::OpenAiChat,
        },
        "local-b".into(),
    )
    .await
    .unwrap();
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let post = |base: String, token: &str, model: &str| {
        http.post(format!("{base}/v1/chat/completions"))
            .bearer_auth(token)
            .json(&json!({"model":model,"messages":[]}))
            .send()
    };
    let (ra, rb) = tokio::join!(
        post(a.base_url.clone(), &a.token, "a-model"),
        post(b.base_url.clone(), &b.token, "b-model")
    );
    assert_eq!(
        ra.unwrap().json::<Value>().await.unwrap(),
        json!({"auth":format!("Bearer {key_a}"),"model":"a-model"})
    );
    assert_eq!(
        rb.unwrap().json::<Value>().await.unwrap(),
        json!({"auth":format!("Bearer {key_b}"),"model":"b-model"})
    );
    assert_eq!(
        post(a.base_url.clone(), &b.token, "wrong")
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        http.get(format!("{}/v1/models", a.base_url))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    let address = a.base_url.trim_start_matches("http://").to_owned();
    drop(a);
    tokio::task::yield_now().await;
    assert!(tokio::net::TcpStream::connect(address).await.is_err());
    server.abort();
}

#[tokio::test]
async fn isolated_proxy_refuses_empty_local_token() {
    assert!(
        IsolatedProxy::start(
            Upstream {
                base_url: "http://127.0.0.1:1/v1".into(),
                api_key: "fixture".into(),
                kind: UpstreamKind::OpenAiChat
            },
            String::new()
        )
        .await
        .is_err()
    );
}
