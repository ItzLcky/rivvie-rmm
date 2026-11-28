//! Opening a ticket from the dashboard.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::{TicketRow, check_assignee, check_client_links, check_level, check_text, clean_subject, fetch};
use crate::auth::{self, Role, User};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::tickets::{self, Author, NewTicket};

// ---------------------------------------------------------------------------
// Create
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct NewTicketIn {
    subject: String,
    #[serde(default)]
    description: String,
    client_id: Option<Uuid>,
    site_id: Option<Uuid>,
    contact_id: Option<Uuid>,
    board_id: Option<Uuid>,
    type_id: Option<Uuid>,
    priority: Option<i16>,
    impact: Option<i16>,
    urgency: Option<i16>,
    assignee_id: Option<Uuid>,
    team_id: Option<Uuid>,
    #[serde(default)]
    agent_ids: Vec<Uuid>,
}

async fn default_board(db: &mut PgConnection) -> ApiResult<Uuid> {
    sqlx::query_scalar("SELECT id FROM boards ORDER BY position, name LIMIT 1")
        .fetch_optional(&mut *db)
        .await?
        .ok_or_else(|| ApiError::BadRequest("create a board first (Company settings → Service desk)".into()))
}

pub async fn create(State(st): State<Arc<AppState>>, u: User, Json(b): Json<NewTicketIn>) -> ApiResult<Json<TicketRow>> {
    u.require(Role::Technician)?;
    let subject = clean_subject(&b.subject)?;
    check_text(&b.description, 100_000)?;
    check_level(b.priority, "priority", 4)?;
    check_level(b.impact, "impact", 3)?;
    check_level(b.urgency, "urgency", 3)?;
    match b.client_id {
        Some(c) => crate::api::access::client(&u, c)?,
        // Triage tickets are for people who see every client.
        None if u.scope().is_some() => return Err(ApiError::BadRequest("choose a client".into())),
        None => {}
    }
    if b.agent_ids.len() > 50 {
        return Err(ApiError::BadRequest("link at most 50 agents".into()));
    }
    let mut tx = st.db.begin().await?;
    if let Some(c) = b.client_id {
        let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM clients WHERE id = $1)").bind(c).fetch_one(&mut *tx).await?;
        if !exists {
            return Err(ApiError::NotFound("client"));
        }
    }
    check_client_links(&mut tx, b.client_id, b.site_id, b.contact_id).await?;
    if let Some(a) = b.assignee_id {
        check_assignee(&mut tx, a, b.client_id).await?;
    }
    for agent in &b.agent_ids {
        let c = crate::api::access::agent(&st, &u, *agent).await?;
        if Some(c) != b.client_id {
            return Err(ApiError::BadRequest("linked agents must belong to the ticket's client".into()));
        }
    }
    let board = match b.board_id {
        Some(id) => {
            let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM boards WHERE id = $1)").bind(id).fetch_one(&mut *tx).await?;
            if !exists {
                return Err(ApiError::NotFound("board"));
            }
            id
        }
        None => default_board(&mut tx).await?,
    };
    let priority = match (b.priority, b.impact, b.urgency) {
        (Some(p), _, _) => p,
        (None, Some(i), Some(ur)) => tickets::matrix_priority(i, ur),
        _ => 3,
    };
    let created = tickets::create(
        &mut tx,
        NewTicket {
            client_id: b.client_id,
            site_id: b.site_id,
            contact_id: b.contact_id,
            board_id: board,
            type_id: b.type_id,
            priority,
            impact: b.impact,
            urgency: b.urgency,
            subject,
            body: b.description.trim().to_string(),
            body_public: true,
            source: "dashboard",
            assignee_id: b.assignee_id,
            team_id: b.team_id,
            created_by: Some(u.id),
            author: Author::user(u.id),
            agent_ids: b.agent_ids.clone(),
            ..Default::default()
        },
    )
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(d) if d.is_foreign_key_violation() => ApiError::BadRequest("unknown ticket type or team".into()),
        sqlx::Error::RowNotFound => ApiError::BadRequest("the board has no status in the New category".into()),
        e => e.into(),
    })?;
    tx.commit().await?;
    auth::audit(&st.db, Some(u.id), "ticket.create", Some(("ticket", created.id)), json!({ "number": created.number })).await;
    if let Some(a) = b.assignee_id.filter(|a| *a != u.id)
        && let Err(e) = crate::email::queue_assigned(&st, created.id, a, &u.name).await
    {
        tracing::warn!("queueing assignment email: {e:#}");
    }
    tickets::notify_created(&st, created.id).await;
    tickets::announce(&st, created.id).await;
    Ok(Json(fetch(&st, &u, created.id).await?))
}
