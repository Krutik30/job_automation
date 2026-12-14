//! Multi-user authentication (Milestone 5.1).
//!
//! - Passwords: Argon2id (argon2 crate defaults), PHC strings; never returned.
//! - Sessions: random 256-bit token in an HttpOnly cookie; only its SHA-256
//!   is stored. Idle expiry (SESSION_TTL_HOURS, sliding) and absolute expiry
//!   (SESSION_MAX_DAYS). Logout, logout-everywhere, admin revoke.
//! - CSRF: synchronizer token per session, required as `X-CSRF-Token` on
//!   every state-changing request (delivered by login and `GET /auth/me`,
//!   kept in memory by the frontend, never in localStorage).
//! - Password reset: admin-issued, single-use, 60-minute links (hash only).
//! - Bootstrap: `POST /auth/setup` with SETUP_TOKEN creates the first admin
//!   while no user exists, and assigns all pre-existing data to it.
//! - Roles: `admin` (accounts, configuration, workers) and `user`. Admin does
//!   not grant access to other users' workspaces: every data query filters
//!   by the caller's own id.

use argon2::{
    Argon2, PasswordHasher, PasswordVerifier,
    password_hash::{PasswordHash, SaltString},
};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use axum::extract::FromRequestParts as _;

use crate::errors::app_error::AppError;

pub const COOKIE: &str = "jsos_session";
const MIN_PASSWORD: usize = 12;
const MAX_PASSWORD: usize = 256;
const RESET_MINUTES: i64 = 60;

fn setting(key: &str) -> Option<String> {
    crate::config::settings::get(key)
}

fn production() -> bool {
    setting("APP_ENV").is_some_and(|e| e.eq_ignore_ascii_case("production"))
}

pub fn ttl() -> ChronoDuration {
    ChronoDuration::hours(setting("SESSION_TTL_HOURS").and_then(|v| v.parse().ok()).unwrap_or(168i64).clamp(1, 24 * 30))
}

pub fn max_age() -> ChronoDuration {
    ChronoDuration::days(setting("SESSION_MAX_DAYS").and_then(|v| v.parse().ok()).unwrap_or(30i64).clamp(1, 365))
}

/// 256 bits from two v4 UUIDs (OS CSPRNG), hex encoded.
pub fn random_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

pub fn sha256_hex(value: &str) -> String {
    let digest = Sha256::digest(value.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------------------
// Passwords
// ---------------------------------------------------------------------------

pub fn check_password_policy(password: &str) -> Result<(), AppError> {
    let n = password.chars().count();
    if n < MIN_PASSWORD {
        return Err(AppError::bad_request(format!("Passwords need at least {MIN_PASSWORD} characters")));
    }
    if n > MAX_PASSWORD {
        return Err(AppError::bad_request("Password is too long"));
    }
    Ok(())
}

pub fn hash_password(password: &str) -> Result<String, AppError> {
    let salt = SaltString::encode_b64(Uuid::new_v4().as_bytes()).map_err(|e| AppError::internal(e.to_string()))?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| AppError::internal(e.to_string()))
}

pub fn verify_password(password: &str, phc: &str) -> bool {
    PasswordHash::new(phc).is_ok_and(|parsed| Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok())
}

/// A valid hash to compare against when the email does not exist, so
/// response time does not reveal which accounts exist.
fn dummy_hash() -> &'static str {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| hash_password("timing-equalizer-not-a-password").unwrap_or_default())
}

