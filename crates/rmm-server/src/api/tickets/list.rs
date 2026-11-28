//! The ticket list, search and the views' counts.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::AssertSqlSafe;
use uuid::Uuid;

use super::{CATEGORY_RANK, COLS, FROM, TicketRow, VISIBLE};
use crate::auth::User;
use crate::error::{ApiError, ApiResult};
use crate::paging::{self, Page, PageQuery, Plan, SortKey};
use crate::state::AppState;

const SORT_KEYS: &[SortKey] = &[
    SortKey { name: "updated", expr: "t.updated_at", ty: "timestamptz" },
    SortKey { name: "created", expr: "t.created_at", ty: "timestamptz" },
    SortKey { name: "number", expr: "t.number", ty: "bigint" },
    SortKey { name: "priority", expr: "t.priority", ty: "smallint" },
    SortKey { name: "subject", expr: "lower(t.subject)", ty: "text" },
    SortKey { name: "status", expr: CATEGORY_RANK, ty: "int" },
    SortKey { name: "assignee", expr: "lower(coalesce(ua.name, '~'))", ty: "text" },
    SortKey { name: "client", expr: "lower(coalesce(c.name, ''))", ty: "text" },
    // Tickets without a running deadline sort last.
    SortKey {
        name: "due",
        expr: "coalesce(CASE WHEN bs.category IN ('resolved', 'closed') OR t.sla_paused_at IS NOT NULL THEN NULL
                   ELSE least(CASE WHEN t.first_response_at IS NULL THEN t.respond_by END,
                              CASE WHEN t.first_response_at IS NOT NULL THEN t.update_by END, t.resolve_by) END, 'infinity')",
        ty: "timestamptz",
    },
];

// ---------------------------------------------------------------------------
// List
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct ListQuery {
    /// open (default), mine, unassigned, waiting, triage, done, all
    view: Option<String>,
    board_id: Option<Uuid>,
    status_id: Option<Uuid>,
    /// Comma-separated 1-4.
    priority: Option<String>,
    /// A user id, or `none`.
    assignee: Option<String>,
    client_id: Option<Uuid>,
    contact_id: Option<Uuid>,
    agent_id: Option<Uuid>,
    /// Ticket number (`T-10423` or `10423`), or words from the subject, timeline and contact.
    q: Option<String>,
    /// A team id, or `none`.
    team: Option<String>,
    /// `1`: include snoozed tickets (a follow-up time in the future) in the open views.
    snoozed: Option<String>,
    /// Only the children of this ticket.
    parent_id: Option<Uuid>,
    /// Only this category and the ones below it.
    category_id: Option<Uuid>,
}

/// Snoozed tickets are left out of the views of work to do.
const AWAKE: &str = "(t.follow_up_at IS NULL OR t.follow_up_at <= now())";
/// Owner or resource.
const MINE: &str = "(t.assignee_id = $10 OR EXISTS (SELECT 1 FROM ticket_assignees r WHERE r.ticket_id = t.id AND r.user_id = $10))";

