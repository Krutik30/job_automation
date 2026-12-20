//! HTTP API for the Career Library (`/api/v1/library/*`). Every handler is
//! scoped to the signed-in user; assets of other users answer 404.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    ai::{self, CallContext},
    auth::CurrentUser,
    errors::app_error::AppError,
    jobs::ollama,
    library::{self, Contribution, ContributionUpdate, Library, LibraryError, NewContribution, Tag, TagInput, Track, TrackInput, Variant, VariantInput},
    state::AppState,
};

fn err(e: LibraryError) -> AppError {
    match e {
        LibraryError::NotFound(m) => AppError::not_found(m),
        LibraryError::Invalid(m) => AppError::bad_request(m),
        LibraryError::Conflict(m) => AppError::conflict(m),
        LibraryError::Ai(e) => AppError::upstream(e.message()),
        LibraryError::Db(e) => AppError::internal(e),
    }
}

type ApiResult<T> = Result<Json<T>, AppError>;

/// `GET /library` — assets, contributions, tracks, tags, links and variants.
pub async fn get_library(State(s): State<AppState>, user: CurrentUser) -> ApiResult<Library> {
    library::load(&s.db, user.id).await.map(Json).map_err(err)
}

pub async fn create_contribution(State(s): State<AppState>, user: CurrentUser, Json(b): Json<NewContribution>) -> Result<(StatusCode, Json<Contribution>), AppError> {
    let c = library::create_contribution(&s.db, user.id, b).await.map_err(err)?;
    Ok((StatusCode::CREATED, Json(c)))
}

pub async fn update_contribution(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(b): Json<ContributionUpdate>) -> ApiResult<Contribution> {
    library::update_contribution(&s.db, user.id, id, b).await.map(Json).map_err(err)
}

pub async fn delete_contribution(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<StatusCode, AppError> {
    library::delete_contribution(&s.db, user.id, id).await.map_err(err)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn create_track(State(s): State<AppState>, user: CurrentUser, Json(b): Json<TrackInput>) -> Result<(StatusCode, Json<Track>), AppError> {
    let t = library::create_track(&s.db, user.id, b).await.map_err(err)?;
    Ok((StatusCode::CREATED, Json(t)))
}

pub async fn update_track(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(b): Json<TrackInput>) -> ApiResult<Track> {
    library::update_track(&s.db, user.id, id, b).await.map(Json).map_err(err)
}

pub async fn delete_track(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<StatusCode, AppError> {
    library::delete_track(&s.db, user.id, id).await.map_err(err)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct ItemBody {
    pub relevance: Option<String>,
}

/// `PUT /library/tracks/{id}/items/{asset_type}/{asset_id}` `{relevance?}` (JSON body required, may be `{}`)
pub async fn set_track_item(
    State(s): State<AppState>,
    user: CurrentUser,
    Path((id, asset_type, asset)): Path<(Uuid, String, Uuid)>,
    Json(body): Json<ItemBody>,
) -> Result<StatusCode, AppError> {
    let relevance = body.relevance;
    library::set_track_item(&s.db, user.id, id, &asset_type, asset, relevance.as_deref()).await.map_err(err)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove_track_item(State(s): State<AppState>, user: CurrentUser, Path((id, asset_type, asset)): Path<(Uuid, String, Uuid)>) -> Result<StatusCode, AppError> {
    library::remove_track_item(&s.db, user.id, id, &asset_type, asset).await.map_err(err)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /library/tags` — returns the existing tag when the same category and
/// name (case-insensitive) already exist.
pub async fn create_tag(State(s): State<AppState>, user: CurrentUser, Json(b): Json<TagInput>) -> ApiResult<Tag> {
    library::create_tag(&s.db, user.id, b).await.map(Json).map_err(err)
}

pub async fn update_tag(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(b): Json<TagInput>) -> ApiResult<Tag> {
    library::update_tag(&s.db, user.id, id, b).await.map(Json).map_err(err)
}

pub async fn delete_tag(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<StatusCode, AppError> {
    library::delete_tag(&s.db, user.id, id).await.map_err(err)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn link_tag(State(s): State<AppState>, user: CurrentUser, Path((id, asset_type, asset)): Path<(Uuid, String, Uuid)>) -> Result<StatusCode, AppError> {
    library::link_tag(&s.db, user.id, id, &asset_type, asset).await.map_err(err)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn unlink_tag(State(s): State<AppState>, user: CurrentUser, Path((id, asset_type, asset)): Path<(Uuid, String, Uuid)>) -> Result<StatusCode, AppError> {
    library::unlink_tag(&s.db, user.id, id, &asset_type, asset).await.map_err(err)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn link_evidence(State(s): State<AppState>, user: CurrentUser, Path((id, asset_type, asset)): Path<(Uuid, String, Uuid)>) -> Result<StatusCode, AppError> {
    library::link_evidence(&s.db, user.id, id, &asset_type, asset).await.map_err(err)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn unlink_evidence(State(s): State<AppState>, user: CurrentUser, Path((id, asset_type, asset)): Path<(Uuid, String, Uuid)>) -> Result<StatusCode, AppError> {
    library::unlink_evidence(&s.db, user.id, id, &asset_type, asset).await.map_err(err)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn create_variant(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(b): Json<VariantInput>) -> Result<(StatusCode, Json<Variant>), AppError> {
    let v = library::create_variant(&s.db, user.id, id, b).await.map_err(err)?;
    Ok((StatusCode::CREATED, Json(v)))
}

/// `POST /library/contributions/{id}/variants/draft` `{angle, track_id?}` —
/// AI draft through the gateway (purpose `resume`: the user's route,
/// consent and budget apply). Always saved as a draft.
pub async fn draft_variant(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(b): Json<VariantInput>) -> Result<(StatusCode, Json<Variant>), AppError> {
    let cfg = ollama::config().ok_or_else(|| {
        AppError::bad_request(crate::config::deployment::ai_missing_message(
            "AI is not configured on this backend. Write the wording yourself instead.",
        ))
    })?;
    let call = CallContext { purpose: "resume", priority: 5, job_id: None, user_id: Some(user.id) };
    let v = ai::with_context(call, library::draft_variant(&s.db, &cfg, user.id, id, b)).await.map_err(err)?;
    Ok((StatusCode::CREATED, Json(v)))
}

pub async fn update_variant(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(b): Json<VariantInput>) -> ApiResult<Variant> {
    library::update_variant(&s.db, user.id, id, b).await.map(Json).map_err(err)
}

pub async fn approve_variant(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> ApiResult<Variant> {
    library::decide_variant(&s.db, user.id, id, true).await.map(Json).map_err(err)
}

pub async fn reject_variant(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> ApiResult<Variant> {
    library::decide_variant(&s.db, user.id, id, false).await.map(Json).map_err(err)
}

pub async fn delete_variant(State(s): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> Result<StatusCode, AppError> {
    library::delete_variant(&s.db, user.id, id).await.map_err(err)?;
    Ok(StatusCode::NO_CONTENT)
}
