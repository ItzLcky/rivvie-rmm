//! The kanban board: one board's statuses as columns, in manual order (`board_rank`).
//!
//! A column's order is its cards' rank key: the rank set by dragging, or, for a card never
//! moved by hand, one derived from its last activity (newest first). Both live on one scale,
//! so a card dropped between two others takes the midpoint of their keys.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::AssertSqlSafe;
use uuid::Uuid;

use super::filters::{Arg, ListQuery, build, list_extra};
use super::update::{Patch, after_change, apply};
use super::{COLS, TicketRow, fetch};
use crate::auth::{Role, User};
use crate::error::{ApiError, ApiResult};
use crate::paging::{self, Page, PageQuery, Plan, SortKey};
use crate::state::AppState;

/// Never-moved cards sort by activity, newest first, below 1e12; dragged ones sit wherever
/// their rank puts them.
const RANK: &str = "coalesce(t.board_rank, 1e12 - extract(epoch FROM t.updated_at))";
const RANK_KEYS: &[SortKey] = &[SortKey { name: "rank", expr: RANK, ty: "float8" }];
/// The gap left above the top card and below the bottom one.
const STEP: f64 = 1024.0;

#[derive(Deserialize)]
pub struct KanbanQuery {
    board_id: Uuid,
    /// Only this column (to load more of it, with `after`).
    status_id: Option<Uuid>,
    after: Option<String>,
    /// Cards per column (default 50).
    limit: Option<i64>,
}

#[derive(Serialize)]
pub struct Column {
    status: Value,
    #[serde(flatten)]
    page: Page<TicketRow>,
}

/// `GET /tickets/kanban?board_id=…&<list filters>`: each status of the board with its first
/// cards and total. Merged tickets are left out.
pub async fn kanban(
    State(st): State<Arc<AppState>>,
    u: User,
    Query(k): Query<KanbanQuery>,
    Query(mut q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let board: Option<String> = sqlx::query_scalar("SELECT name FROM boards WHERE id = $1").bind(k.board_id).fetch_optional(&st.db).await?;
    let board = board.filter(|_| u.can_see_board(k.board_id)).ok_or(ApiError::NotFound("board"))?;
    let statuses: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id', id, 'name', name, 'category', category, 'color', color, 'position', position,
                                   'require_resolution', require_resolution, 'require_time', require_time)
           FROM board_statuses WHERE board_id = $1 AND ($2::uuid IS NULL OR id = $2) ORDER BY position, name",
    )
    .bind(k.board_id)
    .bind(k.status_id)
    .fetch_all(&st.db)
    .await?;
    // The board is the layout's; a status filter would empty columns, so the columns decide.
    q.board_id = Some(k.board_id.to_string());
    q.status_id = None;
    let mut w = build(&st, &u, &q).await?;
    w.and("t.merged_into IS NULL");
    let page = PageQuery { sort: Some("rank".into()), dir: Some("asc".into()), after: k.after.clone(), before: None, limit: Some(k.limit.unwrap_or(50)) };
    let mut columns = vec![];
    for s in statuses {
        let sid: Uuid = s["id"].as_str().and_then(|x| x.parse().ok()).ok_or_else(|| anyhow::anyhow!("status id"))?;
        let mut cw = w.clone();
        let n = cw.bind(Arg::Uuid(sid));
        cw.and(format!("t.status_id = {n}"));
        let plan = Plan::new(RANK_KEYS, ("rank", false), &page, "t.id", "uuid", cw.next())?;
        let filters = cw.sql();
        let sql = format!("SELECT {COLS}, {}, {} {filters} {} {} {}", list_extra(), plan.key_select, plan.keyset, plan.order, plan.limit_sql());
        let mut rows = sqlx::query_as_with::<_, TicketRow, _>(AssertSqlSafe(sql), cw.pg());
        if let Some((key, id)) = &plan.cursor {
            rows = rows.bind(key).bind(id);
        }
        let mut rows = rows.fetch_all(&st.db).await?;
        super::hide_parent(&st, &u, &mut rows).await?;
        let total: i64 = sqlx::query_scalar_with(AssertSqlSafe(paging::count_sql(&filters)), cw.pg()).fetch_one(&st.db).await?;
        columns.push(Column { status: s, page: plan.finish(rows, |r| (r.sort_key.clone(), r.id.to_string()), total) });
    }
    Ok(Json(json!({ "board": { "id": k.board_id, "name": board }, "columns": columns })))
}