pub async fn list(
    State(st): State<Arc<AppState>>,
    u: User,
    Query(q): Query<ListQuery>,
    Query(page): Query<PageQuery>,
) -> ApiResult<Json<Page<TicketRow>>> {
    let plan = Plan::new(SORT_KEYS, ("updated", true), &page, "t.id", "uuid", 15)?;
    let view = q.view.as_deref().unwrap_or("open");
    let include_snoozed = matches!(q.snoozed.as_deref(), Some("1" | "true"));
    let awake = if include_snoozed { "true" } else { AWAKE };
    let open = "t.merged_into IS NULL AND bs.category NOT IN ('resolved', 'closed')";
    let view_sql = match view {
        "open" => format!("{open} AND {awake}"),
        "mine" => format!("{open} AND {awake} AND {MINE}"),
        "unassigned" => format!("{open} AND {awake} AND t.assignee_id IS NULL"),
        "waiting" => "bs.category IN ('waiting_client', 'waiting_vendor')".into(),
        "triage" => format!("t.client_id IS NULL AND {open}"),
        "team" => format!("{open} AND {awake} AND t.team_id IN (SELECT team_id FROM team_members WHERE user_id = $10)"),
        "breached" => format!("{open} AND cardinality(t.sla_breached) > 0"),
        "due_soon" => "t.merged_into IS NULL AND bs.category NOT IN ('resolved', 'closed', 'waiting_client') AND t.sla_paused_at IS NULL
                       AND least(CASE WHEN t.first_response_at IS NULL THEN t.respond_by END,
                                 CASE WHEN t.first_response_at IS NOT NULL THEN t.update_by END, t.resolve_by) < now() + interval '4 hours'"
            .into(),
        "snoozed" => format!("{open} AND t.follow_up_at > now()"),
        "following" => format!("{open} AND EXISTS (SELECT 1 FROM ticket_followers f WHERE f.ticket_id = t.id AND f.user_id = $10)"),
        "done" => "bs.category IN ('resolved', 'closed')".into(),
        "approvals" => "EXISTS (SELECT 1 FROM ticket_approvals ap WHERE ap.ticket_id = t.id AND ap.state = 'pending' AND ap.asked_at IS NOT NULL AND ap.user_id = $10)".into(),
        "all" => "true".into(),
        other => return Err(ApiError::BadRequest(format!("unknown view {other}"))),
    };
    let priorities: Option<Vec<i16>> = q
        .priority
        .as_deref()
        .filter(|p| !p.is_empty())
        .map(|p| p.split(',').map(|x| x.trim().parse::<i16>().map_err(|_| ApiError::BadRequest("priority must be 1-4".into()))).collect())
        .transpose()?;
    let (assignee, unassigned) = match q.assignee.as_deref() {
        None | Some("") => (None, false),
        Some("none") => (None, true),
        Some("me") => (Some(u.id), false),
        Some(id) => (Some(id.parse::<Uuid>().map_err(|_| ApiError::BadRequest("assignee must be a user id, me or none".into()))?), false),
    };
    let search = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(200).collect::<String>());
    let number: Option<i64> = search.as_deref().and_then(|s| s.trim_start_matches(['T', 't']).trim_start_matches('-').parse().ok());
    let (team, no_team) = match q.team.as_deref() {
        None | Some("") => (None, false),
        Some("none") => (None, true),
        Some(id) => (Some(id.parse::<Uuid>().map_err(|_| ApiError::BadRequest("team must be a team id or none".into()))?), false),
    };
    let filters = format!(
        "{FROM}
          WHERE {VISIBLE} AND ({view_sql})
            AND ($2::uuid IS NULL OR t.board_id = $2)
            AND ($3::uuid IS NULL OR t.status_id = $3)
            AND ($4::smallint[] IS NULL OR t.priority = ANY($4))
            AND ($5::uuid IS NULL OR t.assignee_id = $5) AND (NOT $6 OR t.assignee_id IS NULL)
            AND ($7::uuid IS NULL OR t.client_id = $7)
            AND ($8::uuid IS NULL OR t.contact_id = $8)
            AND ($9::uuid IS NULL OR EXISTS (SELECT 1 FROM ticket_agents ta WHERE ta.ticket_id = t.id AND ta.agent_id = $9))
            AND ($11::text IS NULL OR t.number = $12 OR t.search @@ websearch_to_tsquery('simple', $11)
                 OR t.subject ILIKE '%' || $11 || '%')
            AND ($13::uuid IS NULL OR t.team_id = $13) AND (NOT $14 OR t.team_id IS NULL)
            AND ($15::uuid IS NULL OR t.parent_id = $15)
            AND ($16::uuid IS NULL OR t.category_id IN (
                 WITH RECURSIVE sub AS (SELECT id FROM ticket_categories WHERE id = $16
                                        UNION ALL SELECT c.id FROM ticket_categories c JOIN sub ON c.parent_id = sub.id)
                 SELECT id FROM sub))"
    );
    macro_rules! bind_filters {
        ($query:expr) => {
            $query
                .bind(u.scope())
                .bind(q.board_id)
                .bind(q.status_id)
                .bind(&priorities)
                .bind(assignee)
                .bind(unassigned)
                .bind(q.client_id)
                .bind(q.contact_id)
                .bind(q.agent_id)
                .bind(u.id)
                .bind(&search)
                .bind(number)
                .bind(team)
                .bind(no_team)
                .bind(q.parent_id)
                .bind(q.category_id)
        };
    }
    let sql = format!("SELECT {COLS}, {} {filters} {} {} {}", plan.key_select, plan.keyset, plan.order, plan.limit_sql());
    let mut rows = bind_filters!(sqlx::query_as::<_, TicketRow>(AssertSqlSafe(sql)));
    if let Some((k, id)) = &plan.cursor {
        rows = rows.bind(k).bind(id);
    }
    let rows = rows.fetch_all(&st.db).await?;
    let total: i64 = bind_filters!(sqlx::query_scalar(AssertSqlSafe(paging::count_sql(&filters)))).fetch_one(&st.db).await?;
    Ok(Json(plan.finish(rows, |r| (r.sort_key.clone(), r.id.to_string()), total)))
}

