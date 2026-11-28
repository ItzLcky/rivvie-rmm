//! Knowledge on tickets (T5): articles like the ticket (from its subject and category) for the
//! ticket page, and a record each time an article is linked or pasted into a reply, which is
//! what the knowledge base's usage counts read.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::auth::{Role, User};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// `GET /tickets/{id}/kb-suggestions`: up to five articles, internal ones too, that the ticket's
/// client may use (shared ones and the client's own).
pub async fn kb_suggestions(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let client = super::visible(&st, &u, id).await?;
    let (subject, category): (String, String) = sqlx::query_as(
        "SELECT t.subject, concat_ws(' ', c3.name, c2.name, c.name) FROM tickets t
           LEFT JOIN ticket_categories c ON c.id = t.category_id LEFT JOIN ticket_categories c2 ON c2.id = c.parent_id
           LEFT JOIN ticket_categories c3 ON c3.id = c2.parent_id WHERE t.id = $1",
    )
    .bind(id)
    .fetch_one(&st.db)
    .await?;
    let Some(query) = crate::api::kb::any_words(&format!("{subject} {category}")) else { return Ok(Json(json!([]))) };
    let rows: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(x), '[]') FROM (
             SELECT a.id, a.title, a.category, a.public, left(a.body, 240) AS excerpt,
                    (SELECT count(DISTINCT k.ticket_id) FROM kb_article_uses k WHERE k.article_id = a.id AND k.kind IN ('link', 'content')) AS uses,
                    EXISTS (SELECT 1 FROM kb_article_uses k WHERE k.article_id = a.id AND k.ticket_id = $3 AND k.kind IN ('link', 'content')) AS used_here
               FROM kb_articles a
              WHERE (a.client_id IS NULL OR a.client_id = $1) AND ($2::uuid[] IS NULL OR a.client_id IS NULL OR a.client_id = ANY($2))
                AND a.search @@ to_tsquery('simple', $4)
              ORDER BY ts_rank(a.search, to_tsquery('simple', $4)) DESC, a.updated_at DESC LIMIT 5) x",
    )
    .bind(client)
    .bind(u.scope())
    .bind(id)
    .bind(&query)
    .fetch_one(&st.db)
    .await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct UseIn {
    article_id: Uuid,
    /// link or content.
    kind: String,
}

/// `POST /tickets/{id}/kb-uses`: an article went into a reply on this ticket (counted once per
/// ticket and kind).
pub async fn kb_use(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<UseIn>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    if !matches!(b.kind.as_str(), "link" | "content") {
        return Err(ApiError::BadRequest("kind must be link or content".into()));
    }
    let client = super::visible(&st, &u, id).await?;
    let ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM kb_articles a WHERE a.id = $1 AND (a.client_id IS NULL OR a.client_id = $2)
                          AND ($3::uuid[] IS NULL OR a.client_id IS NULL OR a.client_id = ANY($3)))",
    )
    .bind(b.article_id)
    .bind(client)
    .bind(u.scope())
    .fetch_one(&st.db)
    .await?;
    if !ok {
        return Err(ApiError::NotFound("article"));
    }
    sqlx::query(
        "INSERT INTO kb_article_uses (article_id, ticket_id, kind, user_id)
         SELECT $1, $2, $3, $4 WHERE NOT EXISTS (SELECT 1 FROM kb_article_uses WHERE article_id = $1 AND ticket_id = $2 AND kind = $3)",
    )
    .bind(b.article_id)
    .bind(id)
    .bind(&b.kind)
    .bind(u.id)
    .execute(&st.db)
    .await?;
    Ok(Json(json!({ "ok": true })))
}
