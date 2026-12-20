
use axum::{
    Json,
    extract::{Path, State},
};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{auth::CurrentUser, errors::app_error::AppError, state::AppState};

/// The caller's own career profile: every career query is scoped to it.
async fn get_profile_id(pool: &PgPool, user: Uuid) -> Result<Uuid, AppError> {
    sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM user_profiles WHERE user_id = $1",
    )
    .bind(user)
    .fetch_optional(pool)
    .await
    .map_err(AppError::internal)?
    .ok_or_else(|| AppError::not_found("Create your profile before adding career data"))
}

fn validate_input(
    input: &mut Value,
    allowed: &[&str],
    required: &[&str],
    table: &str,
) -> Result<String, AppError> {
    let object = input
        .as_object_mut()
        .ok_or_else(|| AppError::bad_request("Request body must be a JSON object"))?;

    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(AppError::bad_request(format!(
                "Unknown field: {key}"
            )));
        }
    }

    for field in required {
        let valid = object
            .get(*field)
            .and_then(Value::as_str)
            .is_some_and(|value| !value.trim().is_empty());

        if !valid {
            return Err(AppError::bad_request(format!(
                "{field} is required"
            )));
        }
    }

    // Preserve database defaults when optional fields are omitted.
    match table {
        "work_experiences" => {
            object
                .entry("achievements")
                .or_insert_with(|| Value::Array(vec![]));
            object
                .entry("is_current")
                .or_insert(Value::Bool(false));
            object
                .entry("display_order")
                .or_insert(Value::from(0));
        }
        "projects" => {
            object
                .entry("technologies")
                .or_insert_with(|| Value::Array(vec![]));
            object
                .entry("display_order")
                .or_insert(Value::from(0));
        }
        "skills" => {
            object
                .entry("display_order")
                .or_insert(Value::from(0));
        }
        _ => {}
    }

    serde_json::to_string(input).map_err(AppError::internal)
}

async fn list_records(
    pool: &PgPool,
    user: Uuid,
    table: &str,
    order_by: &str,
) -> Result<Vec<Value>, AppError> {
    let profile_id = get_profile_id(pool, user).await?;

    let sql = format!(
        "SELECT to_jsonb(t)::text FROM {table} t
         WHERE t.profile_id = $1
         ORDER BY t.{order_by}"
    );

    let rows = sqlx::query_scalar::<_, String>(&sql)
        .bind(profile_id)
        .fetch_all(pool)
        .await
        .map_err(AppError::internal)?;

    rows.into_iter()
        .map(|row| serde_json::from_str(&row).map_err(AppError::internal))
        .collect()
}

async fn create_record(
    pool: &PgPool,
    user: Uuid,
    table: &str,
    columns: &[&str],
    required: &[&str],
    mut input: Value,
) -> Result<Value, AppError> {
    let profile_id = get_profile_id(pool, user).await?;
    let json = validate_input(&mut input, columns, required, table)?;

    let column_list = columns.join(", ");
    let select_list = columns
        .iter()
        .map(|column| format!("r.{column}"))
        .collect::<Vec<_>>()
        .join(", ");

    let sql = format!(
        "INSERT INTO {table} (profile_id, {column_list})
         SELECT $1, {select_list}
         FROM jsonb_populate_record(NULL::{table}, $2::jsonb) AS r
         RETURNING to_jsonb({table})::text"
    );

    let row = sqlx::query_scalar::<_, String>(&sql)
        .bind(profile_id)
        .bind(json)
        .fetch_one(pool)
        .await
        .map_err(AppError::internal)?;

    serde_json::from_str(&row).map_err(AppError::internal)
}

async fn update_record(
    pool: &PgPool,
    user: Uuid,
    table: &str,
    columns: &[&str],
    required: &[&str],
    id: Uuid,
    mut input: Value,
) -> Result<Value, AppError> {
    let profile_id = get_profile_id(pool, user).await?;
    // Only the fields sent are changed. In particular an update without
    // `achievements` keeps them (and the Career Library contributions that
    // mirror them) instead of resetting them to the create-time default.
    let present: Vec<String> = input
        .as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default();
    let json = validate_input(&mut input, columns, required, table)?;

    let assignments = columns
        .iter()
        .filter(|column| present.iter().any(|p| p.as_str() == **column))
        .map(|column| format!("{column} = r.{column}"))
        .collect::<Vec<_>>()
        .join(", ");

    let assignments = if assignments.is_empty() { String::new() } else { format!("{assignments}, ") };
    let sql = format!(
        "UPDATE {table} AS t
         SET {assignments}updated_at = NOW()
         FROM jsonb_populate_record(NULL::{table}, $3::jsonb) AS r
         WHERE t.id = $1 AND t.profile_id = $2
         RETURNING to_jsonb(t)::text"
    );

    let row = sqlx::query_scalar::<_, String>(&sql)
        .bind(id)
        .bind(profile_id)
        .bind(json)
        .fetch_optional(pool)
        .await
        .map_err(AppError::internal)?;

    let row = row.ok_or_else(|| AppError::not_found("Record not found"))?;
    serde_json::from_str(&row).map_err(AppError::internal)
}

