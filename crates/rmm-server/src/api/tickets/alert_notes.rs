//! Client alert notes: short warnings about a client ("No work without a PO", "Call before
//! visiting") shown as a banner on its tickets. Everyone who sees the client reads them;
//! technicians write them; changes are audited.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::auth::{self, Role, User};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// A sanity limit per client.
const MAX_NOTES: i64 = 20;

#[derive(Serialize, sqlx::FromRow)]
pub struct AlertNote {
    id: Uuid,
    client_id: Uuid,
    body: String,
    /// info, warning or danger.
    severity: String,
    show_on_tickets: bool,
    created_by_name: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

const SELECT: &str = "SELECT n.id, n.client_id, n.body, n.severity, n.show_on_tickets, u.name AS created_by_name, n.created_at, n.updated_at
  FROM client_alert_notes n LEFT JOIN users u ON u.id = n.created_by";

/// The notes shown on a ticket of `client`: `[{id, body, severity}]`.
pub(crate) async fn for_tickets(db: &sqlx::PgPool, client: Option<Uuid>) -> sqlx::Result<Value> {
    sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(jsonb_build_object('id', id, 'body', body, 'severity', severity)
                                  ORDER BY array_position(ARRAY['danger', 'warning', 'info'], severity), created_at), '[]')
           FROM client_alert_notes WHERE client_id = $1 AND show_on_tickets",
    )
    .bind(client)
    .fetch_one(db)
    .await
}

#[derive(Deserialize)]
pub struct NoteIn {
    body: String,
    #[serde(default = "warning")]
    severity: String,
    #[serde(default = "yes")]
    show_on_tickets: bool,
}

fn warning() -> String {
    "warning".into()
}
fn yes() -> bool {
    true
}

impl NoteIn {
    fn clean(&self) -> ApiResult<String> {
        if !matches!(self.severity.as_str(), "info" | "warning" | "danger") {
            return Err(ApiError::BadRequest("severity must be info, warning or danger".into()));
        }
        let body = self.body.split_whitespace().collect::<Vec<_>>().join(" ");
        if body.is_empty() || body.chars().count() > 500 {
            return Err(ApiError::BadRequest("a note is 1-500 characters".into()));
        }
        Ok(body)
    }
}

/// `GET /clients/{id}/alert-notes`.
pub async fn list_alert_notes(State(st): State<Arc<AppState>>, u: User, Path(client): Path<Uuid>) -> ApiResult<Json<Vec<AlertNote>>> {
    crate::api::access::client(&u, client)?;
    Ok(Json(
        sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE n.client_id = $1 ORDER BY n.created_at")))
            .bind(client)
            .fetch_all(&st.db)
            .await?,
    ))
}

async fn get_note(st: &AppState, client: Uuid, id: Uuid) -> ApiResult<AlertNote> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE n.id = $1 AND n.client_id = $2")))
        .bind(id)
        .bind(client)
        .fetch_optional(&st.db)
        .await?
        .ok_or(ApiError::NotFound("alert note"))
}

/// `POST /clients/{id}/alert-notes`.
pub async fn create_alert_note(State(st): State<Arc<AppState>>, u: User, Path(client): Path<Uuid>, Json(b): Json<NoteIn>) -> ApiResult<Json<AlertNote>> {
    u.require(Role::Technician)?;
    crate::api::access::client(&u, client)?;
    let body = b.clean()?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM clients WHERE id = $1)").bind(client).fetch_one(&st.db).await?;
    if !exists {
        return Err(ApiError::NotFound("client"));
    }
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM client_alert_notes WHERE client_id = $1").bind(client).fetch_one(&st.db).await?;
    if n >= MAX_NOTES {
        return Err(ApiError::BadRequest(format!("at most {MAX_NOTES} alert notes per client")));
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO client_alert_notes (id, client_id, body, severity, show_on_tickets, created_by) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(id)
        .bind(client)
        .bind(&body)
        .bind(&b.severity)
        .bind(b.show_on_tickets)
        .bind(u.id)
        .execute(&st.db)
        .await?;
    auth::audit(&st.db, Some(u.id), "client.alert_note", Some(("client", client)), json!({ "added": body, "severity": b.severity })).await;
    Ok(Json(get_note(&st, client, id).await?))
}

/// `PUT /clients/{id}/alert-notes/{note_id}`.
pub async fn update_alert_note(
    State(st): State<Arc<AppState>>,
    u: User,
    Path((client, id)): Path<(Uuid, Uuid)>,
    Json(b): Json<NoteIn>,
) -> ApiResult<Json<AlertNote>> {
    u.require(Role::Technician)?;
    crate::api::access::client(&u, client)?;
    let body = b.clean()?;
    let cur = get_note(&st, client, id).await?;
    sqlx::query("UPDATE client_alert_notes SET body = $2, severity = $3, show_on_tickets = $4, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(&body)
        .bind(&b.severity)
        .bind(b.show_on_tickets)
        .execute(&st.db)
        .await?;
    auth::audit(
        &st.db,
        Some(u.id),
        "client.alert_note",
        Some(("client", client)),
        json!({ "changed": { "from": cur.body, "to": body }, "severity": b.severity, "show_on_tickets": b.show_on_tickets }),
    )
    .await;
    Ok(Json(get_note(&st, client, id).await?))
}

/// `DELETE /clients/{id}/alert-notes/{note_id}`.
pub async fn delete_alert_note(State(st): State<Arc<AppState>>, u: User, Path((client, id)): Path<(Uuid, Uuid)>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    crate::api::access::client(&u, client)?;
    let cur = get_note(&st, client, id).await?;
    sqlx::query("DELETE FROM client_alert_notes WHERE id = $1").bind(id).execute(&st.db).await?;
    auth::audit(&st.db, Some(u.id), "client.alert_note", Some(("client", client)), json!({ "removed": cur.body })).await;
    Ok(Json(json!({ "ok": true })))
}
