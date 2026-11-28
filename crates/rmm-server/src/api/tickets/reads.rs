//! When each user last opened a ticket (`ticket_reads`): the list's unread marker.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use serde_json::{Value, json};
use uuid::Uuid;

use super::visible;
use crate::auth::User;
use crate::error::ApiResult;
use crate::state::AppState;

/// `u` has seen the ticket now. API keys don't count: an integration reading tickets hasn't
/// read them for anyone. A failure is logged, not raised: it's a marker, not the request.
pub async fn mark_read(st: &AppState, u: &User, ticket: Uuid) {
    if u.api_key.is_some() {
        return;
    }
    if let Err(e) = sqlx::query(
        "INSERT INTO ticket_reads (ticket_id, user_id, read_at) VALUES ($1, $2, now())
         ON CONFLICT (ticket_id, user_id) DO UPDATE SET read_at = now()",
    )
    .bind(ticket)
    .bind(u.id)
    .execute(&st.db)
    .await
    {
        tracing::warn!(ticket = %ticket, "marking a ticket read: {e}");
    }
}

/// `POST /tickets/{id}/read`.
pub async fn read(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    visible(&st, &u, id).await?;
    mark_read(&st, &u, id).await;
    Ok(Json(json!({ "ok": true })))
}
