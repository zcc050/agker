//! Bounded, read-only model discovery. A listed model is not an inference probe.
//!
//! Discovery failure must not prevent callers from saving a manually entered ID.

use std::{collections::HashSet, fmt, time::Duration};

use reqwest::{
    Client, Url,
    header::{ACCEPT, AUTHORIZATION, HeaderMap, HeaderValue},
};
use serde::Serialize;
use serde_json::Value;

use crate::config::UpstreamKind;

const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_BODY_BYTES: usize = 1024 * 1024;
const MAX_MODELS: usize = 1024;
const MAX_ID_BYTES: usize = 256;
const MAX_NAME_BYTES: usize = 512;
const MAX_PAGES: usize = 5;
const PAGE_SIZE: &str = "100";

/// A provider-advertised model; this does not guarantee inference compatibility.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CatalogModel {
    /// Exact, nonempty upstream ID (at most 256 UTF-8 bytes).
    pub id: String,
    /// Bounded display label, falling back to the ID if absent or invalid.
    pub name: String,
}

/// Safe discovery failures. No variant retains upstream text or credentials.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogError {
    /// The base is not an HTTP(S) URL, or contains userinfo/query/fragment.
    InvalidBaseUrl,
    /// The supplied API key cannot be used as an HTTP authentication header.
    InvalidApiKey,
    /// The bounded HTTP client could not be initialized.
    ClientUnavailable,
    /// The complete discovery operation exceeded its deadline.
    Timeout,
    /// A connection or response stream failed.
    Transport,
    /// Upstream returned a non-2xx status; only the numeric status is retained.
    HttpStatus(u16),
    /// Cumulative response bytes exceeded the discovery budget.
    ResponseTooLarge,
    /// Upstream did not return a valid model-list envelope.
    InvalidResponse,
    /// The result exceeded the model count budget.
    TooManyModels,
    /// Pagination was invalid, repeated a cursor, or exceeded the page budget.
    PaginationLimit,
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBaseUrl => f.write_str("model discovery requires an HTTP(S) base URL without credentials, query or fragment"),
            Self::InvalidApiKey => f.write_str("model discovery API key is empty or invalid"),
            Self::ClientUnavailable => f.write_str("model discovery HTTP client is unavailable"),
            Self::Timeout => f.write_str("model discovery timed out"),
            Self::Transport => f.write_str("model discovery connection failed"),
            Self::HttpStatus(status) => write!(f, "model discovery upstream returned HTTP {status}"),
            Self::ResponseTooLarge => f.write_str("model discovery response exceeds the size limit"),
            Self::InvalidResponse => f.write_str("model discovery returned an invalid model list"),
            Self::TooManyModels => f.write_str("model discovery exceeds the model count limit"),
            Self::PaginationLimit => f.write_str("model discovery pagination exceeds safe limits"),
        }
    }
}

impl std::error::Error for CatalogError {}

/// GET the configured provider's model catalog, without running inference.
///
/// Accepts an HTTP(S) root or versioned base (including a gateway path prefix).
/// OpenAI Chat and Responses use Bearer authentication; Anthropic uses `x-api-key`
/// and `anthropic-version: 2023-06-01`. Redirects and ambient proxy discovery are
/// disabled. Only Anthropic's cursor pagination is followed, on the original URL.
///
/// The entire operation has a 10-second deadline, a 1 MiB cumulative streamed
/// body limit, a 1024-model limit and a five-page limit. Invalid individual IDs
/// are omitted, duplicate IDs keep the first name, and invalid names use the ID.
/// A valid empty list returns `Ok(vec![])`. No upstream error body, URL, header
/// or credential is included in returned errors (including their Debug output).
///
/// # Errors
/// Returns [`CatalogError`] for invalid configuration, transport/status errors,
/// malformed envelopes, or resource/pagination limits. Callers should still
/// permit manual model IDs after any discovery failure or empty result.
pub async fn discover_models(
    base_url: &str,
    api_key: &str,
    kind: UpstreamKind,
) -> Result<Vec<CatalogModel>, CatalogError> {
    let url = models_url(base_url)?;
    let headers = auth_headers(api_key, kind)?;
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(DISCOVERY_TIMEOUT)
        .build()
        .map_err(|_| CatalogError::ClientUnavailable)?;

    tokio::time::timeout(DISCOVERY_TIMEOUT, fetch_models(&client, url, headers, kind))
        .await
        .map_err(|_| CatalogError::Timeout)?
}