#[derive(Deserialize)]
pub struct Move {
    /// The column it goes to; left out, it stays in its column.
    status_id: Option<Uuid>,
    /// The card now directly above it, and the one directly below (either may be left out at
    /// the ends of the column).
    above: Option<Uuid>,
    below: Option<Uuid>,
}

/// A card's rank between its new neighbours' keys.
fn rank_between(above: Option<f64>, below: Option<f64>) -> Option<f64> {
    match (above, below) {
        (Some(a), Some(b)) => Some((a + b) / 2.0),
        (Some(a), None) => Some(a + STEP),
        (None, Some(b)) => Some(b - STEP),
        (None, None) => None,
    }
}

/// `POST /tickets/{id}/move`: drop a card into a column and between two cards. A status
/// change is a normal change (on the timeline, held to the status's requirements: the error
/// names the `field`, `resolution` or `time`, so the board can ask for it).
pub async fn move_card(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<Move>) -> ApiResult<Json<TicketRow>> {
    u.require(Role::Technician)?;
    let cur = fetch(&st, &u, id).await?;
    if cur.merged_into.is_some() {
        return Err(ApiError::BadRequest("that ticket was merged into another".into()));
    }
    let status = b.status_id.unwrap_or(cur.status_id);
    let mut tx = st.db.begin().await?;
    sqlx::query("SELECT 1 FROM tickets WHERE id = $1 FOR UPDATE").bind(id).execute(&mut *tx).await?;
    let mut notify = None;
    if status != cur.status_id {
        notify = apply(&st, &u, &mut tx, &cur, &Patch { status_id: Some(status), ..Default::default() }).await?;
    }
    let mut above = neighbour(&mut tx, b.above, id, status, cur.board_id).await?;
    let mut below = neighbour(&mut tx, b.below, id, status, cur.board_id).await?;
    // No room between them (never-moved cards changed in one transaction share a key): give the
    // column explicit ranks in its current order, then look again.
    if let (Some(a), Some(z)) = (above, below)
        && (z - a).abs() < 1e-6
    {
        sqlx::query(AssertSqlSafe(format!(
            "UPDATE tickets u SET board_rank = r.n * {STEP}
               FROM (SELECT t.id, row_number() OVER (ORDER BY {RANK}, t.id) AS n FROM tickets t
                      WHERE t.board_id = $1 AND t.status_id = $2 AND t.merged_into IS NULL AND t.id <> $3) r
              WHERE u.id = r.id"
        )))
        .bind(cur.board_id)
        .bind(status)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        above = neighbour(&mut tx, b.above, id, status, cur.board_id).await?;
        below = neighbour(&mut tx, b.below, id, status, cur.board_id).await?;
    }
    sqlx::query("UPDATE tickets SET board_rank = $2 WHERE id = $1").bind(id).bind(rank_between(above, below)).execute(&mut *tx).await?;
    tx.commit().await?;
    after_change(&st, &u, id, notify).await;
    Ok(Json(fetch(&st, &u, id).await?))
}

/// A neighbour's rank key; none for one that has moved on since the board was drawn.
async fn neighbour(tx: &mut sqlx::PgConnection, other: Option<Uuid>, id: Uuid, status: Uuid, board: Uuid) -> sqlx::Result<Option<f64>> {
    let Some(o) = other.filter(|o| *o != id) else { return Ok(None) };
    sqlx::query_scalar(AssertSqlSafe(format!("SELECT {RANK} FROM tickets t WHERE t.id = $1 AND t.status_id = $2 AND t.board_id = $3")))
        .bind(o)
        .bind(status)
        .bind(board)
        .fetch_optional(&mut *tx)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks() {
        assert_eq!(rank_between(Some(10.0), Some(20.0)), Some(15.0));
        assert_eq!(rank_between(Some(10.0), None), Some(10.0 + STEP));
        assert_eq!(rank_between(None, Some(10.0)), Some(10.0 - STEP));
        assert_eq!(rank_between(None, None), None);
        // A dragged card lands among never-moved ones on the same scale.
        let activity = 1e12 - 1_764_000_000.0;
        let r = rank_between(Some(activity), Some(activity + 60.0)).unwrap();
        assert!(r > activity && r < activity + 60.0);
    }
}
