//! `GET /search/semantic` and `GET /system/vectors`.

use axum::{
    Json,
    extract::{Query, State},
};

use crate::{
    auth::CurrentUser,
    errors::app_error::AppError,
    state::AppState,
    vectors::{self, VectorStatus, search_api},
};

/// Natural-language search over your own jobs, contributions and projects.
pub async fn search(State(s): State<AppState>, user: CurrentUser, Query(q): Query<search_api::Query>) -> Result<Json<search_api::Results>, AppError> {
    search_api::run(&s.db, user.id, &q).await.map(Json).map_err(AppError::bad_request)
}

/// Vector and embedding availability (counts are your own records; no
/// endpoints or credentials).
pub async fn status(State(s): State<AppState>, user: CurrentUser) -> Json<VectorStatus> {
    Json(vectors::status(&s.db, Some(user.id)).await)
}
