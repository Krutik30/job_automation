//! Natural-language search across the signed-in user's own jobs, career
//! contributions and projects. Semantic when this server can embed the
//! query and vectors exist; otherwise a deterministic word search over the
//! same records. Conventional filters (scope, region) and ownership are
//! applied in SQL in both modes.

use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use super::{embed, embedding_config, model_id, search, semantic_search_enabled, threshold};

#[derive(Debug, Default, Deserialize)]
pub struct Query {
    pub q: String,
    /// Comma list: job, contribution, project (default all).
    pub types: Option<String>,
    /// Jobs only: india | global | all.
    pub scope: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct Item {
    pub entity_type: String,
    pub id: Uuid,
    pub title: String,
    pub snippet: String,
    #[sqlx(skip)]
    pub similarity: Option<f32>,
    #[sqlx(skip)]
    pub why: String,
}

#[derive(Debug, Serialize)]
pub struct Results {
    /// semantic | deterministic
    pub mode: &'static str,
    /// Why this mode was used.
    pub reason: String,
    pub items: Vec<Item>,
}

fn types_of(q: &Query) -> Vec<&'static str> {
    let raw = q.types.clone().unwrap_or_default().to_ascii_lowercase();
    let all = ["job", "contribution", "project"];
    let chosen: Vec<&'static str> = all.iter().copied().filter(|t| raw.split(',').any(|x| x.trim() == *t)).collect();
    if chosen.is_empty() { all.to_vec() } else { chosen }
}

/// Owner-scoped display row of one entity (also enforces scope for jobs).
async fn load(pool: &PgPool, user: Uuid, entity_type: &str, id: Uuid, scope_sql: &str) -> Result<Option<Item>, sqlx::Error> {
    let sql = match entity_type {
        "job" => format!(
            "SELECT 'job' AS entity_type, j.id, j.title || ' — ' || j.company AS title, LEFT(j.description, 240) AS snippet
             FROM jobs j WHERE j.id = $1 AND j.user_id = $2 AND j.duplicate_of IS NULL AND {scope_sql}"
        ),
        "contribution" => "SELECT 'contribution' AS entity_type, c.id, LEFT(c.text, 120) AS title, c.text AS snippet
             FROM career_contributions c WHERE c.id = $1 AND c.user_id = $2 AND c.archived_at IS NULL".to_string(),
        _ => "SELECT 'project' AS entity_type, p.id, p.name AS title, LEFT(COALESCE(p.description, ''), 240) AS snippet
             FROM projects p JOIN user_profiles u ON u.id = p.profile_id WHERE p.id = $1 AND u.user_id = $2".to_string(),
    };
    sqlx::query_as::<_, Item>(&sql).bind(id).bind(user).fetch_optional(pool).await
}

/// Words of 3+ characters (deterministic mode).
pub fn terms(q: &str) -> Vec<String> {
    q.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '+' && c != '#')
        .filter(|w| w.len() >= 3 && !["find", "the", "and", "for", "with", "where", "jobs", "job", "involving", "evidence"].contains(w))
        .map(str::to_string)
        .take(8)
        .collect()
}

