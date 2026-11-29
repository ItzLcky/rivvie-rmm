//! The ticket list, search, its groups and the views' counts. The filters are `filters.rs`.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::AssertSqlSafe;
use uuid::Uuid;

use super::filters::{ListQuery, SLA_NEXT, build, group_of, list_extra};
use super::{CATEGORY_RANK, COLS, TicketRow};
use crate::auth::User;
use crate::error::{ApiError, ApiResult};
use crate::paging::{self, Page, PageQuery, Plan, SortKey};
use crate::state::AppState;

pub(super) const SORT_KEYS: &[SortKey] = &[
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
    SortKey { name: "due_date", expr: "coalesce(t.due_at, 'infinity')", ty: "timestamptz" },
    SortKey { name: "follow_up", expr: "coalesce(t.follow_up_at, 'infinity')", ty: "timestamptz" },
    SortKey { name: "board", expr: "lower(b.name)", ty: "text" },
    SortKey { name: "team", expr: "lower(coalesce(tm.name, '~'))", ty: "text" },
    SortKey { name: "type", expr: "lower(coalesce(ty.name, '~'))", ty: "text" },
    SortKey { name: "category", expr: "lower(coalesce(concat_ws(' › ', cat3.name, cat2.name, cat.name), '~'))", ty: "text" },
    SortKey { name: "contact", expr: "lower(coalesce(co.name, nullif(t.requester_name, ''), t.requester_email))", ty: "text" },
    SortKey { name: "source", expr: "t.source", ty: "text" },
    SortKey { name: "logged", expr: "(SELECT coalesce(sum(te.minutes), 0) FROM time_entries te WHERE te.ticket_id = t.id)::bigint", ty: "bigint" },
];

// ---------------------------------------------------------------------------
// List
// ---------------------------------------------------------------------------

pub async fn list(
    State(st): State<Arc<AppState>>,
    u: User,
    Query(q): Query<ListQuery>,
    Query(page): Query<PageQuery>,
) -> ApiResult<Json<Page<TicketRow>>> {
    let w = build(&st, &u, &q).await?;
    let plan = Plan::new(SORT_KEYS, ("updated", true), &page, "t.id", "uuid", w.next())?;
    let filters = w.sql();
    let sql = format!("SELECT {COLS}, {}, {} {filters} {} {} {}", list_extra(), plan.key_select, plan.keyset, plan.order, plan.limit_sql());
    let mut rows = sqlx::query_as_with::<_, TicketRow, _>(AssertSqlSafe(sql), w.pg());
    if let Some((k, id)) = &plan.cursor {
        rows = rows.bind(k).bind(id);
    }
    let mut rows = rows.fetch_all(&st.db).await?;
    super::hide_parent(&st, &u, &mut rows).await?;
    let total: i64 = sqlx::query_scalar_with(AssertSqlSafe(paging::count_sql(&filters)), w.pg()).fetch_one(&st.db).await?;
    Ok(Json(plan.finish(rows, |r| (r.sort_key.clone(), r.id.to_string()), total)))
}

#[derive(Serialize, sqlx::FromRow)]
pub struct GroupRow {
    /// What `group_value` takes: an id, a priority, or `none`.
    value: String,
    label: String,
    count: i64,
}

/// `GET /tickets/groups?group=status&…`: the groups of the filtered list with their totals, in
/// display order. Each group's rows are the list with `group` and `group_value`.
pub async fn groups(State(st): State<Arc<AppState>>, u: User, Query(q): Query<ListQuery>) -> ApiResult<Json<Vec<GroupRow>>> {
    let name = q.group.as_deref().filter(|g| !g.is_empty()).ok_or_else(|| ApiError::BadRequest("group is required".into()))?;
    let g = group_of(name).ok_or_else(|| ApiError::BadRequest(format!("can't group by {name}")))?;
    let mut all = q.clone();
    all.group_value = None;
    let w = build(&st, &u, &all).await?;
    let sql = format!(
        "SELECT {key} AS value, min({label}) AS label, count(*) AS count {filters} GROUP BY 1 ORDER BY min({order}), lower(min({label})) LIMIT 200",
        key = g.key,
        label = g.label,
        order = g.order,
        filters = w.sql()
    );
    Ok(Json(sqlx::query_as_with(AssertSqlSafe(sql), w.pg()).fetch_all(&st.db).await?))
}

