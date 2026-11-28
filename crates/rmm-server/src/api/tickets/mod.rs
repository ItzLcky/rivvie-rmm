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
use serde_json::Value;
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
mod people;
mod update;
// Ticket rules (T3).
mod approvals;
mod pools;
mod recurring;
mod rules;
// Ticket views (T2).
mod export;
mod filters;
mod kanban;
mod reads;
mod tags;
// Ticket workspace (T4).
mod alert_notes;
mod presence;
mod workspace;
// Ticket portal and reports (T5).
mod catalog;
mod dashboard;
mod knowledge;

pub use bulk::*;
pub use create::*;
pub use detail::*;
pub use events::*;
pub use links::*;
pub use list::*;
pub use meta::*;
pub use people::*;
pub use update::*;
// Ticket rules (T3).
pub use approvals::*;
pub use pools::*;
pub use recurring::*;
pub use rules::*;
// Ticket views (T2).
pub use export::*;
pub use filters::*;
pub use kanban::*;
pub use reads::*;
pub use tags::*;
pub use alert_notes::*;
pub use presence::*;
pub use workspace::*;
// Ticket portal and reports (T5).
pub use catalog::*;
pub use dashboard::*;
pub use knowledge::*;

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
    category_id: Option<Uuid>,
    /// "Hardware › Printer › Toner": the category with its parents.
    category_name: Option<String>,
    parent_id: Option<Uuid>,
    parent_number: Option<i64>,
    parent_subject: Option<String>,
    child_count: i64,
    /// Children not yet resolved or closed.
    open_children: i64,
    due_at: Option<DateTime<Utc>>,
    follow_up_at: Option<DateTime<Utc>>,
    /// Snoozed: the follow-up time is in the future, so the open views leave it out.
    snoozed: bool,
    estimated_minutes: Option<i32>,
    /// Time logged on it, in minutes.
    minutes_logged: i64,
    contract_id: Option<Uuid>,
    contract_name: Option<String>,
    /// default, billable or no_charge.
    billing: String,
    resolution: String,
    cc: Vec<String>,
    reopens: i32,
    board_rank: Option<f64>,
    contact_vip: bool,
    /// Technicians working it besides the assignee: `[{id, name}]`.
    resources: Value,
    // Ticket views (T2).
    /// `[{id, name, color}]`.
    tags: Value,
    has_attachments: bool,
    /// The ticket's custom field values, by field id. (The detail's `custom_fields` lists them
    /// with their definitions.)
    field_values: Value,
    /// The list's markers (selected by the list, kanban and export only): the client wrote since
    /// the owner last looked; who wrote the last public message (`client` or `us`), and when.
    #[sqlx(default)]
    unread: bool,
    #[sqlx(default)]
    last_reply_by: Option<String>,
    #[sqlx(default)]
    last_reply_at: Option<DateTime<Utc>>,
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
     (SELECT rating FROM csat_surveys WHERE ticket_id = t.id) AS csat_rating,
     t.category_id, nullif(concat_ws(' › ', cat3.name, cat2.name, cat.name), '') AS category_name, t.parent_id, pt.number AS parent_number,
     pt.subject AS parent_subject, (SELECT count(*) FROM tickets ch WHERE ch.parent_id = t.id) AS child_count,
     (SELECT count(*) FROM tickets ch JOIN board_statuses chs ON chs.id = ch.status_id
       WHERE ch.parent_id = t.id AND ch.merged_into IS NULL AND chs.category NOT IN ('resolved', 'closed')) AS open_children,
     t.due_at, t.follow_up_at, coalesce(t.follow_up_at > now(), false) AS snoozed, t.estimated_minutes,
     (SELECT coalesce(sum(te.minutes), 0) FROM time_entries te WHERE te.ticket_id = t.id)::bigint AS minutes_logged,
     t.contract_id, ct.name AS contract_name, t.billing, t.resolution, t.cc, t.reopens, t.board_rank, coalesce(co.vip, false) AS contact_vip,
     coalesce((SELECT jsonb_agg(jsonb_build_object('id', ru.id, 'name', ru.name) ORDER BY lower(ru.name))
                 FROM ticket_assignees r JOIN users ru ON ru.id = r.user_id WHERE r.ticket_id = t.id), '[]') AS resources,
     coalesce((SELECT jsonb_agg(jsonb_build_object('id', tg.id, 'name', tg.name, 'color', tg.color) ORDER BY lower(tg.name))
                 FROM ticket_tags tt JOIN tags tg ON tg.id = tt.tag_id WHERE tt.ticket_id = t.id), '[]') AS tags,
     EXISTS (SELECT 1 FROM ticket_attachments ta WHERE ta.ticket_id = t.id) AS has_attachments,
     coalesce((SELECT jsonb_object_agg(v.field_id, v.value) FROM custom_field_values v WHERE v.ticket_id = t.id), '{}') AS field_values";
const FROM: &str = "FROM tickets t JOIN boards b ON b.id = t.board_id JOIN board_statuses bs ON bs.id = t.status_id
     LEFT JOIN clients c ON c.id = t.client_id LEFT JOIN sites si ON si.id = t.site_id LEFT JOIN contacts co ON co.id = t.contact_id
     LEFT JOIN ticket_types ty ON ty.id = t.type_id LEFT JOIN users ua ON ua.id = t.assignee_id
     LEFT JOIN tickets mt ON mt.id = t.merged_into LEFT JOIN teams tm ON tm.id = t.team_id
     LEFT JOIN ticket_categories cat ON cat.id = t.category_id LEFT JOIN ticket_categories cat2 ON cat2.id = cat.parent_id
     LEFT JOIN ticket_categories cat3 ON cat3.id = cat2.parent_id LEFT JOIN tickets pt ON pt.id = t.parent_id
     LEFT JOIN contracts ct ON ct.id = t.contract_id";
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

