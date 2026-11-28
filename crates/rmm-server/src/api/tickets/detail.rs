//! One ticket with its timeline, attachments, linked agents and pages.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::AssertSqlSafe;
use uuid::Uuid;

use super::{AttachmentRow, TicketRow, fetch};
use crate::auth::User;
use crate::error::ApiResult;
use crate::state::AppState;

// ---------------------------------------------------------------------------
// Detail
// ---------------------------------------------------------------------------

#[derive(Serialize, sqlx::FromRow)]
pub struct EventRow {
    id: i64,
    kind: String,
    public: bool,
    author_id: Option<Uuid>,
    author_contact_id: Option<Uuid>,
    /// user / contact / system
    author_kind: String,
    author_name: String,
    body: String,
    data: Value,
    created_at: DateTime<Utc>,
    /// For replies: whether the email went out (pending / sent / failed), and why not.
    email_status: Option<String>,
    email_error: Option<String>,
    email_to: Option<Vec<String>>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct TicketAgent {
    #[sqlx(flatten)]
    #[serde(flatten)]
    agent: crate::api::agents::AgentSummary,
    capabilities: Vec<String>,
    reboot_pending: bool,
    missing_patches: i64,
    /// The worst few open alerts.
    alerts: Value,
}

/// A documentation page linked to the ticket.
#[derive(Serialize, sqlx::FromRow)]
pub struct TicketDoc {
    id: Uuid,
    title: String,
    /// The category's name; empty when there is none.
    category: String,
    updated_at: DateTime<Utc>,
    updated_by_name: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct StatusRow {
    id: Uuid,
    name: String,
    category: String,
    position: i32,
    portal_label: String,
    color: String,
    sla_pause: bool,
    is_default: bool,
    require_resolution: bool,
    require_time: bool,
}

#[derive(Serialize)]
pub struct TicketDetail {
    #[serde(flatten)]
    ticket: TicketRow,
    events: Vec<EventRow>,
    attachments: Vec<AttachmentRow>,
    agents: Vec<TicketAgent>,
    docs: Vec<TicketDoc>,
    /// The statuses of the ticket's board, for the status picker.
    statuses: Vec<StatusRow>,
    /// Where a public reply would be emailed, if anywhere.
    reply_to: Option<String>,
    /// The satisfaction survey, once sent.
    csat: Option<Value>,
    /// Staff following it: `[{id, name}]`.
    followers: Value,
    /// Whether the signed-in user follows it.
    following: bool,
    /// Its child tickets.
    children: Value,
    /// The client's contracts, for the billing picker: `[{id, name}]`.
    contracts: Value,
}

pub async fn get(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<TicketDetail>> {
    let ticket = fetch(&st, &u, id).await?;
    super::mark_read(&st, &u, id).await;
    let events = sqlx::query_as(
        "SELECT e.id, e.kind, e.public, e.author_id, e.author_contact_id,
                CASE WHEN e.author_id IS NOT NULL THEN 'user' WHEN e.author_contact_id IS NOT NULL THEN 'contact' ELSE 'system' END AS author_kind,
                coalesce(u.name, co.name, nullif(e.author_name, ''), 'System') AS author_name, e.body, e.data, e.created_at,
                m.status AS email_status, m.last_error AS email_error, m.to_addrs AS email_to
           FROM ticket_events e LEFT JOIN users u ON u.id = e.author_id LEFT JOIN contacts co ON co.id = e.author_contact_id
           LEFT JOIN LATERAL (SELECT status, last_error, to_addrs FROM email_messages
                               WHERE event_id = e.id AND direction = 'out' ORDER BY created_at DESC LIMIT 1) m ON true
          WHERE e.ticket_id = $1 ORDER BY e.id",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    let attachments = sqlx::query_as(
        "SELECT a.id, a.event_id, a.name, a.content_type, a.size, u.name AS uploaded_by_name, a.created_at
           FROM ticket_attachments a LEFT JOIN users u ON u.id = a.uploaded_by WHERE a.ticket_id = $1 ORDER BY a.created_at, a.name",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    let agents = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT {}, a.capabilities, a.reboot_pending,
                (SELECT count(*) FROM patches p WHERE p.agent_id = a.id AND p.state IN ('missing', 'failed') AND p.approval <> 'declined') AS missing_patches,
                coalesce((SELECT jsonb_agg(x) FROM (
                    SELECT al.id, al.title, al.severity, al.opened_at FROM alerts al WHERE al.agent_id = a.id AND al.resolved_at IS NULL
                     ORDER BY CASE al.severity WHEN 'critical' THEN 0 WHEN 'warning' THEN 1 ELSE 2 END, al.opened_at DESC LIMIT 3) x), '[]') AS alerts
           FROM ticket_agents ta JOIN agents a ON a.id = ta.agent_id JOIN sites s ON s.id = a.site_id JOIN clients c ON c.id = s.client_id
          WHERE ta.ticket_id = $1 AND ($2::uuid[] IS NULL OR c.id = ANY($2)) ORDER BY lower(a.hostname)",
        crate::api::agents::SUMMARY_COLS
    )))
    .bind(id)
    .bind(u.scope())
    .fetch_all(&st.db)
    .await?;
    let docs = sqlx::query_as(
        "SELECT d.id, d.title, coalesce(dc.name, '') AS category, d.updated_at, u.name AS updated_by_name
           FROM ticket_docs td JOIN client_docs d ON d.id = td.doc_id
           LEFT JOIN doc_categories dc ON dc.id = d.category_id LEFT JOIN users u ON u.id = d.updated_by
          WHERE td.ticket_id = $1 AND ($2::uuid[] IS NULL OR d.client_id = ANY($2)) ORDER BY lower(d.title), d.id",
    )
    .bind(id)
    .bind(u.scope())
    .fetch_all(&st.db)
    .await?;
    let statuses =
        sqlx::query_as("SELECT id, name, category, position, portal_label, color, sla_pause, is_default, require_resolution, require_time
               FROM board_statuses WHERE board_id = $1 ORDER BY position, name")
            .bind(ticket.board_id)
            .fetch_all(&st.db)
            .await?;
    let reply_to = ticket
        .contact_email
        .clone()
        .filter(|e| !e.is_empty())
        .or_else(|| Some(ticket.requester_email.clone()).filter(|e| !e.is_empty()));
    let csat: Option<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('email', email, 'sent_at', sent_at, 'rating', rating, 'comment', comment, 'answered_at', answered_at)
           FROM csat_surveys WHERE ticket_id = $1",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?;
    let (followers, following, children, contracts): (Value, bool, Value, Value) = sqlx::query_as(
        "SELECT coalesce((SELECT jsonb_agg(jsonb_build_object('id', u.id, 'name', u.name) ORDER BY lower(u.name))
                            FROM ticket_followers f JOIN users u ON u.id = f.user_id WHERE f.ticket_id = $1), '[]'),
                EXISTS (SELECT 1 FROM ticket_followers WHERE ticket_id = $1 AND user_id = $2),
                coalesce((SELECT jsonb_agg(jsonb_build_object('id', c.id, 'number', c.number, 'subject', c.subject, 'status_name', s.name,
                                                              'status_category', s.category, 'assignee_name', u.name) ORDER BY c.number)
                            FROM tickets c JOIN board_statuses s ON s.id = c.status_id LEFT JOIN users u ON u.id = c.assignee_id
                           WHERE c.parent_id = $1), '[]'),
                coalesce((SELECT jsonb_agg(jsonb_build_object('id', k.id, 'name', k.name) ORDER BY lower(k.name))
                            FROM contracts k WHERE k.client_id = $3 AND (k.end_date IS NULL OR k.end_date >= current_date OR k.id = $4)), '[]')",
    )
    .bind(id)
    .bind(u.id)
    .bind(ticket.client_id)
    .bind(ticket.contract_id)
    .fetch_one(&st.db)
    .await?;
    Ok(Json(TicketDetail { ticket, events, attachments, agents, docs, statuses, reply_to, csat, followers, following, children, contracts }))
}
