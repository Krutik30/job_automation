use axum::{Json, extract::State, http::StatusCode};
use sqlx::Error as SqlxError;
use uuid::Uuid;

use crate::{
    auth::CurrentUser,
    errors::app_error::AppError,
    profile::{ProfileInput, UserProfile},
    state::AppState,
};

pub async fn get_profile(
    State(state): State<AppState>,
    user: CurrentUser,
) -> Result<Json<Option<UserProfile>>, AppError> {
    let profile =
        sqlx::query_as::<_, UserProfile>("SELECT * FROM user_profiles WHERE user_id = $1")
            .bind(user.id)
            .fetch_optional(&state.db)
            .await
            .map_err(AppError::internal)?;

    Ok(Json(profile))
}

pub async fn create_profile(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(input): Json<ProfileInput>,
) -> Result<(StatusCode, Json<UserProfile>), AppError> {
    input.validate().map_err(AppError::bad_request)?;

    let id = Uuid::new_v4();

    let result = sqlx::query_as::<_, UserProfile>(
        r#"
        INSERT INTO user_profiles (
            id, full_name, email, headline,
            professional_summary, phone, location,
            linkedin_url, github_url, portfolio_url, user_id
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
        RETURNING *
        "#,
    )
    .bind(id)
    .bind(input.full_name.trim())
    .bind(clean(input.email))
    .bind(clean(input.headline))
    .bind(clean(input.professional_summary))
    .bind(clean(input.phone))
    .bind(clean(input.location))
    .bind(clean(input.linkedin_url))
    .bind(clean(input.github_url))
    .bind(clean(input.portfolio_url))
    .bind(user.id)
    .fetch_one(&state.db)
    .await;

    match result {
        Ok(profile) => Ok((StatusCode::CREATED, Json(profile))),
        Err(error) if is_unique_violation(&error) => {
            Err(AppError::conflict("A profile already exists"))
        }
        Err(error) => Err(AppError::internal(error)),
    }
}

pub async fn update_profile(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(input): Json<ProfileInput>,
) -> Result<Json<UserProfile>, AppError> {
    input.validate().map_err(AppError::bad_request)?;

    let profile = sqlx::query_as::<_, UserProfile>(
        r#"
        UPDATE user_profiles
        SET
            full_name = $1,
            email = $2,
            headline = $3,
            professional_summary = $4,
            phone = $5,
            location = $6,
            linkedin_url = $7,
            github_url = $8,
            portfolio_url = $9,
            updated_at = NOW()
        WHERE user_id = $10
        RETURNING *
        "#,
    )
    .bind(input.full_name.trim())
    .bind(clean(input.email))
    .bind(clean(input.headline))
    .bind(clean(input.professional_summary))
    .bind(clean(input.phone))
    .bind(clean(input.location))
    .bind(clean(input.linkedin_url))
    .bind(clean(input.github_url))
    .bind(clean(input.portfolio_url))
    .bind(user.id)
    .fetch_optional(&state.db)
    .await
    .map_err(AppError::internal)?;

    profile
        .map(Json)
        .ok_or_else(|| AppError::not_found("No profile exists to update"))
}

fn clean(value: Option<String>) -> Option<String> {
    value.and_then(|v| {
        let trimmed = v.trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    })
}

fn is_unique_violation(error: &SqlxError) -> bool {
    matches!(
        error,
        SqlxError::Database(db_error)
            if db_error.code().as_deref() == Some("23505")
    )
}
