//! The people on a ticket besides its owner: resources (technicians working it) and followers
//! (staff who get its notifications).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{check_resources, visible};
use crate::auth::{Role, User};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::tickets::{self, Author};

#[derive(Deserialize)]
pub struct UsersIn {
    user_ids: Vec<Uuid>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct PersonRow {
    id: Uuid,
    name: String,
}

async fn names(db: &mut sqlx::PgConnection, ids: &[Uuid]) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar("SELECT name FROM users WHERE id = ANY($1) ORDER BY lower(name)").bind(ids).fetch_all(&mut *db).await
}

/// `PUT /tickets/{id}/assignees`: the whole list of resources. The owner (`assignee_id`) is
/// never also a resource. New resources are told, as an assignment.
pub async fn put_assignees(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<UsersIn>) -> ApiResult<Json<Vec<PersonRow>>> {
    u.require(Role::Technician)?;
    let client = visible(&st, &u, id).await?;
    let mut tx = st.db.begin().await?;
    sqlx::query("SELECT 1 FROM tickets WHERE id = $1 FOR UPDATE").bind(id).execute(&mut *tx).await?;
    let owner: Option<Uuid> = sqlx::query_scalar("SELECT assignee_id FROM tickets WHERE id = $1").bind(id).fetch_one(&mut *tx).await?;
    let board = super::board_of(&mut tx, id).await?;
    let want: Vec<Uuid> = check_resources(&mut tx, &b.user_ids, client, Some(board)).await?.into_iter().filter(|x| Some(*x) != owner).collect();
    let had: Vec<Uuid> = sqlx::query_scalar("SELECT user_id FROM ticket_assignees WHERE ticket_id = $1").bind(id).fetch_all(&mut *tx).await?;
    let added: Vec<Uuid> = want.iter().filter(|x| !had.contains(x)).copied().collect();
    let removed: Vec<Uuid> = had.iter().filter(|x| !want.contains(x)).copied().collect();
    if !added.is_empty() || !removed.is_empty() {
        let from = names(&mut tx, &had).await?;
        sqlx::query("DELETE FROM ticket_assignees WHERE ticket_id = $1 AND user_id = ANY($2)").bind(id).bind(&removed).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO ticket_assignees (ticket_id, user_id, added_by) SELECT $1, unnest($2::uuid[]), $3 ON CONFLICT DO NOTHING")
            .bind(id)
            .bind(&added)
            .bind(u.id)
            .execute(&mut *tx)
            .await?;
        let to = names(&mut tx, &want).await?;
        tickets::add_event(&mut tx, id, "change", false, &Author::user(u.id), "", json!({ "field": "resources", "from": from, "to": to })).await?;
    }
    let rows = list(&mut tx, "ticket_assignees", id).await?;
    tx.commit().await?;
    for a in added.iter().filter(|a| **a != u.id) {
        if let Err(e) = crate::email::queue_assigned(&st, id, *a, &u.name).await {
            tracing::warn!("queueing assignment email: {e:#}");
        }
    }
    tickets::announce(&st, id).await;
    Ok(Json(rows))
}

/// `PUT /tickets/{id}/followers`: the whole list of followers.
pub async fn put_followers(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<UsersIn>) -> ApiResult<Json<Vec<PersonRow>>> {
    u.require(Role::Technician)?;
    let client = visible(&st, &u, id).await?;
    if b.user_ids.len() > 50 {
        return Err(ApiError::BadRequest("at most 50 followers".into()));
    }
    let mut tx = st.db.begin().await?;
    // Followers are staff who could work the ticket: the same check as an assignee.
    let board = super::board_of(&mut tx, id).await?;
    let want = {
        let mut v: Vec<Uuid> = vec![];
        for x in &b.user_ids {
            if !v.contains(x) {
                super::check_assignee(&mut tx, *x, client, Some(board)).await?;
                v.push(*x);
            }
        }
        v
    };
    sqlx::query("DELETE FROM ticket_followers WHERE ticket_id = $1 AND NOT (user_id = ANY($2))").bind(id).bind(&want).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO ticket_followers (ticket_id, user_id) SELECT $1, unnest($2::uuid[]) ON CONFLICT DO NOTHING")
        .bind(id)
        .bind(&want)
        .execute(&mut *tx)
        .await?;
    let rows = list(&mut tx, "ticket_followers", id).await?;
    tx.commit().await?;
    tickets::announce(&st, id).await;
    Ok(Json(rows))
}

/// `POST /tickets/{id}/follow`: follow it yourself.
pub async fn follow(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    visible(&st, &u, id).await?;
    sqlx::query("INSERT INTO ticket_followers (ticket_id, user_id) VALUES ($1, $2) ON CONFLICT DO NOTHING").bind(id).bind(u.id).execute(&st.db).await?;
    tickets::announce(&st, id).await;
    Ok(Json(json!({ "following": true })))
}

/// `DELETE /tickets/{id}/follow`: stop following it.
pub async fn unfollow(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    visible(&st, &u, id).await?;
    sqlx::query("DELETE FROM ticket_followers WHERE ticket_id = $1 AND user_id = $2").bind(id).bind(u.id).execute(&st.db).await?;
    tickets::announce(&st, id).await;
    Ok(Json(json!({ "following": false })))
}

async fn list(db: &mut sqlx::PgConnection, table: &'static str, id: Uuid) -> sqlx::Result<Vec<PersonRow>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT u.id, u.name FROM {table} x JOIN users u ON u.id = x.user_id WHERE x.ticket_id = $1 ORDER BY lower(u.name)"
    )))
    .bind(id)
    .fetch_all(&mut *db)
    .await
}