async fn deterministic(pool: &PgPool, user: Uuid, types: &[&str], words: &[String], scope_sql: &str, limit: i64) -> Result<Vec<Item>, sqlx::Error> {
    let mut out = Vec::new();
    if words.is_empty() {
        return Ok(out);
    }
    // Any word matches; rank by how many match. Patterns are bound, never
    // interpolated.
    let patterns: Vec<String> = words.iter().map(|w| format!("%{}%", w.replace(['%', '_', '\\'], ""))).collect();
    for t in types {
        let (body, sql) = match *t {
            "job" => ("j.title || ' ' || j.company || ' ' || j.description", format!(
                "SELECT 'job' AS entity_type, j.id, j.title || ' — ' || j.company AS title, LEFT(j.description, 240) AS snippet
                 FROM jobs j WHERE j.user_id = $1 AND j.duplicate_of IS NULL AND {scope_sql}")),
            "contribution" => ("c.text", "SELECT 'contribution' AS entity_type, c.id, LEFT(c.text, 120) AS title, c.text AS snippet
                 FROM career_contributions c WHERE c.user_id = $1 AND c.archived_at IS NULL".to_string()),
            _ => ("p.name || ' ' || COALESCE(p.description, '')", "SELECT 'project' AS entity_type, p.id, p.name AS title, LEFT(COALESCE(p.description, ''), 240) AS snippet
                 FROM projects p JOIN user_profiles u ON u.id = p.profile_id WHERE u.user_id = $1".to_string()),
        };
        let rows = sqlx::query_as::<_, Item>(&format!(
            "{sql} AND ({body}) ILIKE ANY($2)
             ORDER BY (SELECT COUNT(*) FROM unnest($2::text[]) p WHERE ({body}) ILIKE p) DESC LIMIT $3"
        ))
        .bind(user)
        .bind(&patterns)
        .bind(limit)
        .fetch_all(pool)
        .await?;
        out.extend(rows.into_iter().map(|mut r| {
            r.why = "Contains your search words".into();
            r
        }));
    }
    Ok(out)
}

pub async fn run(pool: &PgPool, user: Uuid, q: &Query) -> Result<Results, String> {
    let text = q.q.trim();
    if text.chars().count() < 3 || text.chars().count() > 300 {
        return Err("Enter 3 to 300 characters".into());
    }
    let scope = q.scope.as_deref().unwrap_or("all");
    if !crate::jobs::scope::valid(scope) {
        return Err("scope must be india, global or all".into());
    }
    let scope_sql = crate::jobs::scope::region_sql(scope);
    let types = types_of(q);
    let limit = q.limit.unwrap_or(20).clamp(1, 50);
    let db = |e: sqlx::Error| e.to_string();

    let reason = match (embedding_config(), semantic_search_enabled()) {
        (_, false) => "Semantic search is disabled on this server.".to_string(),
        (None, _) => "This server cannot create embeddings (EMBEDDING_EXECUTION disabled or no model).".to_string(),
        (Some(cfg), true) => match embed(&cfg, &[text.to_string()]).await {
            Err(e) => format!("Embedding the query failed: {e}"),
            Ok(mut v) => {
                let query = v.remove(0);
                let model = model_id(pool, &cfg).await.map_err(db)?;
                let min = threshold("SEMANTIC_SEARCH_MIN_SIMILARITY", 0.30);
                let mut items = Vec::new();
                for t in &types {
                    for hit in search(pool, user, model, t, &query, limit, min, None).await.map_err(db)? {
                        let Ok(id) = hit.entity_key.parse::<Uuid>() else { continue };
                        if let Some(mut item) = load(pool, user, t, id, scope_sql).await.map_err(db)? {
                            item.similarity = Some(hit.similarity);
                            item.why = format!("Similar in meaning ({:.0}%) — a retrieval hint, not proof", hit.similarity * 100.0);
                            items.push(item);
                        }
                    }
                }
                if !items.is_empty() {
                    items.sort_by(|a, b| b.similarity.partial_cmp(&a.similarity).unwrap_or(std::cmp::Ordering::Equal));
                    items.truncate(limit as usize);
                    return Ok(Results { mode: "semantic", reason: "Ranked by meaning using your indexed records.".into(), items });
                }
                "No indexed record was similar enough (or indexing has not finished).".to_string()
            }
        },
    };
    let items = deterministic(pool, user, &types, &terms(text), scope_sql, limit).await.map_err(db)?;
    Ok(Results { mode: "deterministic", reason, items })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_terms_drop_filler_words() {
        assert_eq!(terms("Find projects where I improved backend performance"), vec!["projects", "improved", "backend", "performance"]);
        assert!(terms("a b").is_empty());
    }

    #[test]
    fn types_default_to_all_and_ignore_unknown() {
        assert_eq!(types_of(&Query { types: Some("job,secret".into()), ..Default::default() }), vec!["job"]);
        assert_eq!(types_of(&Query::default()).len(), 3);
    }
}
