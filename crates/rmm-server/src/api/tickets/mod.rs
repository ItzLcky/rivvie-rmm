//! Tickets: list and search, detail with the timeline, the linked agents' live state and pages,
//! changes (each recorded on the timeline), replies and notes, attachments, merge, bulk edits.
//!
//! Visibility follows the ticket's client; tickets without one (triage) are visible only to
//! users who see every client. Anything else is reported as not found.
//!
//! Shared here: the row, its columns and joins, the visibility filter, and validation helpers.
//! Each area has its own file; later features add files rather than growing these.

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{AssertSqlSafe, PgConnection};
use uuid::Uuid;

use crate::auth::User;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

mod bulk;
mod create;
mod detail;
mod events;
mod links;
mod list;
mod meta;
mod update;

pub use bulk::*;
pub use create::*;
pub use detail::*;
pub use events::*;
pub use links::*;
pub use list::*;
pub use meta::*;
pub use update::*;

#[derive(Serialize, sqlx::FromRow)]
pub struct TicketRow {
    id: Uuid,
    number: i64,
    subject: String,
    client_id: Option<Uuid>,
    client_name: Option<String>,
    site_id: Option<Uuid>,
    site_name: Option<String>,
    contact_id: Option<Uuid>,
    contact_name: Option<String>,
    contact_email: Option<String>,
    board_id: Uuid,
    board_name: String,
    status_id: Uuid,
    status_name: String,
    status_category: String,
    type_id: Option<Uuid>,
    type_name: Option<String>,
    priority: i16,
    impact: Option<i16>,
    urgency: Option<i16>,
    source: String,
    assignee_id: Option<Uuid>,
    assignee_name: Option<String>,
    requester_name: String,
    requester_email: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    first_response_at: Option<DateTime<Utc>>,
    resolved_at: Option<DateTime<Utc>>,
    closed_at: Option<DateTime<Utc>>,
    merged_into: Option<Uuid>,
    merged_into_number: Option<i64>,
    alert_policy_id: Option<Uuid>,
    alert_reopens: i32,
    agent_count: i64,
    team_id: Option<Uuid>,
    team_name: Option<String>,
    sla_policy_id: Option<Uuid>,
    sla_policy_name: Option<String>,
    respond_by: Option<DateTime<Utc>>,
    update_by: Option<DateTime<Utc>>,
    resolve_by: Option<DateTime<Utc>>,
    /// Waiting on the client (or resolved): the clock is stopped.
    sla_paused: bool,
    sla_warned: Vec<String>,
    sla_breached: Vec<String>,
    /// The next deadline still running, if any.
    sla_due: Option<DateTime<Utc>>,
    csat_rating: Option<String>,
    #[sqlx(default)]
    #[serde(skip)]
    sort_key: String,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct AttachmentRow {
    id: Uuid,
    event_id: Option<i64>,
    name: String,
    content_type: String,
    size: i64,
    uploaded_by_name: Option<String>,
    created_at: DateTime<Utc>,
}

const COLS: &str = "t.id, t.number, t.subject, t.client_id, c.name AS client_name, t.site_id, si.name AS site_name, t.contact_id,
     co.name AS contact_name, co.email AS contact_email, t.board_id, b.name AS board_name, t.status_id, bs.name AS status_name,
     bs.category AS status_category, t.type_id, ty.name AS type_name, t.priority, t.impact, t.urgency, t.source, t.assignee_id,
     ua.name AS assignee_name, t.requester_name, t.requester_email, t.created_at, t.updated_at, t.first_response_at,
     t.resolved_at, t.closed_at, t.merged_into, mt.number AS merged_into_number, t.alert_policy_id, t.alert_reopens,
     (SELECT count(*) FROM ticket_agents ta WHERE ta.ticket_id = t.id) AS agent_count, t.team_id, tm.name AS team_name,
     t.sla_policy_id, (SELECT name FROM sla_policies WHERE id = t.sla_policy_id) AS sla_policy_name, t.respond_by, t.update_by,
     t.resolve_by, t.sla_paused_at IS NOT NULL AS sla_paused, t.sla_warned, t.sla_breached,
     (CASE WHEN bs.category IN ('resolved', 'closed') OR t.sla_paused_at IS NOT NULL OR t.merged_into IS NOT NULL THEN NULL
           ELSE least(CASE WHEN t.first_response_at IS NULL THEN t.respond_by END,
                      CASE WHEN t.first_response_at IS NOT NULL THEN t.update_by END, t.resolve_by) END) AS sla_due,
     (SELECT rating FROM csat_surveys WHERE ticket_id = t.id) AS csat_rating";
const FROM: &str = "FROM tickets t JOIN boards b ON b.id = t.board_id JOIN board_statuses bs ON bs.id = t.status_id
     LEFT JOIN clients c ON c.id = t.client_id LEFT JOIN sites si ON si.id = t.site_id LEFT JOIN contacts co ON co.id = t.contact_id
     LEFT JOIN ticket_types ty ON ty.id = t.type_id LEFT JOIN users ua ON ua.id = t.assignee_id
     LEFT JOIN tickets mt ON mt.id = t.merged_into LEFT JOIN teams tm ON tm.id = t.team_id";
/// `$1` is the user's scope. Triage tickets (no client) only match an unscoped user.
const VISIBLE: &str = "($1::uuid[] IS NULL OR t.client_id = ANY($1))";
const CATEGORY_RANK: &str = "(array_position(ARRAY['new','open','waiting_client','waiting_vendor','resolved','closed'], bs.category))";

/// The ticket's client (None for triage), if `u` may see it.
pub async fn visible(st: &AppState, u: &User, id: Uuid) -> ApiResult<Option<Uuid>> {
    let client: Option<Option<Uuid>> =
        sqlx::query_scalar("SELECT client_id FROM tickets WHERE id = $1").bind(id).fetch_optional(&st.db).await?;
    match client {
        Some(Some(c)) if u.can_see_client(c) => Ok(Some(c)),
        Some(None) if u.scope().is_none() => Ok(None),
        _ => Err(ApiError::NotFound("ticket")),
    }
}

async fn fetch(st: &AppState, u: &User, id: Uuid) -> ApiResult<TicketRow> {
    sqlx::query_as(AssertSqlSafe(format!("SELECT {COLS} {FROM} WHERE t.id = $2 AND {VISIBLE}")))
        .bind(u.scope())
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or(ApiError::NotFound("ticket"))
}

fn clean_subject(s: &str) -> ApiResult<String> {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.is_empty() || s.chars().count() > 300 {
        return Err(ApiError::BadRequest("subject must be 1-300 characters".into()));
    }
    Ok(s)
}

fn check_text(body: &str, max: usize) -> ApiResult<()> {
    if body.chars().count() > max {
        return Err(ApiError::BadRequest(format!("text is limited to {max} characters")));
    }
    Ok(())
}

fn check_level(v: Option<i16>, what: &str, max: i16) -> ApiResult<()> {
    if v.is_some_and(|v| !(1..=max).contains(&v)) {
        return Err(ApiError::BadRequest(format!("{what} must be 1-{max}")));
    }
    Ok(())
}

/// The site and contact belong to the client.
async fn check_client_links(db: &mut PgConnection, client: Option<Uuid>, site: Option<Uuid>, contact: Option<Uuid>) -> ApiResult<()> {
    if let Some(s) = site {
        let c: Option<Uuid> = sqlx::query_scalar("SELECT client_id FROM sites WHERE id = $1").bind(s).fetch_optional(&mut *db).await?;
        if c.is_none() || c != client {
            return Err(ApiError::BadRequest("the site must belong to the ticket's client".into()));
        }
    }
    if let Some(p) = contact {
        let c: Option<Uuid> = sqlx::query_scalar("SELECT client_id FROM contacts WHERE id = $1").bind(p).fetch_optional(&mut *db).await?;
        if c.is_none() || c != client {
            return Err(ApiError::BadRequest("the contact must belong to the ticket's client".into()));
        }
    }
    Ok(())
}

/// The assignee is an active technician or admin who can see the client.
async fn check_assignee(db: &mut PgConnection, user: Uuid, client: Option<Uuid>) -> ApiResult<()> {
    let ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users u WHERE u.id = $1 AND NOT u.disabled AND u.role IN ('technician', 'admin')
                           AND (u.role = 'admin' OR u.all_clients OR ($2::uuid IS NOT NULL AND EXISTS
                                (SELECT 1 FROM user_clients uc WHERE uc.user_id = u.id AND uc.client_id = $2))))",
    )
    .bind(user)
    .bind(client)
    .fetch_one(&mut *db)
    .await?;
    if !ok {
        return Err(ApiError::BadRequest("assign to an active technician who can see this client".into()));
    }
    Ok(())
}
