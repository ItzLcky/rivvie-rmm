//! The service desk dashboard (T5, `/tickets/dashboard` in the app, a card on the home page, and
//! a wallboard): the open queue by status and board, incoming against resolved per day, ageing,
//! SLA attainment, unassigned work, each technician's load, the oldest tickets waiting on the
//! client, and satisfaction. Every figure is limited to the clients the user sees (and to one
//! client with `client_id`). Snoozed tickets aren't counted as open, as in the list.

use std::str::FromStr;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::AssertSqlSafe;
use uuid::Uuid;

use super::filters::SLA_NEXT;
use crate::auth::User;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct DashboardQuery {
    client_id: Option<Uuid>,
    /// Days of incoming against resolved: 7-90 (default 14).
    days: Option<i32>,
    /// The viewer's time zone for "today" and the daily buckets (default UTC).
    tz: Option<String>,
}

/// `$1` scope, `$2` the end of today in the viewer's zone, `$3` the hidden boards. The open, awake tickets with their
/// next SLA deadline and whether one was missed.
fn open_cte() -> String {
    format!(
        "WITH o AS (
             SELECT t.id, t.board_id, t.assignee_id, t.client_id, t.created_at, t.due_at, t.waiting_since, t.updated_at,
                    bs.id AS status_id, bs.name AS status_name, bs.category, bs.position,
                    CASE WHEN t.sla_paused_at IS NULL THEN {SLA_NEXT} END AS sla_due,
                    cardinality(t.sla_breached) > 0 AS breached
               FROM tickets t JOIN board_statuses bs ON bs.id = t.status_id
              WHERE t.merged_into IS NULL AND bs.category NOT IN ('resolved', 'closed') AND (t.follow_up_at IS NULL OR t.follow_up_at <= now())
                AND ($1::uuid[] IS NULL OR t.client_id = ANY($1)) AND NOT (t.board_id = ANY($3::uuid[]))
         ), m AS (
             SELECT o.*, (o.breached OR o.sla_due < now()) AS breaching,
                    (o.due_at < $2 OR o.sla_due < $2) AS due_today
               FROM o
         )"
    )
}

fn pct(n: i64, d: i64) -> Option<f64> {
    (d > 0).then(|| (n as f64 * 1000.0 / d as f64).round() / 10.0)
}