// ---------------------------------------------------------------------------
// Users
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct User {
    pub id: Uuid,
    pub email: String,
    pub display_name: Option<String>,
    pub role: String,
    pub enabled: bool,
    pub must_change_password: bool,
    pub last_login_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

const USER_COLUMNS: &str = "id, email, display_name, role, enabled, must_change_password, last_login_at, created_at, updated_at";

/// The authenticated caller (set by the session middleware).
#[derive(Debug, Clone)]
pub struct CurrentUser {
    pub id: Uuid,
    pub email: String,
    pub role: String,
    pub session_id: Uuid,
    pub csrf: String,
    /// Temporary password: only account endpoints until changed (A-05).
    pub must_change_password: bool,
}

impl CurrentUser {
    pub fn is_admin(&self) -> bool {
        self.role == "admin"
    }
}

pub fn normalize_email(email: &str) -> Result<String, AppError> {
    let e = email.trim().to_lowercase();
    let valid = e.len() <= 255 && e.chars().all(|c| !c.is_whitespace() && !c.is_control()) && e.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.'));
    if valid { Ok(e) } else { Err(AppError::bad_request("Enter a valid email address")) }
}

fn db(e: sqlx::Error) -> AppError {
    AppError::internal(e)
}

fn unique_violation(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(d) if d.code().as_deref() == Some("23505"))
}

pub async fn get_user(pool: &PgPool, id: Uuid) -> Result<User, AppError> {
    sqlx::query_as::<_, User>(&format!("SELECT {USER_COLUMNS} FROM users WHERE id = $1"))
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(db)?
        .ok_or_else(|| AppError::not_found("User not found"))
}

pub async fn list_users(pool: &PgPool) -> Result<Vec<User>, AppError> {
    sqlx::query_as::<_, User>(&format!("SELECT {USER_COLUMNS} FROM users ORDER BY created_at"))
        .fetch_all(pool)
        .await
        .map_err(db)
}

pub async fn create_user(pool: &PgPool, email: &str, display_name: Option<&str>, password: &str, role: &str, must_change: bool) -> Result<User, AppError> {
    let email = normalize_email(email)?;
    check_password_policy(password)?;
    if role != "admin" && role != "user" {
        return Err(AppError::bad_request("Role must be admin or user"));
    }
    let hash = hash_password(password)?;
    let name = display_name.map(str::trim).filter(|n| !n.is_empty()).map(|n| n.chars().take(150).collect::<String>());
    match sqlx::query_as::<_, User>(&format!(
        "INSERT INTO users (email, display_name, password_hash, role, must_change_password)
         VALUES ($1, $2, $3, $4, $5) RETURNING {USER_COLUMNS}"
    ))
    .bind(&email)
    .bind(name)
    .bind(hash)
    .bind(role)
    .bind(must_change)
    .fetch_one(pool)
    .await
    {
        Ok(u) => Ok(u),
        Err(e) if unique_violation(&e) => Err(AppError::conflict("An account with this email already exists")),
        Err(e) => Err(db(e)),
    }
}

/// Admin edits. Refuses to remove/disable the last enabled admin.
pub async fn update_user(
    pool: &PgPool,
    id: Uuid,
    display_name: Option<Option<String>>,
    email: Option<String>,
    role: Option<String>,
    enabled: Option<bool>,
) -> Result<User, AppError> {
    let current = get_user(pool, id).await?;
    if let Some(r) = &role
        && r != "admin"
        && r != "user"
    {
        return Err(AppError::bad_request("Role must be admin or user"));
    }
    let demoting = current.role == "admin" && (role.as_deref() == Some("user") || enabled == Some(false));
    if demoting {
        let admins = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM users WHERE role = 'admin' AND enabled AND id <> $1")
            .bind(id)
            .fetch_one(pool)
            .await
            .map_err(db)?;
        if admins == 0 {
            return Err(AppError::conflict("This is the last enabled administrator"));
        }
    }
    let email = email.map(|e| normalize_email(&e)).transpose()?;
    let name = display_name.map(|n| n.map(|v| v.trim().chars().take(150).collect::<String>()).filter(|v| !v.is_empty()));
    let result = sqlx::query_as::<_, User>(&format!(
        "UPDATE users SET
            email = COALESCE($2, email),
            display_name = CASE WHEN $3 THEN $4::text ELSE display_name END,
            role = COALESCE($5, role),
            enabled = COALESCE($6, enabled),
            updated_at = NOW()
         WHERE id = $1 RETURNING {USER_COLUMNS}"
    ))
    .bind(id)
    .bind(email)
    .bind(name.is_some())
    .bind(name.flatten())
    .bind(role)
    .bind(enabled)
    .fetch_one(pool)
    .await;
    let user = match result {
        Ok(u) => u,
        Err(e) if unique_violation(&e) => return Err(AppError::conflict("An account with this email already exists")),
        Err(e) => return Err(db(e)),
    };
    if enabled == Some(false) {
        revoke_all(pool, id, None).await?;
    }
    Ok(user)
}

