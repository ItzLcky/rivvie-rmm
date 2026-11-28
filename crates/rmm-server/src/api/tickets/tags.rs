//! Tags on tickets: the MSP-wide tags (`api/tags.rs`), recorded on the timeline when they change.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use super::visible;
use crate::auth::{Role, User};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::tickets::{self, Author};

/// Tags on one ticket.
pub(super) const TAGS_MAX: usize = 20;

#[derive(Deserialize)]
pub struct TagsIn {
    tag_ids: Vec<Uuid>,
}

/// The tags exist; deduplicated.
pub(super) async fn check_tags(db: &mut PgConnection, ids: &[Uuid]) -> ApiResult<Vec<Uuid>> {
    let mut out: Vec<Uuid> = vec![];
    for id in ids {
        if !out.contains(id) {
            out.push(*id);
        }
    }
    let known: i64 = sqlx::query_scalar("SELECT count(*) FROM tags WHERE id = ANY($1)").bind(&out).fetch_one(&mut *db).await?;
    if known as usize != out.len() {
        return Err(ApiError::NotFound("tag"));
    }
    Ok(out)
}

async fn names(db: &mut PgConnection, ticket: Uuid) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar("SELECT g.name FROM ticket_tags t JOIN tags g ON g.id = t.tag_id WHERE t.ticket_id = $1 ORDER BY lower(g.name)")
        .bind(ticket)
        .fetch_all(&mut *db)
        .await
}

/// Adds and removes tags on a ticket, with a `change` event when that changed anything.
/// Returns whether it did.
pub(super) async fn change_tags(db: &mut PgConnection, u: &User, ticket: Uuid, add: &[Uuid], remove: &[Uuid], replace: bool) -> ApiResult<bool> {
    let from = names(db, ticket).await?;
    if replace {
        sqlx::query("DELETE FROM ticket_tags WHERE ticket_id = $1 AND NOT (tag_id = ANY($2))").bind(ticket).bind(add).execute(&mut *db).await?;
    } else {
        sqlx::query("DELETE FROM ticket_tags WHERE ticket_id = $1 AND tag_id = ANY($2)").bind(ticket).bind(remove).execute(&mut *db).await?;
    }
    sqlx::query("INSERT INTO ticket_tags (ticket_id, tag_id) SELECT $1, unnest($2::uuid[]) ON CONFLICT DO NOTHING")
        .bind(ticket)
        .bind(add)
        .execute(&mut *db)
        .await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM ticket_tags WHERE ticket_id = $1").bind(ticket).fetch_one(&mut *db).await?;
    if count as usize > TAGS_MAX {
        return Err(ApiError::BadRequest(format!("at most {TAGS_MAX} tags on a ticket")));
    }
    let to = names(db, ticket).await?;
    if from == to {
        return Ok(false);
    }
    tickets::add_event(db, ticket, "change", false, &Author::user(u.id), "", json!({ "field": "tags", "from": from, "to": to })).await?;
    Ok(true)
}

/// `PUT /tickets/{id}/tags`: the ticket's whole set of tags.
pub async fn put_tags(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<TagsIn>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    visible(&st, &u, id).await?;
    if b.tag_ids.len() > TAGS_MAX {
        return Err(ApiError::BadRequest(format!("at most {TAGS_MAX} tags on a ticket")));
    }
    let mut tx = st.db.begin().await?;
    sqlx::query("SELECT 1 FROM tickets WHERE id = $1 FOR UPDATE").bind(id).execute(&mut *tx).await?;
    let want = check_tags(&mut tx, &b.tag_ids).await?;
    let changed = change_tags(&mut tx, &u, id, &want, &[], true).await?;
    let tags: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(jsonb_build_object('id', g.id, 'name', g.name, 'color', g.color) ORDER BY lower(g.name)), '[]')
           FROM ticket_tags t JOIN tags g ON g.id = t.tag_id WHERE t.ticket_id = $1",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    if changed {
        tickets::announce(&st, id).await;
    }
    Ok(Json(tags))
}