pub async fn dashboard(State(st): State<Arc<AppState>>, u: User, Query(q): Query<DashboardQuery>) -> ApiResult<Json<Value>> {
    let scope = crate::api::agents::narrow(&u, q.client_id)?;
    let days = q.days.unwrap_or(14);
    if !(7..=90).contains(&days) {
        return Err(ApiError::BadRequest("days must be 7-90".into()));
    }
    let tz = q.tz.as_deref().unwrap_or("UTC");
    if chrono_tz::Tz::from_str(tz).is_err() {
        return Err(ApiError::BadRequest("unknown time zone".into()));
    }
    let today: chrono::NaiveDate = sqlx::query_scalar("SELECT (now() AT TIME ZONE $1)::date").bind(tz).fetch_one(&st.db).await?;
    let end_of_today: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT (($1::date + 1)::timestamp AT TIME ZONE $2)").bind(today).bind(tz).fetch_one(&st.db).await?;
    let cte = open_cte();

    #[allow(clippy::type_complexity)]
    let (open, unassigned, breaching, due_today, waiting_client, age): (i64, i64, i64, i64, i64, Value) = sqlx::query_as(AssertSqlSafe(format!(
        "{cte}
         SELECT count(*), count(*) FILTER (WHERE assignee_id IS NULL), count(*) FILTER (WHERE breaching), count(*) FILTER (WHERE due_today),
                count(*) FILTER (WHERE category = 'waiting_client'),
                jsonb_build_object(
                    'under_1d', count(*) FILTER (WHERE created_at > now() - interval '1 day'),
                    '1_3d', count(*) FILTER (WHERE created_at <= now() - interval '1 day' AND created_at > now() - interval '3 days'),
                    '3_7d', count(*) FILTER (WHERE created_at <= now() - interval '3 days' AND created_at > now() - interval '7 days'),
                    '7_30d', count(*) FILTER (WHERE created_at <= now() - interval '7 days' AND created_at > now() - interval '30 days'),
                    'over_30d', count(*) FILTER (WHERE created_at <= now() - interval '30 days'))
           FROM m"
    )))
    .bind(&scope)
    .bind(end_of_today)
    .bind(u.hidden_boards())
    .fetch_one(&st.db)
    .await?;

    let (by_status, by_board, technicians, waiting): (Value, Value, Value, Value) = sqlx::query_as(AssertSqlSafe(format!(
        "{cte}
         SELECT
           coalesce((SELECT jsonb_agg(x ORDER BY x.rank, x.name) FROM (
               SELECT status_name AS name, category, count(*) AS count, min(array_position(ARRAY['new','open','waiting_client','waiting_vendor'], category)) AS rank
                 FROM m GROUP BY status_name, category) x), '[]'),
           coalesce((SELECT jsonb_agg(x ORDER BY x.position, lower(x.name)) FROM (
               SELECT b.id, b.name, b.position, count(m.id) AS open, count(m.id) FILTER (WHERE m.assignee_id IS NULL) AS unassigned,
                      count(m.id) FILTER (WHERE m.breaching) AS breaching
                 FROM boards b JOIN m ON m.board_id = b.id GROUP BY b.id) x), '[]'),
           coalesce((SELECT jsonb_agg(x ORDER BY x.open DESC, lower(x.name)) FROM (
               SELECT u.id, u.name, count(m.id) AS open, count(m.id) FILTER (WHERE m.due_today) AS due_today,
                      count(m.id) FILTER (WHERE m.breaching) AS breaching
                 FROM m JOIN users u ON u.id = m.assignee_id GROUP BY u.id ORDER BY count(m.id) DESC LIMIT 40) x), '[]'),
           coalesce((SELECT jsonb_agg(x ORDER BY x.since) FROM (
               SELECT m.id, t.number, t.subject, c.name AS client_name, coalesce(m.waiting_since, m.updated_at) AS since
                 FROM m JOIN tickets t ON t.id = m.id LEFT JOIN clients c ON c.id = t.client_id
                WHERE m.category = 'waiting_client' ORDER BY coalesce(m.waiting_since, m.updated_at) LIMIT 5) x), '[]')"
    )))
    .bind(&scope)
    .bind(end_of_today)
    .bind(u.hidden_boards())
    .fetch_one(&st.db)
    .await?;

    // Incoming against resolved, a row per day (in the viewer's zone).
    let daily: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(jsonb_build_object('day', d.day, 'opened', d.opened, 'resolved', d.resolved) ORDER BY d.day), '[]') FROM (
             SELECT g::date AS day,
                    (SELECT count(*) FROM tickets t WHERE t.merged_into IS NULL AND ($1::uuid[] IS NULL OR t.client_id = ANY($1))
                        AND NOT (t.board_id = ANY($5)) AND (t.created_at AT TIME ZONE $3)::date = g::date) AS opened,
                    (SELECT count(*) FROM tickets t WHERE t.merged_into IS NULL AND ($1::uuid[] IS NULL OR t.client_id = ANY($1))
                        AND NOT (t.board_id = ANY($5)) AND (t.resolved_at AT TIME ZONE $3)::date = g::date) AS resolved
               FROM generate_series($2::date - ($4 - 1), $2::date, interval '1 day') g) d",
    )
    .bind(&scope)
    .bind(today)
    .bind(tz)
    .bind(days)
    .bind(u.hidden_boards())
    .fetch_one(&st.db)
    .await?;

    // SLA attainment and satisfaction over the last 30 days.
    #[allow(clippy::type_complexity)]
    let (respond_met, respond_total, resolve_met, resolve_total, good, bad): (i64, i64, i64, i64, i64, i64) = sqlx::query_as(
        "WITH t AS (SELECT t.* FROM tickets t WHERE t.merged_into IS NULL AND ($1::uuid[] IS NULL OR t.client_id = ANY($1))
                       AND NOT (t.board_id = ANY($2)))
         SELECT
            (SELECT count(*) FROM t WHERE respond_by IS NOT NULL AND first_response_at IS NOT NULL AND first_response_at <= respond_by
                AND created_at > now() - interval '30 days'),
            (SELECT count(*) FROM t WHERE respond_by IS NOT NULL AND (first_response_at IS NOT NULL OR respond_by < now())
                AND created_at > now() - interval '30 days'),
            (SELECT count(*) FROM t WHERE resolve_by IS NOT NULL AND resolved_at <= resolve_by AND resolved_at > now() - interval '30 days'),
            (SELECT count(*) FROM t WHERE resolve_by IS NOT NULL AND resolved_at > now() - interval '30 days'),
            (SELECT count(*) FROM csat_surveys c JOIN t ON t.id = c.ticket_id WHERE c.rating = 'good' AND c.answered_at > now() - interval '30 days'),
            (SELECT count(*) FROM csat_surveys c JOIN t ON t.id = c.ticket_id WHERE c.rating = 'bad' AND c.answered_at > now() - interval '30 days')",
    )
    .bind(&scope)
    .bind(u.hidden_boards())
    .fetch_one(&st.db)
    .await?;

    Ok(Json(json!({
        "generated_at": chrono::Utc::now(),
        "today": today,
        "open": open, "unassigned": unassigned, "breaching": breaching, "due_today": due_today, "waiting_client": waiting_client,
        "ageing": age,
        "by_status": by_status, "by_board": by_board, "technicians": technicians, "waiting": waiting,
        "daily": daily,
        "sla": {
            "respond": { "met": respond_met, "total": respond_total, "pct": pct(respond_met, respond_total) },
            "resolve": { "met": resolve_met, "total": resolve_total, "pct": pct(resolve_met, resolve_total) },
        },
        "csat": { "good": good, "bad": bad, "pct": pct(good, good + bad) },
    })))
}