// ---------------------------------------------------------------------------
// Sessions
// ---------------------------------------------------------------------------

pub struct NewSession {
    pub token: String,
    pub csrf: String,
    pub expires_at: DateTime<Utc>,
}

pub async fn login(pool: &PgPool, email: &str, password: &str, user_agent: Option<&str>) -> Result<(User, NewSession), AppError> {
    let email = email.trim().to_lowercase();
    let row = sqlx::query_as::<_, (Uuid, String, bool)>("SELECT id, password_hash, enabled FROM users WHERE LOWER(email) = $1")
        .bind(&email)
        .fetch_optional(pool)
        .await
        .map_err(db)?;
    let generic = || AppError::unauthorized("Email or password is incorrect");
    let Some((id, hash, enabled)) = row else {
        let _ = verify_password(password, dummy_hash());
        return Err(generic());
    };
    if !verify_password(password, &hash) || !enabled {
        return Err(generic());
    }
    let session = create_session(pool, id, user_agent).await?;
    sqlx::query("UPDATE users SET last_login_at = NOW() WHERE id = $1").bind(id).execute(pool).await.map_err(db)?;
    Ok((get_user(pool, id).await?, session))
}

pub async fn create_session(pool: &PgPool, user_id: Uuid, user_agent: Option<&str>) -> Result<NewSession, AppError> {
    let token = random_token();
    let csrf = random_token();
    let expires_at = Utc::now() + ttl();
    sqlx::query("INSERT INTO user_sessions (user_id, token_hash, csrf_token, expires_at, user_agent) VALUES ($1, $2, $3, $4, $5)")
        .bind(user_id)
        .bind(sha256_hex(&token))
        .bind(&csrf)
        .bind(expires_at)
        .bind(user_agent.map(|u| u.chars().take(200).collect::<String>()))
        .execute(pool)
        .await
        .map_err(db)?;
    Ok(NewSession { token, csrf, expires_at })
}

/// Resolve a session cookie. Disabled users, revoked or expired sessions
/// resolve to None. Sliding expiry, bounded by the absolute lifetime.
pub async fn resolve(pool: &PgPool, token: &str) -> Result<Option<CurrentUser>, sqlx::Error> {
    let row = sqlx::query_as::<_, (Uuid, Uuid, String, String, String, DateTime<Utc>, DateTime<Utc>, DateTime<Utc>, bool)>(
        "SELECT s.id, u.id, u.email, u.role, s.csrf_token, s.expires_at, s.created_at, s.last_seen_at, u.must_change_password
         FROM user_sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = $1 AND s.revoked_at IS NULL AND s.expires_at > NOW() AND u.enabled",
    )
    .bind(sha256_hex(token))
    .fetch_optional(pool)
    .await?;
    let Some((session_id, user_id, email, role, csrf, expires_at, created_at, last_seen_at, must_change_password)) = row else {
        return Ok(None);
    };
    let now = Utc::now();
    if expires_at - now < ttl() / 2 {
        let renewed = (now + ttl()).min(created_at + max_age());
        sqlx::query("UPDATE user_sessions SET expires_at = $2, last_seen_at = NOW() WHERE id = $1")
            .bind(session_id)
            .bind(renewed)
            .execute(pool)
            .await?;
    } else if now - last_seen_at > ChronoDuration::minutes(5) {
        // Keep "last active" accurate without a write per request (A-10).
        sqlx::query("UPDATE user_sessions SET last_seen_at = NOW() WHERE id = $1").bind(session_id).execute(pool).await?;
    }
    Ok(Some(CurrentUser { id: user_id, email, role, session_id, csrf, must_change_password }))
}

