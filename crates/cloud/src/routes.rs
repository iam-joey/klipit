//! The gateway's routes: `/auth/*`, `/api/credits`, `/api/*` (proxied), `/internal/slot*` and `/internal/credits/*` (for the workers), `/health`, and the UI.

// A refusal is a whole `Response`, which is what the handlers return, so the `Err` side of these small helpers is large on purpose.
#![allow(clippy::result_large_err)]

use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use tower_http::services::{ServeDir, ServeFile};

use crate::auth::{self, SignupRefusal, Signups};
use crate::credits::Refusal;
use crate::db::User;
use crate::proxy::Via;
use crate::slots::Answer;
use crate::Gateway;

pub const COOKIE: &str = "clipkit_session";

type App = Arc<Gateway>;

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64)
}

/// An error in the same shape as the worker's `Problem` (`code`, `message`), so that the UI reads both the same way.
pub fn problem(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({ "code": code, "message": message, "fix": null, "subject": null, "detail": null }))).into_response()
}

pub fn router(app: App) -> Router {
    let index = app.config.ui.join("index.html");
    let ui = ServeDir::new(&app.config.ui).fallback(ServeFile::new(index));
    Router::new()
        .route("/health", get(health))
        .route("/auth/signup", post(signup))
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
        .route("/auth/me", get(me))
        .route("/internal/slot", post(slot))
        .route("/internal/slot/release", post(slot_release))
        .route("/internal/credits/hold", post(credits_hold))
        .route("/internal/credits/charge", post(credits_charge))
        .route("/internal/credits/release", post(credits_release))
        .route("/api/credits", get(credits))
        .route("/api/{*rest}", any(api))
        // Facebook's way back from the Instagram login: the browser comes with its session cookie, and the worker finishes the login.
        .route("/instagram/callback", get(api))
        .fallback_service(ui)
        .layer(middleware::from_fn_with_state(app.clone(), same_site_only))
        .with_state(app)
}

async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") }))
}

// ---- who is asking ----

fn header_text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

fn first_of(headers: &HeaderMap, name: &str) -> Option<String> {
    header_text(headers, name).and_then(|value| value.split(',').next()).map(|value| value.trim().to_string()).filter(|value| !value.is_empty())
}

/// How the browser reached us: the public address when it is set, else the proxy's word when trusted, else the plain request.
pub fn via(app: &Gateway, headers: &HeaderMap) -> Via {
    if let Some(url) = &app.config.public_url {
        let (scheme, host) = url.split_once("://").unwrap_or(("http", url));
        return Via { host: host.split('/').next().unwrap_or_default().to_string(), proto: if scheme == "https" { "https" } else { "http" } };
    }
    let host = app.config.trust_proxy.then(|| first_of(headers, "x-forwarded-host")).flatten().or_else(|| header_text(headers, "host").map(str::to_string)).unwrap_or_default();
    let https = app.config.trust_proxy && first_of(headers, "x-forwarded-proto").is_some_and(|proto| proto == "https");
    Via { host, proto: if https { "https" } else { "http" } }
}

fn client_ip(app: &Gateway, headers: &HeaderMap, peer: SocketAddr) -> String {
    if app.config.trust_proxy {
        if let Some(address) = first_of(headers, "x-forwarded-for") {
            return address;
        }
    }
    peer.ip().to_string()
}

fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let cookies = header_text(headers, "cookie")?;
    cookies.split(';').filter_map(|pair| pair.trim().split_once('=')).find(|(key, _)| *key == name).map(|(_, value)| value.to_string())
}

/// The account of the request's session cookie.
pub fn current_user(app: &Gateway, headers: &HeaderMap) -> Option<User> {
    let token = cookie_value(headers, COOKIE)?;
    app.db.user_of_session(&auth::session_hash(&token), now()).ok().flatten()
}

fn session_cookie(value: &str, max_age: i64, secure: bool) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!("{COOKIE}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}")).expect("a cookie")
}

