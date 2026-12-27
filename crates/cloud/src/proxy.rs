//! The reverse proxy: a signed-in user's `/api/*` goes to their worker with the worker's token, in both directions as a stream (an
//! upload is not held in memory, the event stream flushes as it comes, `Range` and its `206` pass as they are).

use axum::body::Body;
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Request, Response, StatusCode, Uri};
use http_body_util::BodyExt;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;

use crate::workers::Lease;

pub type Client = hyper_util::client::legacy::Client<HttpConnector, Body>;

pub fn new_client() -> Client {
    hyper_util::client::legacy::Client::builder(TokioExecutor::new()).pool_max_idle_per_host(8).build(HttpConnector::new())
}

/// Headers that belong to one connection, not to the message.
const HOP_BY_HOP: &[&str] = &["connection", "keep-alive", "proxy-authenticate", "proxy-authorization", "proxy-connection", "te", "trailer", "transfer-encoding", "upgrade"];
/// What the browser sent that must not reach the worker: its own credentials, and what the gateway says in its place.
const NOT_FORWARDED: &[&str] = &["host", "cookie", "authorization", "origin", "x-forwarded-for", "x-forwarded-host", "x-forwarded-proto", "x-forwarded-port", "forwarded", "x-real-ip"];

/// What the worker needs to know of how the browser came (the gateway's own word, from `--trust-proxy` or the plain request).
pub struct Via {
    pub host: String,
    pub proto: &'static str,
}

/// The request as the worker gets it: the browser's headers without its credentials, then the worker's own token.
fn worker_headers(from: &HeaderMap, port: u16, token: &str, via: &Via) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for (name, value) in from {
        if !HOP_BY_HOP.contains(&name.as_str()) && !NOT_FORWARDED.contains(&name.as_str()) {
            headers.append(name.clone(), value.clone());
        }
    }
    headers.insert(header::HOST, HeaderValue::from_str(&format!("127.0.0.1:{port}")).expect("a host"));
    headers.insert(header::AUTHORIZATION, HeaderValue::from_str(&format!("Bearer {token}")).expect("a token is plain text"));
    if let Ok(host) = HeaderValue::from_str(&via.host) {
        headers.insert(HeaderName::from_static("x-forwarded-host"), host);
    }
    headers.insert(HeaderName::from_static("x-forwarded-proto"), HeaderValue::from_static(via.proto));
    headers
}

fn bad_gateway(message: &str) -> Response<Body> {
    crate::routes::problem(StatusCode::BAD_GATEWAY, "service_down", message)
}

/// Sends the request to the worker and gives its answer back as a stream. The lease lives as long as the answer's body does.
pub async fn forward(client: &Client, lease: Lease, request: Request<Body>, via: &Via) -> Response<Body> {
    let (parts, body) = request.into_parts();
    let worker = lease.worker();
    let path = parts.uri.path_and_query().map_or("/", |path| path.as_str());
    let Ok(uri) = format!("http://127.0.0.1:{}{path}", worker.port).parse::<Uri>() else {
        return crate::routes::problem(StatusCode::BAD_REQUEST, "bad_input", "That address cannot be used.");
    };
    let mut upstream = Request::new(body);
    *upstream.method_mut() = parts.method;
    *upstream.uri_mut() = uri;
    *upstream.headers_mut() = worker_headers(&parts.headers, worker.port, worker.token(), via);
    match client.request(upstream).await {
        Ok(answer) => {
            let (mut head, body) = answer.into_parts();
            for name in HOP_BY_HOP {
                head.headers.remove(*name);
            }
            // The lease is in the body, so the worker counts as busy until the last byte (or the browser leaving).
            let body = Body::new(body.map_frame(move |frame| {
                let _busy = &lease;
                frame
            }));
            Response::from_parts(head, body)
        }
        Err(error) => {
            tracing::warn!(user_id = worker.user_id, %error, "the worker did not answer");
            bad_gateway("Your Clipkit session is not answering. Try again in a moment.")
        }
    }
}

/// The status of a plain GET on a worker (for the health wait); `None` when it cannot be reached.
pub async fn status_of(client: &Client, port: u16, path: &str, token: Option<&str>) -> Option<u16> {
    let mut request = Request::get(format!("http://127.0.0.1:{port}{path}"));
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let answer = tokio::time::timeout(std::time::Duration::from_secs(5), client.request(request.body(Body::empty()).ok()?)).await.ok()?.ok()?;
    let status = answer.status().as_u16();
    // The body is not needed; dropping the answer closes the connection.
    drop(answer);
    Some(status)
}

/// Whether the worker says it is busy (`busy` of `/api/health`: a video job running or waiting). False when it does not say or cannot be asked.
pub async fn is_busy(client: &Client, port: u16, token: &str) -> bool {
    let request = Request::get(format!("http://127.0.0.1:{port}/api/health")).header(header::AUTHORIZATION, format!("Bearer {token}"));
    let Ok(request) = request.body(Body::empty()) else { return false };
    let Ok(Ok(answer)) = tokio::time::timeout(std::time::Duration::from_secs(5), client.request(request)).await else { return false };
    if answer.status() != StatusCode::OK {
        return false;
    }
    let Ok(Ok(bytes)) = tokio::time::timeout(std::time::Duration::from_secs(5), answer.into_body().collect()).await else { return false };
    serde_json::from_slice::<serde_json::Value>(&bytes.to_bytes()).ok().and_then(|health| health["busy"].as_bool()).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_browsers_credentials_are_replaced_by_the_workers_token() {
        let mut from = HeaderMap::new();
        from.insert(header::COOKIE, "clipkit_session=abc; clipkit_token=zzz".parse().unwrap());
        from.insert(header::AUTHORIZATION, "Bearer attacker".parse().unwrap());
        from.insert(header::ORIGIN, "https://evil.example".parse().unwrap());
        from.insert(header::HOST, "clipkit.example.com".parse().unwrap());
        from.insert("x-forwarded-for", "1.2.3.4".parse().unwrap());
        from.insert(header::CONNECTION, "keep-alive".parse().unwrap());
        from.insert(header::RANGE, "bytes=0-9".parse().unwrap());
        from.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
        let via = Via { host: "clipkit.example.com".into(), proto: "https" };
        let out = worker_headers(&from, 4000, "wtoken", &via);
        assert!(out.get(header::COOKIE).is_none() && out.get(header::ORIGIN).is_none() && out.get("x-forwarded-for").is_none() && out.get(header::CONNECTION).is_none());
        assert_eq!(out[header::AUTHORIZATION], "Bearer wtoken");
        assert_eq!(out[header::HOST], "127.0.0.1:4000");
        assert_eq!(out[header::RANGE], "bytes=0-9");
        assert_eq!(out[header::CONTENT_TYPE], "application/json");
        assert_eq!(out["x-forwarded-host"], "clipkit.example.com");
        assert_eq!(out["x-forwarded-proto"], "https");
    }
}
