//! Form data: boards, types, technicians, teams.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::auth::User;
use crate::error::ApiResult;
use crate::state::AppState;
use crate::tickets::DONE;

// ---------------------------------------------------------------------------
// Form data
// ---------------------------------------------------------------------------

#[derive(Serialize, sqlx::FromRow)]
pub struct BoardOut {
    id: Uuid,
    name: String,
    description: String,
    position: i32,
    statuses: Value,
    open_tickets: i64,
    default_team_id: Option<Uuid>,
    notify_channel_ids: Vec<Uuid>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct TypeOut {
    id: Uuid,
    name: String,
    position: i32,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct TechOut {
    id: Uuid,
    name: String,
    email: String,
    /// null = every client
    client_ids: Option<Vec<Uuid>>,
}

pub async fn boards(db: &sqlx::PgPool, scope: Option<&[Uuid]>) -> sqlx::Result<Vec<BoardOut>> {
    sqlx::query_as(
        "SELECT b.id, b.name, b.description, b.position,
                coalesce((SELECT jsonb_agg(jsonb_build_object('id', s.id, 'name', s.name, 'category', s.category, 'position', s.position)
                                          ORDER BY s.position, s.name) FROM board_statuses s WHERE s.board_id = b.id), '[]') AS statuses,
                (SELECT count(*) FROM tickets t JOIN board_statuses s ON s.id = t.status_id
                  WHERE t.board_id = b.id AND s.category NOT IN ('resolved', 'closed') AND t.merged_into IS NULL
                    AND ($1::uuid[] IS NULL OR t.client_id = ANY($1))) AS open_tickets,
                b.default_team_id, b.notify_channel_ids
           FROM boards b ORDER BY b.position, lower(b.name)",
    )
    .bind(scope)
    .fetch_all(db)
    .await
}

/// Boards with their statuses, ticket types and the technicians tickets can be assigned to.
pub async fn meta(State(st): State<Arc<AppState>>, u: User) -> ApiResult<Json<Value>> {
    let boards = boards(&st.db, u.scope()).await?;
    let types: Vec<TypeOut> = sqlx::query_as("SELECT id, name, position FROM ticket_types ORDER BY position, lower(name)").fetch_all(&st.db).await?;
    let techs: Vec<TechOut> = sqlx::query_as(
        "SELECT u.id, u.name, u.email,
                CASE WHEN u.role = 'admin' OR u.all_clients THEN NULL
                     ELSE ARRAY(SELECT uc.client_id FROM user_clients uc WHERE uc.user_id = u.id) END AS client_ids
           FROM users u WHERE NOT u.disabled AND u.role IN ('technician', 'admin') ORDER BY lower(u.name)",
    )
    .fetch_all(&st.db)
    .await?;
    let teams = crate::api::desk::teams(&st.db).await?;
    Ok(Json(json!({ "boards": boards, "types": types, "technicians": techs, "teams": teams, "done_categories": DONE })))
}
