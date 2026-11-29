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
    auto_close_days: Option<i32>,
    waiting_remind_days: Option<i32>,
    waiting_reminders: i16,
    waiting_close: bool,
    mailbox_id: Option<Uuid>,
    archived: bool,
    /// New unassigned tickets get an owner from this pool (T3).
    default_pool_id: Option<Uuid>,
    default_pool_name: Option<String>,
    /// Only admins and the teams and users in `access` see this board's tickets (T6).
    restricted: bool,
    /// `{team_ids, user_ids}`.
    access: Value,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct TypeOut {
    id: Uuid,
    name: String,
    position: i32,
    description: String,
    default_board_id: Option<Uuid>,
    default_priority: Option<i16>,
    template_id: Option<Uuid>,
    portal_visible: bool,
    requires_approval: bool,
    archived: bool,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct TechOut {
    id: Uuid,
    name: String,
    email: String,
    /// null = every client
    client_ids: Option<Vec<Uuid>>,
}

/// The boards `u` may see (with `all`, every board: the desk settings), each with its open
/// tickets that `u` may see.
pub async fn boards(db: &sqlx::PgPool, u: &User, all: bool) -> sqlx::Result<Vec<BoardOut>> {
    sqlx::query_as(
        "SELECT b.id, b.name, b.description, b.position,
                coalesce((SELECT jsonb_agg(jsonb_build_object('id', s.id, 'name', s.name, 'category', s.category, 'position', s.position,
                                                         'portal_label', s.portal_label, 'color', s.color, 'sla_pause', s.sla_pause,
                                                         'is_default', s.is_default, 'require_resolution', s.require_resolution,
                                                         'require_time', s.require_time)
                                          ORDER BY s.position, s.name) FROM board_statuses s WHERE s.board_id = b.id), '[]') AS statuses,
                (SELECT count(*) FROM tickets t JOIN board_statuses s ON s.id = t.status_id
                  WHERE t.board_id = b.id AND s.category NOT IN ('resolved', 'closed') AND t.merged_into IS NULL
                    AND ($1::uuid[] IS NULL OR t.client_id = ANY($1)) AND NOT (b.id = ANY($2))) AS open_tickets,
                b.default_team_id, b.notify_channel_ids, b.auto_close_days, b.waiting_remind_days, b.waiting_reminders, b.waiting_close,
                b.mailbox_id, b.archived, b.default_pool_id, (SELECT p.name FROM assignment_pools p WHERE p.id = b.default_pool_id) AS default_pool_name,
                b.restricted,
                jsonb_build_object('team_ids', ARRAY(SELECT a.team_id FROM board_access a WHERE a.board_id = b.id AND a.team_id IS NOT NULL),
                                   'user_ids', ARRAY(SELECT a.user_id FROM board_access a WHERE a.board_id = b.id AND a.user_id IS NOT NULL)) AS access
           FROM boards b WHERE $3 OR NOT (b.id = ANY($2)) ORDER BY b.position, lower(b.name)",
    )
    .bind(u.scope())
    .bind(u.hidden_boards())
    .bind(all)
    .fetch_all(db)
    .await
}

/// Boards with their statuses, ticket types and the technicians tickets can be assigned to.
pub async fn meta(State(st): State<Arc<AppState>>, u: User) -> ApiResult<Json<Value>> {
    // Boards the user may not see aren't offered when creating or moving a ticket.
    let boards = boards(&st.db, &u, false).await?;
    let types: Vec<TypeOut> = sqlx::query_as("SELECT id, name, position, description, default_board_id, default_priority, template_id, portal_visible, requires_approval, archived
           FROM ticket_types ORDER BY position, lower(name)").fetch_all(&st.db).await?;
    let techs: Vec<TechOut> = sqlx::query_as(
        "SELECT u.id, u.name, u.email,
                CASE WHEN u.role = 'admin' OR u.all_clients THEN NULL
                     ELSE ARRAY(SELECT uc.client_id FROM user_clients uc WHERE uc.user_id = u.id) END AS client_ids
           FROM users u WHERE NOT u.disabled AND u.role IN ('technician', 'admin') ORDER BY lower(u.name)",
    )
    .fetch_all(&st.db)
    .await?;
    let teams = crate::api::desk::teams(&st.db).await?;
    let categories = crate::api::ticket_categories::all(&st.db).await?;
    let tags: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(jsonb_build_object('id', id, 'name', name, 'color', color) ORDER BY lower(name)), '[]') FROM tags",
    )
    .fetch_one(&st.db)
    .await?;
    // Ticket workspace (T4): ticket custom field definitions, scoped by board and type.
    let custom_fields = crate::api::fields::ticket_defs(&st.db).await?;
    Ok(Json(json!({
        "boards": boards, "types": types, "technicians": techs, "teams": teams, "done_categories": DONE,
        "categories": categories, "tags": tags, "custom_fields": custom_fields,
        "workflow": crate::ticket_rules::workflow(&st.db).await?,
    })))
}
