//! Admin user management (Milestone 5.1). Account administration only:
//! nothing here reads or changes another user's career data, jobs, resumes
//! or applications. There is no public self-registration — accounts are
//! created here.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::{self, AdminUser, User},
    errors::app_error::AppError,
    state::AppState,
};

/// `GET /api/v1/admin/users`
pub async fn list_users(State(state): State<AppState>, _admin: AdminUser) -> Result<Json<Vec<User>>, AppError> {
    Ok(Json(auth::list_users(&state.db).await?))
}

#[derive(Debug, Deserialize)]
pub struct CreateUserRequest {
    pub email: String,
    pub display_name: Option<String>,
    /// Temporary password; the user must change it at first sign-in.
    pub password: String,
    /// admin | user (default user)
    pub role: Option<String>,
}

/// `POST /api/v1/admin/users` — new accounts start with an empty workspace.
pub async fn create_user(State(state): State<AppState>, admin: AdminUser, Json(req): Json<CreateUserRequest>) -> Result<(StatusCode, Json<User>), AppError> {
    let role = req.role.as_deref().unwrap_or("user");
    if role != "admin" && role != "user" {
        return Err(AppError::bad_request("role must be admin or user"));
    }
    let user = auth::create_user(&state.db, &req.email, req.display_name.as_deref(), &req.password, role, true).await?;
    tracing::info!(user = %user.id, by = %admin.0.id, role, "User account created");
    Ok((StatusCode::CREATED, Json(user)))
}

#[derive(Debug, Deserialize)]
pub struct UpdateUserRequest {
    /// Missing = unchanged; null = clear.
    #[serde(default, deserialize_with = "double_option")]
    pub display_name: Option<Option<String>>,
    pub email: Option<String>,
    pub role: Option<String>,
    pub enabled: Option<bool>,
}

/// Distinguish "absent" (outer None, via `default`) from `null`
/// (`Some(None)`) for `display_name`.
fn double_option<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

/// `PUT /api/v1/admin/users/{id}` — rename, change email/role, enable or
/// disable (disabling signs the user out everywhere; their data is kept).
/// The last enabled administrator cannot be demoted or disabled.
pub async fn update_user(
    State(state): State<AppState>,
    admin: AdminUser,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateUserRequest>,
) -> Result<Json<User>, AppError> {
    let user = auth::update_user(&state.db, id, req.display_name, req.email, req.role, req.enabled).await?;
    tracing::info!(user = %id, by = %admin.0.id, "User account updated");
    Ok(Json(user))
}

#[derive(Debug, Serialize)]
pub struct ResetLink {
    /// Shown once; give it to the user over a trusted channel.
    pub token: String,
    pub expires_at: DateTime<Utc>,
    pub note: &'static str,
}

/// `POST /api/v1/admin/users/{id}/reset` — single-use reset token (60 min).
/// The admin never learns or sets the new password.
pub async fn issue_reset(State(state): State<AppState>, admin: AdminUser, Path(id): Path<Uuid>) -> Result<(StatusCode, Json<ResetLink>), AppError> {
    let (token, expires_at) = auth::issue_reset(&state.db, id, admin.0.id).await?;
    tracing::info!(user = %id, by = %admin.0.id, "Password reset issued");
    Ok((
        StatusCode::CREATED,
        Json(ResetLink {
            token,
            expires_at,
            note: "Single use, expires in 60 minutes. Share it privately; it is not shown again.",
        }),
    ))
}

#[derive(Debug, Serialize)]
pub struct Revoked {
    pub revoked: u64,
}

/// `POST /api/v1/admin/users/{id}/revoke-sessions` — sign a user out
/// everywhere.
pub async fn revoke_sessions(State(state): State<AppState>, admin: AdminUser, Path(id): Path<Uuid>) -> Result<Json<Revoked>, AppError> {
    auth::get_user(&state.db, id).await?;
    let revoked = auth::revoke_all(&state.db, id, None).await?;
    tracing::info!(user = %id, by = %admin.0.id, revoked, "Sessions revoked by admin");
    Ok(Json(Revoked { revoked }))
}