#[derive(Deserialize)]
pub struct SummaryQuery {
    client_id: Option<Uuid>,
}

/// Open ticket counts for the sidebar and the views' tabs.
pub async fn summary(State(st): State<Arc<AppState>>, u: User, Query(q): Query<SummaryQuery>) -> ApiResult<Json<Value>> {
    let scope = crate::api::agents::narrow(&u, q.client_id)?;
    #[allow(clippy::type_complexity)]
    let (open, mine, unassigned, triage, waiting, team, breached, snoozed, following): (i64, i64, i64, i64, i64, i64, i64, i64, i64) =
        sqlx::query_as(
            "SELECT count(*) FILTER (WHERE awake),
                    count(*) FILTER (WHERE awake AND (t.assignee_id = $2
                                     OR EXISTS (SELECT 1 FROM ticket_assignees r WHERE r.ticket_id = t.id AND r.user_id = $2))),
                    count(*) FILTER (WHERE awake AND t.assignee_id IS NULL),
                    count(*) FILTER (WHERE t.client_id IS NULL),
                    count(*) FILTER (WHERE bs.category IN ('waiting_client', 'waiting_vendor')),
                    count(*) FILTER (WHERE awake AND t.team_id IN (SELECT team_id FROM team_members WHERE user_id = $2)),
                    count(*) FILTER (WHERE cardinality(t.sla_breached) > 0),
                    count(*) FILTER (WHERE NOT awake),
                    count(*) FILTER (WHERE EXISTS (SELECT 1 FROM ticket_followers f WHERE f.ticket_id = t.id AND f.user_id = $2))
               FROM tickets t JOIN board_statuses bs ON bs.id = t.status_id
                    CROSS JOIN LATERAL (SELECT t.follow_up_at IS NULL OR t.follow_up_at <= now() AS awake) a
              WHERE ($1::uuid[] IS NULL OR t.client_id = ANY($1)) AND t.merged_into IS NULL
                AND bs.category NOT IN ('resolved', 'closed')
                AND ($3::uuid IS NULL OR t.client_id = $3)",
        )
        .bind(&scope)
        .bind(u.id)
        .bind(q.client_id)
        .fetch_one(&st.db)
        .await?;
    Ok(Json(json!({
        "open": open, "mine": mine, "unassigned": unassigned, "triage": triage, "waiting": waiting, "team": team, "breached": breached,
        "snoozed": snoozed, "following": following,
    })))
}