/// A request that changes something and says it comes from a page of another site is refused (the cookie is `SameSite=Lax`, which
/// already keeps it from being sent; this is the second lock).
async fn same_site_only(State(app): State<App>, request: Request, next: Next) -> Response {
    let changes = !matches!(*request.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if changes {
        if let Some(origin) = header_text(request.headers(), "origin") {
            let their = origin.split_once("://").map_or(origin, |(_, rest)| rest);
            let ours = [header_text(request.headers(), "host").unwrap_or_default().to_string(), via(&app, request.headers()).host];
            if !ours.iter().any(|host| host == their) {
                return problem(StatusCode::FORBIDDEN, "bad_input", "Another site may not ask this.");
            }
        }
    }
    next.run(request).await
}

// ---- accounts ----

#[derive(Deserialize)]
struct Credentials {
    email: String,
    password: String,
    invite: Option<String>,
}

fn read<T: serde::de::DeserializeOwned>(body: &Bytes) -> Result<T, Response> {
    serde_json::from_slice(body).map_err(|_| problem(StatusCode::BAD_REQUEST, "bad_input", "Send the email and password as JSON."))
}

fn who(user: &User) -> Json<Value> {
    Json(json!({ "id": user.id, "email": user.email }))
}

/// Starts a session for the account: the answer carries the cookie.
fn start_session(app: &Gateway, headers: &HeaderMap, user: &User) -> Response {
    let token = auth::new_session_token();
    let at = now();
    if app.db.add_session(&auth::session_hash(&token), user.id, at, at + auth::SESSION_SECONDS).is_err() {
        return problem(StatusCode::INTERNAL_SERVER_ERROR, "unexpected", "Could not sign you in. Try again.");
    }
    let mut response = who(user).into_response();
    let secure = via(app, headers).proto == "https";
    response.headers_mut().insert(header::SET_COOKIE, session_cookie(&token, auth::SESSION_SECONDS, secure));
    response
}

async fn signup(State(app): State<App>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Bytes) -> Response {
    let ip = format!("signup:{}", client_ip(&app, &headers, peer));
    if !app.signup_by_ip.allowed(&ip, now()) {
        return problem(StatusCode::TOO_MANY_REQUESTS, "busy", "Too many sign-up attempts. Try again later.");
    }
    app.signup_by_ip.fail(&ip, now());
    let form: Credentials = match read(&body) {
        Ok(form) => form,
        Err(response) => return response,
    };
    match auth::check_signup(app.config.signups, &app.config.invite_codes, form.invite.as_deref()) {
        Ok(()) => {}
        Err(SignupRefusal::Closed) => return problem(StatusCode::FORBIDDEN, "bad_input", "Sign-ups are closed."),
        Err(SignupRefusal::BadInvite) => {
            let given = form.invite.as_deref().is_some_and(|code| !code.trim().is_empty());
            let message = if given { "That invite code is not right." } else { "Clipkit is invite-only for now. Enter your invite code." };
            return problem(StatusCode::FORBIDDEN, "invite_required", message);
        }
    }
    let Some(email) = auth::clean_email(&form.email) else {
        return problem(StatusCode::BAD_REQUEST, "bad_input", "That does not look like an email address.");
    };
    if form.password.chars().count() < auth::MIN_PASSWORD {
        return problem(StatusCode::BAD_REQUEST, "bad_input", &format!("Use a password of at least {} characters.", auth::MIN_PASSWORD));
    }
    let password = form.password;
    let Ok(Ok(hash)) = tokio::task::spawn_blocking(move || auth::hash_password(&password)).await else {
        return problem(StatusCode::INTERNAL_SERVER_ERROR, "unexpected", "Could not make the account. Try again.");
    };
    match app.db.create_user(&email, &hash, now()) {
        Ok(Some(id)) => {
            let gift = app.config.credits.signup;
            if gift > 0 && app.db.credit_grant(id, gift, "signup", None, now()).is_err() {
                tracing::error!(user_id = id, "could not give the sign-up credits");
            }
            start_session(&app, &headers, &User { id, email, password_hash: hash, disabled: false })
        }
        Ok(None) => problem(StatusCode::CONFLICT, "bad_input", "There is an account with that email already. Sign in instead."),
        Err(_) => problem(StatusCode::INTERNAL_SERVER_ERROR, "unexpected", "Could not make the account. Try again."),
    }
}

async fn login(State(app): State<App>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Bytes) -> Response {
    let form: Credentials = match read(&body) {
        Ok(form) => form,
        Err(response) => return response,
    };
    let email = auth::clean_email(&form.email).unwrap_or_default();
    let (by_email, by_ip) = (format!("email:{email}"), format!("ip:{}", client_ip(&app, &headers, peer)));
    if !app.login_by_email.allowed(&by_email, now()) || !app.login_by_ip.allowed(&by_ip, now()) {
        let mut response = problem(StatusCode::TOO_MANY_REQUESTS, "busy", "Too many sign-in attempts. Wait a few minutes and try again.");
        response.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("300"));
        return response;
    }
    let found = if email.is_empty() { None } else { app.db.user_by_email(&email).ok().flatten() };
    // Without an account the password is checked against a made-up hash, so that the time does not say whether the email exists.
    let stored = found.as_ref().map_or_else(|| app.dummy_hash.clone(), |user| user.password_hash.clone());
    let password = form.password;
    let matches = tokio::task::spawn_blocking(move || auth::verify_password(&password, &stored)).await.unwrap_or(false);
    match found {
        Some(user) if matches && !user.disabled => {
            app.login_by_email.clear(&by_email);
            start_session(&app, &headers, &user)
        }
        _ => {
            app.login_by_email.fail(&by_email, now());
            app.login_by_ip.fail(&by_ip, now());
            problem(StatusCode::UNAUTHORIZED, "not_signed_in", "The email or the password is not right.")
        }
    }
}