/// The category exists, isn't archived, and it and its parents allow the board.
async fn check_category(db: &mut PgConnection, category: Uuid, board: Uuid) -> ApiResult<()> {
    let row: Option<(bool, bool)> = sqlx::query_as(
        "WITH RECURSIVE path AS (
             SELECT id, parent_id, board_ids, archived FROM ticket_categories WHERE id = $1
             UNION ALL SELECT c.id, c.parent_id, c.board_ids, c.archived FROM ticket_categories c JOIN path p ON c.id = p.parent_id)
         SELECT bool_or(archived), bool_and(cardinality(board_ids) = 0 OR $2 = ANY(board_ids)) FROM path HAVING count(*) > 0",
    )
    .bind(category)
    .bind(board)
    .fetch_optional(&mut *db)
    .await?;
    match row {
        None => Err(ApiError::NotFound("category")),
        Some((true, _)) => Err(ApiError::BadRequest("that category is archived".into())),
        Some((_, false)) => Err(ApiError::BadRequest("that category isn't used on this board".into())),
        Some(_) => Ok(()),
    }
}

/// Whether the category (with its parents) may be used on the board; false for a missing one.
pub(crate) async fn category_allowed(db: &mut PgConnection, category: Uuid, board: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "WITH RECURSIVE path AS (
             SELECT id, parent_id, board_ids FROM ticket_categories WHERE id = $1
             UNION ALL SELECT c.id, c.parent_id, c.board_ids FROM ticket_categories c JOIN path p ON c.id = p.parent_id)
         SELECT coalesce(bool_and(cardinality(board_ids) = 0 OR $2 = ANY(board_ids)), false) FROM path",
    )
    .bind(category)
    .bind(board)
    .fetch_one(&mut *db)
    .await
}

/// One level of parent and child: `parent` is a visible, unmerged ticket of the same client that
/// isn't a child itself, and `child` (when it exists already) has no children of its own.
async fn check_parent(db: &mut PgConnection, u: &User, child: Option<Uuid>, parent: Uuid, client: Option<Uuid>) -> ApiResult<()> {
    if child == Some(parent) {
        return Err(ApiError::BadRequest("a ticket can't be its own parent".into()));
    }
    let row: Option<(Option<Uuid>, Option<Uuid>, Option<Uuid>)> =
        sqlx::query_as("SELECT client_id, parent_id, merged_into FROM tickets WHERE id = $1").bind(parent).fetch_optional(&mut *db).await?;
    let Some((pclient, pparent, merged)) = row else { return Err(ApiError::NotFound("parent ticket")) };
    match pclient {
        Some(c) if !u.can_see_client(c) => return Err(ApiError::NotFound("parent ticket")),
        None if u.scope().is_some() => return Err(ApiError::NotFound("parent ticket")),
        _ => {}
    }
    if merged.is_some() {
        return Err(ApiError::BadRequest("the parent ticket was merged into another".into()));
    }
    if pparent.is_some() {
        return Err(ApiError::BadRequest("the parent ticket is a child itself; tickets nest one level only".into()));
    }
    if pclient.is_some() && client.is_some() && pclient != client {
        return Err(ApiError::BadRequest("the parent ticket belongs to another client".into()));
    }
    if let Some(c) = child {
        let has: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM tickets WHERE parent_id = $1)").bind(c).fetch_one(&mut *db).await?;
        if has {
            return Err(ApiError::BadRequest("this ticket has children of its own; tickets nest one level only".into()));
        }
    }
    Ok(())
}

/// The contract is one of the client's.
async fn check_contract(db: &mut PgConnection, contract: Uuid, client: Option<Uuid>) -> ApiResult<()> {
    let c: Option<Uuid> = sqlx::query_scalar("SELECT client_id FROM contracts WHERE id = $1").bind(contract).fetch_optional(&mut *db).await?;
    match c {
        None => Err(ApiError::NotFound("contract")),
        Some(c) if Some(c) != client => Err(ApiError::BadRequest("the contract must be one of the ticket's client's".into())),
        Some(_) => Ok(()),
    }
}

fn check_billing(b: &str) -> ApiResult<()> {
    if !matches!(b, "default" | "billable" | "no_charge") {
        return Err(ApiError::BadRequest("billing must be default, billable or no_charge".into()));
    }
    Ok(())
}

fn check_estimate(m: Option<i32>) -> ApiResult<()> {
    if m.is_some_and(|m| !(0..=1_000_000).contains(&m)) {
        return Err(ApiError::BadRequest("estimated_minutes must be 0-1000000".into()));
    }
    Ok(())
}

fn clean_cc(list: &[String]) -> ApiResult<Vec<String>> {
    crate::tickets::clean_cc(list).map_err(ApiError::BadRequest)
}

/// Resource ids: deduplicated, at most 20, each an active technician who can see the client.
async fn check_resources(db: &mut PgConnection, ids: &[Uuid], client: Option<Uuid>) -> ApiResult<Vec<Uuid>> {
    let mut out: Vec<Uuid> = vec![];
    for id in ids {
        if !out.contains(id) {
            out.push(*id);
        }
    }
    if out.len() > 20 {
        return Err(ApiError::BadRequest("at most 20 resources".into()));
    }
    for id in &out {
        check_assignee(db, *id, client).await?;
    }
    Ok(out)
}