pub async fn revoke_session(pool: &PgPool, session_id: Uuid) -> Result<(), AppError> {
    sqlx::query("UPDATE user_sessions SET revoked_at = NOW() WHERE id = $1 AND revoked_at IS NULL")
        .bind(session_id)
        .execute(pool)
        .await
        .map_err(db)?;
    Ok(())
}

/// Revoke every session of a user, optionally keeping one (the caller's).
pub async fn revoke_all(pool: &PgPool, user_id: Uuid, keep: Option<Uuid>) -> Result<u64, AppError> {
    Ok(sqlx::query("UPDATE user_sessions SET revoked_at = NOW() WHERE user_id = $1 AND revoked_at IS NULL AND ($2::uuid IS NULL OR id <> $2)")
        .bind(user_id)
        .bind(keep)
        .execute(pool)
        .await
        .map_err(db)?
        .rows_affected())
}

#[derive(Debug, Serialize, FromRow)]
pub struct SessionInfo {
    pub id: Uuid,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub user_agent: Option<String>,
}

pub async fn sessions(pool: &PgPool, user_id: Uuid) -> Result<Vec<SessionInfo>, AppError> {
    sqlx::query_as::<_, SessionInfo>(
        "SELECT id, created_at, last_seen_at, expires_at, user_agent FROM user_sessions
         WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > NOW() ORDER BY last_seen_at DESC",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map_err(db)
}

/// `Set-Cookie` value for a session (or for clearing it with `None`).
pub fn session_cookie(token: Option<&str>, expires_at: Option<DateTime<Utc>>) -> String {
    let same_site = match setting("SESSION_COOKIE_SAMESITE").map(|v| v.to_ascii_lowercase()).as_deref() {
        Some("strict") => "Strict",
        Some("none") => "None",
        _ => "Lax",
    };
    // SameSite=None requires Secure; production defaults to Secure.
    let secure = same_site == "None" || setting("SESSION_COOKIE_SECURE").map(|v| v == "true").unwrap_or_else(production);
    let mut cookie = match token {
        Some(t) => format!("{COOKIE}={t}; Path=/; HttpOnly; SameSite={same_site}"),
        None => format!("{COOKIE}=; Path=/; HttpOnly; SameSite={same_site}; Max-Age=0"),
    };
    // The browser may keep the cookie up to the absolute lifetime; the
    // server enforces idle and absolute expiry on every request.
    if token.is_some() && expires_at.is_some() {
        cookie.push_str(&format!("; Max-Age={}", max_age().num_seconds()));
    }
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
}

// ---------------------------------------------------------------------------
// Passwords: change and reset
// ---------------------------------------------------------------------------

pub async fn change_password(pool: &PgPool, user: &CurrentUser, current: &str, new: &str) -> Result<(), AppError> {
    check_password_policy(new)?;
    let hash = sqlx::query_scalar::<_, String>("SELECT password_hash FROM users WHERE id = $1")
        .bind(user.id)
        .fetch_one(pool)
        .await
        .map_err(db)?;
    if !verify_password(current, &hash) {
        return Err(AppError::bad_request("The current password is incorrect"));
    }
    set_password(pool, user.id, new).await?;
    // Other devices must sign in again.
    revoke_all(pool, user.id, Some(user.session_id)).await?;
    Ok(())
}

async fn set_password(pool: &PgPool, user_id: Uuid, password: &str) -> Result<(), AppError> {
    let hash = hash_password(password)?;
    sqlx::query("UPDATE users SET password_hash = $2, must_change_password = FALSE, password_changed_at = NOW(), updated_at = NOW() WHERE id = $1")
        .bind(user_id)
        .bind(hash)
        .execute(pool)
        .await
        .map_err(db)?;
    Ok(())
}

/// Admin issues a reset link. Returns the token once (it is not stored).
pub async fn issue_reset(pool: &PgPool, user_id: Uuid, by: Uuid) -> Result<(String, DateTime<Utc>), AppError> {
    get_user(pool, user_id).await?;
    let token = random_token();
    let expires_at = Utc::now() + ChronoDuration::minutes(RESET_MINUTES);
    // Older unused links stop working.
    sqlx::query("UPDATE password_reset_tokens SET used_at = NOW() WHERE user_id = $1 AND used_at IS NULL")
        .bind(user_id)
        .execute(pool)
        .await
        .map_err(db)?;
    sqlx::query("INSERT INTO password_reset_tokens (user_id, token_hash, created_by, expires_at) VALUES ($1, $2, $3, $4)")
        .bind(user_id)
        .bind(sha256_hex(&token))
        .bind(by)
        .bind(expires_at)
        .execute(pool)
        .await
        .map_err(db)?;
    Ok((token, expires_at))
}

/// Complete a reset: single use, unexpired; revokes all sessions.
pub async fn complete_reset(pool: &PgPool, token: &str, password: &str) -> Result<(), AppError> {
    check_password_policy(password)?;
    let user_id = sqlx::query_scalar::<_, Uuid>(
        "UPDATE password_reset_tokens SET used_at = NOW()
         WHERE token_hash = $1 AND used_at IS NULL AND expires_at > NOW()
         RETURNING user_id",
    )
    .bind(sha256_hex(token.trim()))
    .fetch_optional(pool)
    .await
    .map_err(db)?
    .ok_or_else(|| AppError::bad_request("This reset link is invalid, expired or already used"))?;
    set_password(pool, user_id, password).await?;
    revoke_all(pool, user_id, None).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Bootstrap
// ---------------------------------------------------------------------------

pub async fn needs_setup(pool: &PgPool) -> Result<bool, AppError> {
    Ok(!sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM users)").fetch_one(pool).await.map_err(db)?)
}

/// Tables whose rows are owned directly (user_id). Existing (pre-5.1) rows
/// have user_id NULL and are assigned to the first administrator.
pub const OWNED_TABLES: &[&str] = &[
    "user_profiles",
    "jobs",
    "job_source_links",
    "job_search_preferences",
    "job_search_runs",
    "job_search_profiles",
    "resume_imports",
    "resume_versions",
    "applications",
    "ai_tasks",
];

/// One-time setup: requires SETUP_TOKEN (32+ chars) and no existing user.
/// Creates the admin and assigns every unowned row to it, in one
/// transaction (nothing is deleted or overwritten).
pub async fn setup(pool: &PgPool, setup_token: &str, email: &str, display_name: Option<&str>, password: &str) -> Result<User, AppError> {
    let expected = setting("SETUP_TOKEN").filter(|t| t.len() >= 32).ok_or_else(|| {
        AppError::conflict("Setup is not enabled: set SETUP_TOKEN (32+ characters) in the backend environment and restart")
    })?;
    if !crate::ai::ct_eq(setup_token.trim(), &expected) {
        return Err(AppError::unauthorized("Invalid setup token"));
    }
    let email = normalize_email(email)?;
    check_password_policy(password)?;
    let hash = hash_password(password)?;
    let mut tx = pool.begin().await.map_err(db)?;
    // Serialize concurrent setup attempts.
    sqlx::query("LOCK TABLE users IN EXCLUSIVE MODE").execute(&mut *tx).await.map_err(db)?;
    if sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM users)").fetch_one(&mut *tx).await.map_err(db)? {
        return Err(AppError::conflict("Setup has already been completed"));
    }
    let user = sqlx::query_as::<_, User>(&format!(
        "INSERT INTO users (email, display_name, password_hash, role) VALUES ($1, $2, $3, 'admin') RETURNING {USER_COLUMNS}"
    ))
    .bind(&email)
    .bind(display_name.map(str::trim).filter(|n| !n.is_empty()))
    .bind(hash)
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?;
    for table in OWNED_TABLES {
        // Table names are compile-time constants.
        sqlx::query(&format!("UPDATE {table} SET user_id = $1 WHERE user_id IS NULL"))
            .bind(user.id)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
    }
    tx.commit().await.map_err(db)?;
    tracing::info!(admin = %user.id, "Initial administrator created; existing data assigned to it");
    Ok(user)
}