async fn logout(State(app): State<App>, headers: HeaderMap) -> Response {
    if let Some(token) = cookie_value(&headers, COOKIE) {
        let _ = app.db.delete_session(&auth::session_hash(&token));
    }
    let mut response = Json(json!({ "ok": true })).into_response();
    response.headers_mut().insert(header::SET_COOKIE, session_cookie("", 0, via(&app, &headers).proto == "https"));
    response
}

async fn me(State(app): State<App>, headers: HeaderMap) -> Response {
    match current_user(&app, &headers) {
        Some(user) => who(&user).into_response(),
        None => {
            // The sign-in page asks for the invite code up front when the sign-ups need one.
            let mut response = not_signed_in();
            if app.config.signups == Signups::Invite {
                response = (StatusCode::UNAUTHORIZED, Json(json!({ "code": "not_signed_in", "message": "Sign in to use Clipkit.", "fix": null, "subject": null, "detail": null, "invite_required": true }))).into_response();
            }
            response
        }
    }
}

fn not_signed_in() -> Response {
    problem(StatusCode::UNAUTHORIZED, "not_signed_in", "Sign in to use Clipkit.")
}

// ---- the proxy ----

async fn api(State(app): State<App>, request: Request) -> Response {
    let Some(user) = current_user(&app, request.headers()) else { return not_signed_in() };
    let via = via(&app, request.headers());
    let lease = match app.workers.ensure(user.id).await {
        Ok(lease) => lease,
        Err(error) => {
            tracing::error!(user_id = user.id, %error, "no worker");
            return problem(StatusCode::SERVICE_UNAVAILABLE, "service_down", "Your Clipkit session could not be started. Try again in a moment.");
        }
    };
    let (parts, body) = request.into_parts();
    crate::proxy::forward(&app.client, lease, axum::http::Request::from_parts(parts, Body::new(body)), &via).await
}

// ---- the slots (for the workers) ----

#[derive(Deserialize)]
struct SlotRequest {
    job_id: Value,
}