#[derive(Deserialize)]
pub struct SummaryQuery {
    client_id: Option<Uuid>,
}

/// Ticket counts for the sidebar and the views' rail, in one query: each built-in view's, and
/// each board's open tickets (`boards`, by id).
pub async fn summary(State(st): State<Arc<AppState>>, u: User, Query(q): Query<SummaryQuery>) -> ApiResult<Json<Value>> {
    let scope = crate::api::agents::narrow(&u, q.client_id)?;
    #[allow(clippy::type_complexity)]
    let (open, mine, unassigned, triage, waiting, team, breached, snoozed, following, due_soon, recent, boards): (
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        Value,
    ) = sqlx::query_as(AssertSqlSafe(format!(
        "WITH base AS (
             SELECT t.id, t.assignee_id, t.client_id, t.team_id, t.board_id, t.sla_breached, t.sla_paused_at, bs.category,
                    bs.category NOT IN ('resolved', 'closed') AS open, (t.follow_up_at IS NULL OR t.follow_up_at <= now()) AS awake,
                    {SLA_NEXT} AS sla_next
               FROM tickets t JOIN board_statuses bs ON bs.id = t.status_id
              WHERE ($1::uuid[] IS NULL OR t.client_id = ANY($1)) AND t.merged_into IS NULL AND {hidden}
                AND ($3::uuid IS NULL OR t.client_id = $3)
                AND (bs.category NOT IN ('resolved', 'closed') OR coalesce(t.closed_at, t.resolved_at, t.updated_at) > now() - interval '7 days'))
         SELECT count(*) FILTER (WHERE open AND awake),
                count(*) FILTER (WHERE open AND awake AND (assignee_id = $2
                                 OR EXISTS (SELECT 1 FROM ticket_assignees r WHERE r.ticket_id = base.id AND r.user_id = $2))),
                count(*) FILTER (WHERE open AND awake AND assignee_id IS NULL),
                count(*) FILTER (WHERE open AND client_id IS NULL),
                count(*) FILTER (WHERE open AND category IN ('waiting_client', 'waiting_vendor')),
                count(*) FILTER (WHERE open AND awake AND team_id IN (SELECT team_id FROM team_members WHERE user_id = $2)),
                count(*) FILTER (WHERE open AND cardinality(sla_breached) > 0),
                count(*) FILTER (WHERE open AND NOT awake),
                count(*) FILTER (WHERE open AND EXISTS (SELECT 1 FROM ticket_followers f WHERE f.ticket_id = base.id AND f.user_id = $2)),
                count(*) FILTER (WHERE open AND category <> 'waiting_client' AND sla_paused_at IS NULL AND sla_next < now() + interval '4 hours'),
                count(*) FILTER (WHERE NOT open),
                coalesce((SELECT jsonb_object_agg(board_id, n) FROM (SELECT board_id, count(*) AS n FROM base WHERE open AND awake GROUP BY board_id) x), '{{}}')
           FROM base",
        hidden = super::board_ok("t", 4)
    )))
    .bind(&scope)
    .bind(u.id)
    .bind(q.client_id)
    .bind(u.hidden_boards())
    .fetch_one(&st.db)
    .await?;
    Ok(Json(json!({
        "open": open, "mine": mine, "unassigned": unassigned, "triage": triage, "waiting": waiting, "team": team, "breached": breached,
        "snoozed": snoozed, "following": following, "due_soon": due_soon, "recent": recent, "boards": boards,
    })))
}