// ---------------------------------------------------------------------------
// Per-user preferences
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct UserSettings {
    /// Explicit choice (None = instance default).
    pub auto_prepare_on_interest: Option<bool>,
    /// Instance default (AUTO_PREPARE_ON_INTEREST).
    pub auto_prepare_default: bool,
}

pub async fn user_settings(pool: &PgPool, user_id: Uuid) -> Result<UserSettings, AppError> {
    let explicit = sqlx::query_scalar::<_, Option<bool>>("SELECT auto_prepare_on_interest FROM user_settings WHERE user_id = $1")
        .bind(user_id)
        .fetch_optional(pool)
        .await
        .map_err(db)?
        .flatten();
    Ok(UserSettings {
        auto_prepare_on_interest: explicit,
        auto_prepare_default: crate::config::settings::get_bool("AUTO_PREPARE_ON_INTEREST", true),
    })
}

pub async fn set_auto_prepare(pool: &PgPool, user_id: Uuid, value: Option<bool>) -> Result<UserSettings, AppError> {
    sqlx::query(
        "INSERT INTO user_settings (user_id, auto_prepare_on_interest) VALUES ($1, $2)
         ON CONFLICT (user_id) DO UPDATE SET auto_prepare_on_interest = EXCLUDED.auto_prepare_on_interest, updated_at = NOW()",
    )
    .bind(user_id)
    .bind(value)
    .execute(pool)
    .await
    .map_err(db)?;
    user_settings(pool, user_id).await
}

