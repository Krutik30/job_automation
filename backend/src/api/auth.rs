//! Human authentication API (Milestone 5.1): setup, login, logout,
//! sessions, password change/reset and per-user account settings.
//!
//! Sessions live in an HttpOnly cookie; the CSRF token is returned in the
//! JSON body (login, `GET /auth/me`) and must be sent back as the
//! `X-CSRF-Token` header on every state-changing request. Nothing here is
//! stored in localStorage by the frontend. Passwords, tokens and cookies are
//! never logged.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use uuid::Uuid;

use crate::{
    auth::{self, CurrentUser, SessionInfo, User, UserSettings},
    errors::app_error::AppError,
    infrastructure::http::{self, ClientKey},
    state::AppState,
};

/// Login / reset attempts per client address and per account per window.
const ATTEMPTS_PER_CLIENT: u32 = 20;
const ATTEMPTS_PER_ACCOUNT: u32 = 8;
const ATTEMPT_WINDOW: Duration = Duration::from_secs(15 * 60);

fn user_agent(headers: &HeaderMap) -> Option<String> {
    headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).map(|v| v.chars().take(200).collect())
}

fn with_cookie(mut response: Response, cookie: String) -> Response {
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Brute-force protection: limits per client and per target account. Both
/// buckets count every attempt (successful ones included).
fn throttle(client: &str, scope: &str, account: &str) -> Result<(), AppError> {
    let account = account.trim().to_lowercase();
    if !http::allow(&format!("{scope}:client:{client}"), ATTEMPTS_PER_CLIENT, ATTEMPT_WINDOW)
        || !http::allow(&format!("{scope}:account:{account}"), ATTEMPTS_PER_ACCOUNT, ATTEMPT_WINDOW)
    {
        tracing::warn!(scope, "Authentication attempts rate limited");
        return Err(AppError::rate_limited("Too many attempts. Wait 15 minutes and try again."));
    }
    Ok(())
}

#[derive(Debug, Serialize)]
pub struct MeResponse {
    pub user: User,
    /// Send as `X-CSRF-Token` on POST/PUT/PATCH/DELETE. Keep in memory only.
    pub csrf_token: String,
    pub session_expires_at: Option<DateTime<Utc>>,
}

// ---------------------------------------------------------------------------
// Bootstrap
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct SetupStatus {
    /// True until the first administrator exists.
    pub needs_setup: bool,
    /// Whether SETUP_TOKEN is configured on this backend.
    pub setup_enabled: bool,
}

/// `GET /api/v1/auth/setup-status` (public)
pub async fn setup_status(State(state): State<AppState>) -> Result<Json<SetupStatus>, AppError> {
    Ok(Json(SetupStatus {
        needs_setup: auth::needs_setup(&state.db).await?,
        setup_enabled: std::env::var("SETUP_TOKEN").map(|t| t.trim().len() >= 32).unwrap_or(false),
    }))
}

#[derive(Debug, Deserialize)]
pub struct SetupRequest {
    pub setup_token: String,
    pub email: String,
    pub display_name: Option<String>,
    pub password: String,
}

/// `POST /api/v1/auth/setup` (public, one-time) — creates the first admin
/// with the backend's SETUP_TOKEN and assigns all existing data to it.
/// Signs the new admin in.
pub async fn setup(State(state): State<AppState>, ClientKey(client): ClientKey, headers: HeaderMap, Json(req): Json<SetupRequest>) -> Result<Response, AppError> {
    throttle(&client, "setup", "setup")?;
    let user = auth::setup(&state.db, &req.setup_token, &req.email, req.display_name.as_deref(), &req.password).await?;
    tracing::info!(user = %user.id, "First administrator created; existing data assigned to it");
    let session = auth::create_session(&state.db, user.id, user_agent(&headers).as_deref()).await?;
    let body = MeResponse { user, csrf_token: session.csrf.clone(), session_expires_at: Some(session.expires_at) };
    Ok(with_cookie(
        (StatusCode::CREATED, Json(body)).into_response(),
        auth::session_cookie(Some(&session.token), Some(session.expires_at)),
    ))
}

// ---------------------------------------------------------------------------
// Login / logout
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

/// `POST /api/v1/auth/login` (public). Same answer for an unknown email, a
/// wrong password and a disabled account.
pub async fn login(State(state): State<AppState>, ClientKey(client): ClientKey, headers: HeaderMap, Json(req): Json<LoginRequest>) -> Result<Response, AppError> {
    throttle(&client, "login", &req.email)?;
    let (user, session) = auth::login(&state.db, &req.email, &req.password, user_agent(&headers).as_deref()).await?;
    tracing::info!(user = %user.id, "User signed in");
    let body = MeResponse { user, csrf_token: session.csrf.clone(), session_expires_at: Some(session.expires_at) };
    Ok(with_cookie(Json(body).into_response(), auth::session_cookie(Some(&session.token), Some(session.expires_at))))
}

/// `POST /api/v1/auth/logout` — revokes this session and clears the cookie.
pub async fn logout(State(state): State<AppState>, user: CurrentUser) -> Result<Response, AppError> {
    auth::revoke_session(&state.db, user.session_id).await?;
    Ok(with_cookie(StatusCode::NO_CONTENT.into_response(), auth::session_cookie(None, None)))
}

#[derive(Debug, Serialize)]
pub struct RevokedResponse {
    pub revoked: u64,
}

/// `POST /api/v1/auth/logout-all` — revokes every session of the caller,
/// including this one.
pub async fn logout_all(State(state): State<AppState>, user: CurrentUser) -> Result<Response, AppError> {
    let revoked = auth::revoke_all(&state.db, user.id, None).await?;
    Ok(with_cookie(Json(RevokedResponse { revoked }).into_response(), auth::session_cookie(None, None)))
}

/// `GET /api/v1/auth/me` — the signed-in user and the CSRF token.
pub async fn me(State(state): State<AppState>, user: CurrentUser) -> Result<Response, AppError> {
    let account = auth::get_user(&state.db, user.id).await?;
    let mut response = Json(MeResponse { user: account, csrf_token: user.csrf.clone(), session_expires_at: None }).into_response();
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

// ---------------------------------------------------------------------------
// Password and sessions
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

/// `POST /api/v1/auth/password` — requires the current password; other
/// sessions are signed out.
pub async fn change_password(
    State(state): State<AppState>,
    ClientKey(client): ClientKey,
    user: CurrentUser,
    Json(req): Json<ChangePasswordRequest>,
) -> Result<StatusCode, AppError> {
    throttle(&client, "password", &user.id.to_string())?;
    auth::change_password(&state.db, &user, &req.current_password, &req.new_password).await?;
    tracing::info!(user = %user.id, "Password changed; other sessions revoked");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize)]
pub struct SessionView {
    #[serde(flatten)]
    pub session: SessionInfo,
    pub current: bool,
}

/// `GET /api/v1/auth/sessions` — the caller's active sessions.
pub async fn sessions(State(state): State<AppState>, user: CurrentUser) -> Result<Json<Vec<SessionView>>, AppError> {
    let list = auth::sessions(&state.db, user.id).await?;
    Ok(Json(
        list.into_iter()
            .map(|session| {
                let current = session.id == user.session_id;
                SessionView { session, current }
            })
            .collect(),
    ))
}

/// `DELETE /api/v1/auth/sessions/{id}` — sign out one of the caller's own
/// sessions (another user's session id → 404).
pub async fn revoke_session(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<StatusCode, AppError> {
    let owned = auth::sessions(&state.db, user.id).await?.iter().any(|s| s.id == id);
    if !owned {
        return Err(AppError::not_found("Session not found"));
    }
    auth::revoke_session(&state.db, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct ResetRequest {
    pub token: String,
    pub new_password: String,
}

/// `POST /api/v1/auth/reset` (public) — complete an admin-issued reset.
/// Tokens are single-use and expire after 60 minutes; all sessions of the
/// account are revoked.
pub async fn complete_reset(State(state): State<AppState>, ClientKey(client): ClientKey, Json(req): Json<ResetRequest>) -> Result<StatusCode, AppError> {
    // Keyed by a prefix of the token's hash, never the token itself.
    let key = auth::sha256_hex(req.token.trim());
    throttle(&client, "reset", &key[..16])?;
    auth::complete_reset(&state.db, req.token.trim(), &req.new_password).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Account settings (per user)
// ---------------------------------------------------------------------------

/// `GET /api/v1/account/settings`
pub async fn get_settings(State(state): State<AppState>, user: CurrentUser) -> Result<Json<UserSettings>, AppError> {
    Ok(Json(auth::user_settings(&state.db, user.id).await?))
}

#[derive(Debug, Deserialize)]
pub struct SettingsRequest {
    /// true / false, or null to follow the instance default.
    pub auto_prepare_on_interest: Option<bool>,
}

/// `PUT /api/v1/account/settings`
pub async fn update_settings(State(state): State<AppState>, user: CurrentUser, Json(req): Json<SettingsRequest>) -> Result<Json<UserSettings>, AppError> {
    Ok(Json(auth::set_auto_prepare(&state.db, user.id, req.auto_prepare_on_interest).await?))
}