fn models_url(base_url: &str) -> Result<Url, CatalogError> {
    if base_url.len() > 4096 || base_url.chars().any(char::is_control) {
        return Err(CatalogError::InvalidBaseUrl);
    }
    let mut url = Url::parse(base_url).map_err(|_| CatalogError::InvalidBaseUrl)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(CatalogError::InvalidBaseUrl);
    }
    let path = url.path().trim_end_matches('/');
    let path = if path.ends_with("/v1") {
        format!("{path}/models")
    } else {
        format!("{path}/v1/models")
    };
    url.set_path(&path);
    Ok(url)
}

fn auth_headers(api_key: &str, kind: UpstreamKind) -> Result<HeaderMap, CatalogError> {
    if api_key.is_empty()
        || api_key.len() > 8192
        || api_key.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(CatalogError::InvalidApiKey);
    }
    let mut headers = HeaderMap::new();
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    let mut auth = match kind {
        UpstreamKind::OpenAiChat | UpstreamKind::OpenAiResponses => {
            HeaderValue::from_str(&format!("Bearer {api_key}"))
        }
        UpstreamKind::Anthropic => HeaderValue::from_str(api_key),
    }
    .map_err(|_| CatalogError::InvalidApiKey)?;
    auth.set_sensitive(true);
    match kind {
        UpstreamKind::OpenAiChat | UpstreamKind::OpenAiResponses => {
            headers.insert(AUTHORIZATION, auth);
        }
        UpstreamKind::Anthropic => {
            headers.insert("x-api-key", auth);
            headers.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
        }
    }
    Ok(headers)
}

fn transport_error(error: reqwest::Error) -> CatalogError {
    if error.is_timeout() {
        CatalogError::Timeout
    } else {
        CatalogError::Transport
    }
}

async fn fetch_models(
    client: &Client,
    url: Url,
    headers: HeaderMap,
    kind: UpstreamKind,
) -> Result<Vec<CatalogModel>, CatalogError> {
    let mut models = Vec::new();
    let mut ids = HashSet::new();
    let mut cursors = HashSet::new();
    let mut cursor: Option<String> = None;
    let mut remaining_bytes = MAX_BODY_BYTES;

    for page_index in 0..MAX_PAGES {
        let mut page_url = url.clone();
        if kind == UpstreamKind::Anthropic {
            page_url.query_pairs_mut().append_pair("limit", PAGE_SIZE);
            if let Some(cursor) = &cursor {
                page_url.query_pairs_mut().append_pair("after_id", cursor);
            }
        }
        let response = client
            .get(page_url)
            .headers(headers.clone())
            .send()
            .await
            .map_err(transport_error)?;
        if !response.status().is_success() {
            // Never read/format an upstream error body: it can reflect secrets.
            return Err(CatalogError::HttpStatus(response.status().as_u16()));
        }
        let body = read_body(response, &mut remaining_bytes).await?;
        let page = parse_page(&body, kind)?;
        for model in page.models {
            if ids.insert(model.id.clone()) {
                if models.len() == MAX_MODELS {
                    return Err(CatalogError::TooManyModels);
                }
                models.push(model);
            }
        }
        let Some(next) = page.next_cursor else {
            return Ok(models);
        };
        if page_index + 1 == MAX_PAGES || !cursors.insert(next.clone()) {
            return Err(CatalogError::PaginationLimit);
        }
        cursor = Some(next);
    }
    Err(CatalogError::PaginationLimit)
}