/// Effective "prepare on Interested" for a user.
pub async fn auto_prepare_for(pool: &PgPool, user_id: Uuid) -> bool {
    user_settings(pool, user_id)
        .await
        .map(|s| s.auto_prepare_on_interest.unwrap_or(s.auto_prepare_default))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_hash_and_verify() {
        let hash = hash_password("correct horse battery").unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(verify_password("correct horse battery", &hash));
        assert!(!verify_password("wrong password!!", &hash));
        assert!(!verify_password("anything", "not-a-hash"));
    }

    #[test]
    fn tokens_are_random_and_hashed() {
        let (a, b) = (random_token(), random_token());
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
        assert_eq!(sha256_hex("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn policy_and_email_validation() {
        assert!(check_password_policy("short").is_err());
        assert!(check_password_policy("long enough pw").is_ok());
        assert_eq!(normalize_email(" Asha@Example.COM ").ok().as_deref(), Some("asha@example.com"));
        assert!(normalize_email("not an email").is_err());
    }

    #[test]
    fn cookie_attributes() {
        let c = session_cookie(Some("tok"), Some(Utc::now() + ttl()));
        assert!(c.contains("HttpOnly") && c.contains("SameSite=") && c.contains("Path=/"));
        assert!(session_cookie(None, None).contains("Max-Age=0"));
    }
}

/// Handlers take `CurrentUser` to get the authenticated caller (set by the
/// session middleware). Missing = 401, so a route can never run anonymously
/// by accident.
impl<S: Send + Sync> axum::extract::FromRequestParts<S> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut axum::http::request::Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<CurrentUser>()
            .cloned()
            .ok_or_else(|| AppError::unauthorized("Please sign in"))
    }
}

/// Admin-only handlers take `AdminUser`.
pub struct AdminUser(pub CurrentUser);

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for AdminUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut axum::http::request::Parts, state: &S) -> Result<Self, Self::Rejection> {
        let user = CurrentUser::from_request_parts(parts, state).await?;
        if user.is_admin() { Ok(AdminUser(user)) } else { Err(AppError::forbidden("Administrator access required")) }
    }
}