/// The job's id as text (a worker may send a number or a string).
fn job_key(request: &SlotRequest) -> Option<String> {
    match &request.job_id {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// Only a worker, from this machine: the peer is loopback, no proxy header is on the request (something that came through the
/// reverse proxy has one), and the bearer token is one of the running workers'. Gives the user the worker belongs to.
fn worker_caller(app: &Gateway, headers: &HeaderMap, peer: SocketAddr) -> Result<i64, Response> {
    let forwarded = ["x-forwarded-for", "x-forwarded-host", "forwarded", "x-real-ip"].iter().any(|name| headers.contains_key(*name));
    if !peer.ip().is_loopback() || forwarded {
        return Err(problem(StatusCode::NOT_FOUND, "not_found", "There is no such address."));
    }
    let token = header_text(headers, "authorization").and_then(|value| value.strip_prefix("Bearer ")).map(str::trim).unwrap_or_default();
    app.workers.user_of_token(token).ok_or_else(|| problem(StatusCode::UNAUTHORIZED, "not_signed_in", "A worker's token is needed."))
}

async fn slot(State(app): State<App>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Bytes) -> Response {
    let user = match worker_caller(&app, &headers, peer) {
        Ok(user) => user,
        Err(response) => return response,
    };
    let Some(job) = read::<SlotRequest>(&body).ok().and_then(|request| job_key(&request)) else {
        return problem(StatusCode::BAD_REQUEST, "bad_input", "Send {\"job_id\": ...}.");
    };
    match app.slots.acquire(&(user, job.clone()), app.config.slot_poll).await {
        Answer::Granted => Json(json!({ "granted": true, "slot_id": format!("{user}-{job}") })).into_response(),
        Answer::Waiting(position) => (StatusCode::ACCEPTED, Json(json!({ "granted": false, "position": position }))).into_response(),
    }
}

async fn slot_release(State(app): State<App>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Bytes) -> Response {
    let user = match worker_caller(&app, &headers, peer) {
        Ok(user) => user,
        Err(response) => return response,
    };
    let Some(job) = read::<SlotRequest>(&body).ok().and_then(|request| job_key(&request)) else {
        return problem(StatusCode::BAD_REQUEST, "bad_input", "Send {\"job_id\": ...}.");
    };
    Json(json!({ "released": app.slots.release(&(user, job)) })).into_response()
}

// ---- credits ----

fn refusal(refusal: Refusal) -> Response {
    let (status, body) = match refusal {
        Refusal::OutOfCredits { balance, needed } => (StatusCode::PAYMENT_REQUIRED, json!({ "code": "out_of_credits", "message": "Out of credits.", "balance": balance, "needed": needed })),
        Refusal::DailyCap { spent, cap } => (StatusCode::PAYMENT_REQUIRED, json!({ "code": "daily_cap", "message": "The daily limit of credits is used up.", "spent": spent, "cap": cap })),
    };
    (status, Json(body)).into_response()
}

fn database_error() -> Response {
    problem(StatusCode::INTERNAL_SERVER_ERROR, "unexpected", "The credits could not be read. Try again.")
}

/// `GET /api/credits`: the balance, what jobs hold, and the last 50 lines. Served here, not by the worker.
async fn credits(State(app): State<App>, headers: HeaderMap) -> Response {
    let Some(user) = current_user(&app, &headers) else { return not_signed_in() };
    let read = || -> rusqlite::Result<Value> {
        let history: Vec<Value> = app.db.credit_history(user.id, 50)?.iter().map(crate::credits::Entry::to_json).collect();
        Ok(json!({ "balance": app.db.credit_balance(user.id)?, "held": app.db.credit_held(user.id)?, "daily_cap": app.config.credits.daily_cap, "history": history }))
    };
    read().map_or_else(|_| database_error(), |body| Json(body).into_response())
}

#[derive(Deserialize)]
struct HoldRequest {
    job_id: Value,
    /// Credits.
    estimate: i64,
}

#[derive(Deserialize)]
struct ChargeRequest {
    job_id: Value,
    kind: String,
    cost_usd: f64,
    #[serde(default)]
    detail: Value,
}

fn job_text(value: &Value) -> Option<String> {
    job_key(&SlotRequest { job_id: value.clone() })
}

async fn credits_hold(State(app): State<App>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Bytes) -> Response {
    let user = match worker_caller(&app, &headers, peer) {
        Ok(user) => user,
        Err(response) => return response,
    };
    let Some((job, estimate)) = read::<HoldRequest>(&body).ok().and_then(|request| Some((job_text(&request.job_id)?, request.estimate))).filter(|(_, estimate)| *estimate >= 0) else {
        return problem(StatusCode::BAD_REQUEST, "bad_input", "Send {\"job_id\": ..., \"estimate\": credits}.");
    };
    match app.db.credit_hold(user, &job, estimate, app.config.credits.daily_cap, now()) {
        Ok(Ok(held)) => Json(json!({ "held": held })).into_response(),
        Ok(Err(why)) => refusal(why),
        Err(_) => database_error(),
    }
}

async fn credits_charge(State(app): State<App>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Bytes) -> Response {
    let user = match worker_caller(&app, &headers, peer) {
        Ok(user) => user,
        Err(response) => return response,
    };
    let Some((job, request)) = read::<ChargeRequest>(&body).ok().and_then(|request| Some((job_text(&request.job_id)?, request))).filter(|(_, request)| crate::credits::CHARGE_KINDS.contains(&request.kind.as_str()) && request.cost_usd.is_finite() && request.cost_usd >= 0.0) else {
        return problem(StatusCode::BAD_REQUEST, "bad_input", "Send {\"job_id\": ..., \"kind\": \"ai\"|\"speech\"|\"render\"|\"storage\", \"cost_usd\": n}.");
    };
    let credits = &app.config.credits;
    match app.db.credit_charge(user, &job, &request.kind, request.cost_usd, credits.margin, &request.detail, credits.daily_cap, now()) {
        Ok(charged) => match charged.stop {
            None => Json(json!({ "balance": charged.balance })).into_response(),
            Some(why) => refusal(why),
        },
        Err(_) => database_error(),
    }
}

async fn credits_release(State(app): State<App>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Bytes) -> Response {
    let user = match worker_caller(&app, &headers, peer) {
        Ok(user) => user,
        Err(response) => return response,
    };
    let Some(job) = read::<SlotRequest>(&body).ok().and_then(|request| job_key(&request)) else {
        return problem(StatusCode::BAD_REQUEST, "bad_input", "Send {\"job_id\": ...}.");
    };
    match app.db.credit_release(user, &job) {
        Ok(released) => Json(json!({ "released": released })).into_response(),
        Err(_) => database_error(),
    }
}