async fn read_body(
    mut response: reqwest::Response,
    remaining: &mut usize,
) -> Result<Vec<u8>, CatalogError> {
    if response
        .content_length()
        .is_some_and(|n| n > *remaining as u64)
    {
        return Err(CatalogError::ResponseTooLarge);
    }
    let mut body = Vec::new();
    // Enforce the budget on actual streamed bytes, not just Content-Length.
    while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
        if chunk.len() > *remaining {
            return Err(CatalogError::ResponseTooLarge);
        }
        *remaining -= chunk.len();
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

struct ModelPage {
    models: Vec<CatalogModel>,
    next_cursor: Option<String>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_BYTES
        && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn parse_page(body: &[u8], kind: UpstreamKind) -> Result<ModelPage, CatalogError> {
    if body.len() > MAX_BODY_BYTES {
        return Err(CatalogError::ResponseTooLarge);
    }
    let value: Value = serde_json::from_slice(body).map_err(|_| CatalogError::InvalidResponse)?;
    let data = value
        .get("data")
        .and_then(Value::as_array)
        .ok_or(CatalogError::InvalidResponse)?;
    let mut models = Vec::new();
    for entry in data {
        let Some(id) = entry
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| valid_id(id))
        else {
            continue;
        };
        let label = if kind == UpstreamKind::Anthropic {
            entry.get("display_name").or_else(|| entry.get("name"))
        } else {
            entry.get("name").or_else(|| entry.get("display_name"))
        };
        let name = label
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| {
                !name.is_empty()
                    && name.len() <= MAX_NAME_BYTES
                    && !name.chars().any(char::is_control)
            })
            .unwrap_or(id);
        models.push(CatalogModel {
            id: id.to_owned(),
            name: name.to_owned(),
        });
    }
    let has_more = match value.get("has_more") {
        Some(Value::Bool(value)) => *value,
        None => false,
        _ => return Err(CatalogError::InvalidResponse),
    };
    let next_cursor = if kind == UpstreamKind::Anthropic && has_more {
        if data.is_empty() {
            return Err(CatalogError::PaginationLimit);
        }
        Some(
            value
                .get("last_id")
                .and_then(Value::as_str)
                .filter(|id| valid_id(id))
                .ok_or(CatalogError::PaginationLimit)?
                .to_owned(),
        )
    } else {
        None
    };
    Ok(ModelPage {
        models,
        next_cursor,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        sync::mpsc,
    };

    #[test]
    fn url_joins_roots_versioned_roots_and_gateway_prefixes() {
        for (base, expected) in [
            ("https://example.test", "https://example.test/v1/models"),
            ("https://example.test/", "https://example.test/v1/models"),
            ("https://example.test/v1", "https://example.test/v1/models"),
            (
                "https://example.test/v1///",
                "https://example.test/v1/models",
            ),
            (
                "https://example.test/gateway/v1/",
                "https://example.test/gateway/v1/models",
            ),
            (
                "https://example.test/gateway/",
                "https://example.test/gateway/v1/models",
            ),
            ("http://[::1]:8080/v1", "http://[::1]:8080/v1/models"),
        ] {
            assert_eq!(models_url(base).unwrap().as_str(), expected);
        }
    }

    #[test]
    fn url_rejects_credentials_query_fragments_and_non_http_schemes() {
        for base in [
            "invalid",
            "ftp://example.test",
            "https://u:secret@example.test",
            "https://example.test?key=secret",
            "https://example.test/#secret",
            "https://example.test/\n",
        ] {
            assert_eq!(models_url(base), Err(CatalogError::InvalidBaseUrl));
        }
    }

    #[test]
    fn parsing_openai_uses_ids_and_optional_names() {
        let page = parse_page(
            br#"{"data":[{"id":"model-a"},{"id":"model-b","name":" Friendly "}]}"#,
            UpstreamKind::OpenAiResponses,
        )
        .unwrap();
        assert_eq!(
            page.models,
            vec![
                CatalogModel {
                    id: "model-a".into(),
                    name: "model-a".into()
                },
                CatalogModel {
                    id: "model-b".into(),
                    name: "Friendly".into()
                }
            ]
        );
    }

    #[test]
    fn parsing_anthropic_uses_display_names_and_cursor() {
        let page = parse_page(br#"{"data":[{"id":"model-a","display_name":"Model A"}],"has_more":true,"last_id":"model-a"}"#, UpstreamKind::Anthropic).unwrap();
        assert_eq!(
            (page.models[0].name.as_str(), page.next_cursor.as_deref()),
            ("Model A", Some("model-a"))
        );
    }

    #[test]
    fn parsing_rejects_malformed_envelopes_and_json() {
        for body in [
            b"{".as_slice(),
            b"[]",
            b"{}",
            b"{\"data\":null}",
            b"{\"data\":{}}",
            b"{\"data\":[],\"has_more\":\"true\"}",
        ] {
            assert!(matches!(
                parse_page(body, UpstreamKind::OpenAiChat),
                Err(CatalogError::InvalidResponse)
            ));
        }
    }

    #[test]
    fn parsing_accepts_an_empty_catalog() {
        assert!(
            parse_page(br#"{"data":[]}"#, UpstreamKind::Anthropic)
                .unwrap()
                .models
                .is_empty()
        );
    }

    #[test]
    fn parsing_skips_bad_ids_and_bounds_display_names_without_changing_ids() {
        let body = serde_json::to_vec(&serde_json::json!({"data":[null, {}, {"id":7}, {"id":""}, {"id":" a"}, {"id":"a\nb"}, {"id":"x".repeat(MAX_ID_BYTES+1)}, {"id":"ok","name":"界".repeat(MAX_NAME_BYTES)}, {"id":"fine","name":"bad\nname"}]})).unwrap();
        let page = parse_page(&body, UpstreamKind::OpenAiChat).unwrap();
        assert_eq!(
            page.models,
            vec![
                CatalogModel {
                    id: "ok".into(),
                    name: "ok".into()
                },
                CatalogModel {
                    id: "fine".into(),
                    name: "fine".into()
                }
            ]
        );
    }

    #[test]
    fn parsing_rejects_body_over_the_size_budget() {
        assert!(matches!(
            parse_page(&vec![b' '; MAX_BODY_BYTES + 1], UpstreamKind::OpenAiChat),
            Err(CatalogError::ResponseTooLarge)
        ));
    }

    #[test]
    fn parsing_rejects_invalid_anthropic_pagination() {
        for body in [
            br#"{"data":[],"has_more":true,"last_id":"x"}"#.as_slice(),
            br#"{"data":[{"id":"x"}],"has_more":true}"#,
            br#"{"data":[{"id":"x"}],"has_more":true,"last_id":"bad cursor"}"#,
        ] {
            assert!(matches!(
                parse_page(body, UpstreamKind::Anthropic),
                Err(CatalogError::PaginationLimit)
            ));
        }
    }

    #[test]
    fn invalid_auth_header_errors_never_echo_the_key() {
        let secret = "test-secret\r\ninjected: value";
        let error = auth_headers(secret, UpstreamKind::Anthropic).unwrap_err();
        assert_eq!(
            (error.to_string(), format!("{error:?}")),
            (
                "model discovery API key is empty or invalid".into(),
                "InvalidApiKey".into()
            )
        );
    }

    // A loopback-only HTTP fixture; records requests, never contacts a provider.
    async fn server(
        responses: Vec<String>,
    ) -> (
        String,
        mpsc::UnboundedReceiver<String>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (sender, receiver) = mpsc::unbounded_channel();
        let task = tokio::spawn(async move {
            for response in responses {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buffer = [0; 1024];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = socket.read(&mut buffer).await.unwrap();
                    if n == 0 {
                        break;
                    }
                    request.extend_from_slice(&buffer[..n]);
                    assert!(request.len() <= 16384);
                }
                let _ = sender.send(String::from_utf8(request).unwrap());
                // A size-limit rejection can close the socket before all bytes write.
                let _ = socket.write_all(response.as_bytes()).await;
            }
        });
        (format!("http://{address}"), receiver, task)
    }

    fn json_response(body: &str) -> String {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    #[tokio::test]
    async fn http_openai_kinds_use_get_bearer_and_deduplicate_first_name() {
        for kind in [UpstreamKind::OpenAiChat, UpstreamKind::OpenAiResponses] {
            let (base, mut requests, task) = server(vec![json_response(
                r#"{"data":[{"id":"a","name":"First"},{"id":"a","name":"Second"},{"id":"b"}]}"#,
            )])
            .await;
            let models = discover_models(&format!("{base}/v1/"), "fixture-key", kind)
                .await
                .unwrap();
            let request = requests.recv().await.unwrap().to_ascii_lowercase();
            assert!(request.starts_with("get /v1/models http/1.1\r\n"));
            assert!(request.contains("authorization: bearer fixture-key\r\n"));
            assert!(!request.contains("x-api-key:"));
            assert_eq!(
                models,
                vec![
                    CatalogModel {
                        id: "a".into(),
                        name: "First".into()
                    },
                    CatalogModel {
                        id: "b".into(),
                        name: "b".into()
                    }
                ]
            );
            task.await.unwrap();
        }
    }

    #[tokio::test]
    async fn http_anthropic_uses_native_headers_and_same_endpoint_cursor_pagination() {
        let (base, mut requests, task) = server(vec![
            json_response(
                r#"{"data":[{"id":"a","display_name":"A"}],"has_more":true,"last_id":"a"}"#,
            ),
            json_response(
                r#"{"data":[{"id":"a"},{"id":"b","display_name":"B"}],"has_more":false}"#,
            ),
        ])
        .await;
        let models = discover_models(&base, "fixture-key", UpstreamKind::Anthropic)
            .await
            .unwrap();
        let first = requests.recv().await.unwrap().to_ascii_lowercase();
        let second = requests.recv().await.unwrap().to_ascii_lowercase();
        assert!(first.starts_with("get /v1/models?limit=100 http/1.1\r\n"));
        assert!(second.starts_with("get /v1/models?limit=100&after_id=a http/1.1\r\n"));
        assert!(first.contains("x-api-key: fixture-key\r\n"));
        assert!(first.contains("anthropic-version: 2023-06-01\r\n"));
        assert!(!first.contains("authorization:"));
        assert_eq!(
            models,
            vec![
                CatalogModel {
                    id: "a".into(),
                    name: "A".into()
                },
                CatalogModel {
                    id: "b".into(),
                    name: "B".into()
                }
            ]
        );
        task.await.unwrap();
    }

    #[tokio::test]
    async fn http_error_body_and_url_secrets_never_appear_in_error() {
        let body = "fixture-secret reflected raw error";
        let (base, _, task) = server(vec![format!(
            "HTTP/1.1 401 Unauthorized\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )])
        .await;
        let error = discover_models(
            &format!("{base}/fixture-secret"),
            "fixture-secret",
            UpstreamKind::OpenAiChat,
        )
        .await
        .unwrap_err();
        assert_eq!(
            (error.to_string(), format!("{error:?}")),
            (
                "model discovery upstream returned HTTP 401".into(),
                "HttpStatus(401)".into()
            )
        );
        task.await.unwrap();
    }

    #[tokio::test]
    async fn http_redirect_never_contacts_the_redirect_destination() {
        let destination = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = destination.local_addr().unwrap();
        let (base, _requests, task) = server(vec![format!("HTTP/1.1 302 Found\r\nLocation: http://{address}/steal\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")]).await;
        assert_eq!(
            discover_models(&base, "fixture-secret", UpstreamKind::Anthropic).await,
            Err(CatalogError::HttpStatus(302))
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(100), destination.accept())
                .await
                .is_err()
        );
        task.await.unwrap();
    }

    #[tokio::test]
    async fn http_declared_oversized_body_is_rejected_before_reading() {
        let (base, _requests, task) = server(vec![format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            MAX_BODY_BYTES + 1
        )])
        .await;
        assert_eq!(
            discover_models(&base, "fixture", UpstreamKind::OpenAiChat).await,
            Err(CatalogError::ResponseTooLarge)
        );
        task.await.unwrap();
    }

    #[tokio::test]
    async fn http_chunked_body_without_content_length_is_size_limited() {
        let body = "x".repeat(MAX_BODY_BYTES + 1);
        let (base, _requests, task) = server(vec![format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n", body.len())]).await;
        assert_eq!(
            discover_models(&base, "fixture", UpstreamKind::OpenAiChat).await,
            Err(CatalogError::ResponseTooLarge)
        );
        task.await.unwrap();
    }

    #[tokio::test]
    async fn http_repeated_pagination_cursor_is_rejected() {
        let response = json_response(r#"{"data":[{"id":"a"}],"has_more":true,"last_id":"a"}"#);
        let (base, _requests, task) = server(vec![response.clone(), response]).await;
        assert_eq!(
            discover_models(&base, "fixture", UpstreamKind::Anthropic).await,
            Err(CatalogError::PaginationLimit)
        );
        task.await.unwrap();
    }

    #[tokio::test]
    async fn http_pagination_stops_at_five_pages() {
        let responses = (0..MAX_PAGES)
            .map(|i| {
                json_response(&format!(
                    r#"{{"data":[{{"id":"m{i}"}}],"has_more":true,"last_id":"m{i}"}}"#
                ))
            })
            .collect();
        let (base, _requests, task) = server(responses).await;
        assert_eq!(
            discover_models(&base, "fixture", UpstreamKind::Anthropic).await,
            Err(CatalogError::PaginationLimit)
        );
        task.await.unwrap();
    }

    #[tokio::test]
    async fn http_unique_model_count_is_limited() {
        let data: Vec<_> = (0..=MAX_MODELS)
            .map(|i| serde_json::json!({"id":format!("m{i}")}))
            .collect();
        let (base, _requests, task) = server(vec![json_response(
            &serde_json::json!({"data":data}).to_string(),
        )])
        .await;
        assert_eq!(
            discover_models(&base, "fixture", UpstreamKind::OpenAiChat).await,
            Err(CatalogError::TooManyModels)
        );
        task.await.unwrap();
    }
}