async fn delete_record(
    pool: &PgPool,
    user: Uuid,
    table: &str,
    id: Uuid,
) -> Result<(), AppError> {
    let profile_id = get_profile_id(pool, user).await?;

    let sql = format!(
        "DELETE FROM {table} WHERE id = $1 AND profile_id = $2"
    );

    let result = sqlx::query(&sql)
        .bind(id)
        .bind(profile_id)
        .execute(pool)
        .await
        .map_err(AppError::internal)?;

    if result.rows_affected() == 0 {
        return Err(AppError::not_found("Record not found"));
    }

    Ok(())
}

macro_rules! resource_handlers {
    (
        $list:ident, $create:ident, $update:ident, $delete:ident,
        $table:literal, $order:literal,
        [$($column:literal),+],
        [$($required:literal),+]
    ) => {
        pub async fn $list(
            State(state): State<AppState>,
            user: CurrentUser,
        ) -> Result<Json<Vec<Value>>, AppError> {
            let records = list_records(&state.db, user.id, $table, $order).await?;
            Ok(Json(records))
        }

        pub async fn $create(
            State(state): State<AppState>,
            user: CurrentUser,
            Json(input): Json<Value>,
        ) -> Result<Json<Value>, AppError> {
            let record = create_record(
                &state.db,
                user.id,
                $table,
                &[$($column),+],
                &[$($required),+],
                input,
            ).await?;

            Ok(Json(record))
        }

        pub async fn $update(
            State(state): State<AppState>,
            user: CurrentUser,
            Path(id): Path<Uuid>,
            Json(input): Json<Value>,
        ) -> Result<Json<Value>, AppError> {
            let record = update_record(
                &state.db,
                user.id,
                $table,
                &[$($column),+],
                &[$($required),+],
                id,
                input,
            ).await?;

            Ok(Json(record))
        }

        pub async fn $delete(
            State(state): State<AppState>,
            user: CurrentUser,
            Path(id): Path<Uuid>,
        ) -> Result<Json<Value>, AppError> {
            delete_record(&state.db, user.id, $table, id).await?;
            Ok(Json(serde_json::json!({
                "message": "Record deleted successfully"
            })))
        }
    };
}

resource_handlers!(
    list_experiences, create_experience, update_experience, delete_experience,
    "work_experiences", "display_order",
    [
        "company_name", "job_title", "employment_type", "location",
        "start_date", "end_date", "is_current", "description",
        "achievements", "display_order"
    ],
    ["company_name", "job_title"]
);

resource_handlers!(
    list_projects, create_project, update_project, delete_project,
    "projects", "display_order",
    [
        "name", "role", "description", "technologies", "project_url",
        "repository_url", "start_date", "end_date", "outcomes",
        "display_order"
    ],
    ["name"]
);

resource_handlers!(
    list_skills, create_skill, update_skill, delete_skill,
    "skills", "display_order",
    [
        "name", "category", "proficiency", "years_experience",
        "display_order"
    ],
    ["name"]
);

resource_handlers!(
    list_education, create_education, update_education, delete_education,
    "education", "created_at",
    [
        "institution", "degree", "field_of_study", "location",
        "start_date", "end_date", "grade", "description"
    ],
    ["institution"]
);

resource_handlers!(
    list_certifications, create_certification,
    update_certification, delete_certification,
    "certifications", "created_at",
    [
        "name", "issuing_organization", "issue_date", "expiry_date",
        "credential_id", "credential_url"
    ],
    ["name"]
);

resource_handlers!(
    list_evidence, create_evidence, update_evidence, delete_evidence,
    "career_evidence", "created_at",
    [
        "title", "evidence_type", "description",
        "source_url", "storage_key", "recorded_at"
    ],
    ["title", "evidence_type"]
);
