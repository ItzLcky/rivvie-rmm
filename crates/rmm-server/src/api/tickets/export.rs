//! The list as CSV: every ticket matching the filters, or the selected ones.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::AssertSqlSafe;
use uuid::Uuid;

use super::filters::{Arg, ListQuery, Where, build, list_extra};
use super::list::SORT_KEYS;
use super::{COLS, TicketRow};
use crate::auth::{self, Role, User};
use crate::error::{ApiError, ApiResult};
use crate::paging::{PageQuery, Plan};
use crate::state::AppState;

/// Rows in one export.
const EXPORT_MAX: i64 = 10_000;

const HEADER: &[&str] = &[
    "Number", "Subject", "Client", "Site", "Contact", "Board", "Status", "Status category", "Priority", "Type", "Category", "Owner",
    "Resources", "Team", "Source", "Tags", "Created", "Updated", "Resolved", "Due", "SLA due", "Estimate (min)", "Logged (min)",
    "Last reply by",
];

/// One CSV field: quoted when it must be, and a leading `= + - @` (or tab, CR) defused so a
/// spreadsheet doesn't run it as a formula.
fn cell(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() };
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}

fn time(t: Option<DateTime<Utc>>) -> String {
    t.map(|t| t.format("%Y-%m-%d %H:%M:%SZ").to_string()).unwrap_or_default()
}

fn names(v: &Value) -> String {
    v.as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str()).collect::<Vec<_>>().join("; ")).unwrap_or_default()
}

fn line(t: &TicketRow) -> String {
    let fields = [
        format!("T-{}", t.number),
        t.subject.clone(),
        t.client_name.clone().unwrap_or_else(|| "Triage".into()),
        t.site_name.clone().unwrap_or_default(),
        t.contact_name.clone().unwrap_or_else(|| if t.requester_name.is_empty() { t.requester_email.clone() } else { t.requester_name.clone() }),
        t.board_name.clone(),
        t.status_name.clone(),
        t.status_category.clone(),
        format!("P{}", t.priority),
        t.type_name.clone().unwrap_or_default(),
        t.category_name.clone().unwrap_or_default(),
        t.assignee_name.clone().unwrap_or_default(),
        names(&t.resources),
        t.team_name.clone().unwrap_or_default(),
        t.source.clone(),
        names(&t.tags),
        time(Some(t.created_at)),
        time(Some(t.updated_at)),
        time(t.resolved_at.or(t.closed_at)),
        time(t.due_at),
        time(t.sla_due),
        t.estimated_minutes.map(|m| m.to_string()).unwrap_or_default(),
        t.minutes_logged.to_string(),
        t.last_reply_by.clone().unwrap_or_default(),
    ];
    let mut s = fields.iter().map(|f| cell(f)).collect::<Vec<_>>().join(",");
    s.push_str("\r\n");
    s
}

async fn csv(st: &AppState, u: &User, w: Where, page: &PageQuery, what: Value) -> ApiResult<Response> {
    let plan = Plan::new(SORT_KEYS, ("updated", true), page, "t.id", "uuid", w.next())?;
    let sql = format!("SELECT {COLS}, {}, {} {} {} LIMIT {EXPORT_MAX}", list_extra(), plan.key_select, w.sql(), plan.order);
    let rows: Vec<TicketRow> = sqlx::query_as_with(AssertSqlSafe(sql), w.pg()).fetch_all(&st.db).await?;
    let mut body = HEADER.join(",");
    body.push_str("\r\n");
    for r in &rows {
        body.push_str(&line(r));
    }
    auth::audit(&st.db, Some(u.id), "ticket.export", None, json!({ "tickets": rows.len(), "of": what })).await;
    let name = format!("tickets-{}.csv", Utc::now().format("%Y%m%d-%H%M%S"));
    let mut res = body.into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/csv; charset=utf-8"));
    h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")).map_err(anyhow::Error::from)?);
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    Ok(res)
}

/// `GET /tickets/export?<list filters>&sort=&dir=`: the matching tickets (up to 10,000), in
/// the list's order.
pub async fn export(State(st): State<Arc<AppState>>, u: User, Query(q): Query<ListQuery>, Query(page): Query<PageQuery>) -> ApiResult<Response> {
    u.require(Role::Technician)?;
    let w = build(&st, &u, &q).await?;
    let page = PageQuery { after: None, before: None, ..page };
    csv(&st, &u, w, &page, json!("matching")).await
}

#[derive(Deserialize)]
pub struct ExportIds {
    ids: Vec<Uuid>,
}

/// `POST /tickets/export {ids}`: the selected tickets (those the user can see).
pub async fn export_selected(State(st): State<Arc<AppState>>, u: User, Json(b): Json<ExportIds>) -> ApiResult<Response> {
    u.require(Role::Technician)?;
    if b.ids.is_empty() || b.ids.len() as i64 > EXPORT_MAX {
        return Err(ApiError::BadRequest(format!("pick 1-{EXPORT_MAX} tickets")));
    }
    let q = ListQuery { view: Some("all".into()), ..Default::default() };
    let mut w = build(&st, &u, &q).await?;
    let n = w.bind(Arg::Uuids(b.ids));
    w.and(format!("t.id = ANY({n})"));
    csv(&st, &u, w, &PageQuery::default(), json!("selected")).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_are_quoted_and_defused() {
        assert_eq!(cell("plain"), "plain");
        assert_eq!(cell("a,b"), "\"a,b\"");
        assert_eq!(cell("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(cell("two\nlines"), "\"two\nlines\"");
        assert_eq!(cell("=HYPERLINK(\"x\")"), "\"'=HYPERLINK(\"\"x\"\")\"");
        assert_eq!(cell("-1"), "'-1");
        assert_eq!(cell("@SUM(A1)"), "'@SUM(A1)");
        assert_eq!(names(&json!([{ "name": "A" }, { "name": "B" }])), "A; B");
    }
}
