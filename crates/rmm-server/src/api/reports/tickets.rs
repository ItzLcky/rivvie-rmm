//! Ticket analysis (T5): ageing of the open queue by board, tickets by category and by type,
//! reopen rate, first-contact resolution, first response and resolution percentiles,
//! technician performance, and the contacts and devices with the most tickets. As JSON for the
//! page, CSV for one table, a PDF, and on a schedule (`Kind::Tickets`).
//!
//! First-contact resolution: a ticket resolved in the period with at most one public reply from
//! us and never reopened (alert tickets don't count either way).

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Range, Rendered, file_part, mins, pct, period, range};
use crate::auth::User;
use crate::error::{ApiError, ApiResult};
use crate::pdf::Block;
use crate::state::AppState;

/// `$1` scope, `$2` client, `$3` from, `$4` to (inclusive), `$5` the restricted boards the user
/// may not see: the tickets the report reads, with
/// the counts it needs per ticket.
const BASE: &str = "WITH t AS (
    SELECT t.*, bs.category AS status_category,
           (SELECT count(*) FROM ticket_events e WHERE e.ticket_id = t.id AND e.kind = 'reply' AND e.public AND e.author_id IS NOT NULL) AS replies
      FROM tickets t JOIN board_statuses bs ON bs.id = t.status_id
     WHERE t.merged_into IS NULL AND ($1::uuid[] IS NULL OR t.client_id = ANY($1)) AND ($2::uuid IS NULL OR t.client_id = $2)
       AND NOT (t.board_id = ANY($5::uuid[]))
       AND (bs.category NOT IN ('resolved', 'closed') OR t.created_at < $4::date + 1 AND coalesce(t.resolved_at, t.closed_at, t.created_at) >= $3)
), r AS (
    SELECT * FROM t WHERE resolved_at >= $3 AND resolved_at < $4::date + 1
), c AS (
    SELECT * FROM t WHERE created_at >= $3 AND created_at < $4::date + 1
)";

/// Resolved in the period with one reply at most and no reopen (not an alert).
const FCR: &str = "(source <> 'alert' AND reopens = 0 AND replies <= 1)";

#[derive(Deserialize)]
pub struct TicketsQuery {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    client_id: Option<Uuid>,
    /// json (default), csv (with `table`) or pdf.
    format: Option<String>,
    /// For CSV: categories, types, ageing, technicians, contacts or devices.
    table: Option<String>,
}

/// The report as `u` may see it.
pub(crate) async fn build_tickets(st: &AppState, u: &User, client: Option<Uuid>, from: NaiveDate, to: NaiveDate) -> ApiResult<Value> {
    if let Some(c) = client {
        crate::api::access::client(u, c)?;
    }
    let scope = u.scope().map(<[Uuid]>::to_vec);
    let hidden = u.hidden_boards().to_vec();
    let one = |sql: String| {
        let (scope, hidden) = (scope.clone(), hidden.clone());
        async move {
            sqlx::query_scalar::<_, Value>(sqlx::AssertSqlSafe(format!("{BASE} {sql}")))
                .bind(scope)
                .bind(client)
                .bind(from)
                .bind(to)
                .bind(hidden)
                .fetch_one(&st.db)
                .await
        }
    };

    let summary: Value = one(format!(
        "SELECT jsonb_build_object(
            'opened', (SELECT count(*) FROM c),
            'resolved', (SELECT count(*) FROM r),
            'reopened', (SELECT count(*) FROM r WHERE reopens > 0),
            'fcr_eligible', (SELECT count(*) FROM r WHERE source <> 'alert'),
            'fcr', (SELECT count(*) FROM r WHERE {FCR}),
            'first_response', (SELECT to_jsonb(percentile_cont(ARRAY[0.5, 0.75, 0.9]) WITHIN GROUP (ORDER BY extract(epoch FROM first_response_at - created_at) / 60))
                                 FROM c WHERE first_response_at IS NOT NULL),
            'resolution', (SELECT to_jsonb(percentile_cont(ARRAY[0.5, 0.75, 0.9]) WITHIN GROUP (ORDER BY extract(epoch FROM resolved_at - created_at) / 60)) FROM r))"
    ))
    .await?;

    let by = |label: &str, join: &str| {
        format!(
            "SELECT coalesce(jsonb_agg(x ORDER BY x.opened DESC, x.resolved DESC, x.name), '[]') FROM (
                 SELECT {label} AS name,
                        count(*) FILTER (WHERE t.created_at >= $3 AND t.created_at < $4::date + 1) AS opened,
                        count(*) FILTER (WHERE t.resolved_at >= $3 AND t.resolved_at < $4::date + 1) AS resolved,
                        count(*) FILTER (WHERE t.resolved_at >= $3 AND t.resolved_at < $4::date + 1 AND t.reopens > 0) AS reopened,
                        round((percentile_cont(0.5) WITHIN GROUP (ORDER BY extract(epoch FROM t.resolved_at - t.created_at) / 60)
                               FILTER (WHERE t.resolved_at >= $3 AND t.resolved_at < $4::date + 1))::numeric) AS median_resolution_mins
                   FROM t {join}
                  WHERE (t.created_at >= $3 AND t.created_at < $4::date + 1) OR (t.resolved_at >= $3 AND t.resolved_at < $4::date + 1)
                  GROUP BY 1 LIMIT 100) x"
        )
    };
    let categories: Value = one(by(
        "coalesce(nullif(concat_ws(' › ', c3.name, c2.name, cat.name), ''), 'No category')",
        "LEFT JOIN ticket_categories cat ON cat.id = t.category_id LEFT JOIN ticket_categories c2 ON c2.id = cat.parent_id
         LEFT JOIN ticket_categories c3 ON c3.id = c2.parent_id",
    ))
    .await?;
    let types: Value = one(by("coalesce(ty.name, 'No type')", "LEFT JOIN ticket_types ty ON ty.id = t.type_id")).await?;

    let ageing: Value = one("SELECT coalesce(jsonb_agg(x ORDER BY x.position, lower(x.name)), '[]') FROM (
            SELECT b.name, b.position, count(*) AS open,
                   count(*) FILTER (WHERE t.created_at > now() - interval '1 day') AS under_1d,
                   count(*) FILTER (WHERE t.created_at <= now() - interval '1 day' AND t.created_at > now() - interval '3 days') AS \"1_3d\",
                   count(*) FILTER (WHERE t.created_at <= now() - interval '3 days' AND t.created_at > now() - interval '7 days') AS \"3_7d\",
                   count(*) FILTER (WHERE t.created_at <= now() - interval '7 days' AND t.created_at > now() - interval '30 days') AS \"7_30d\",
                   count(*) FILTER (WHERE t.created_at <= now() - interval '30 days') AS over_30d
              FROM t JOIN boards b ON b.id = t.board_id WHERE t.status_category NOT IN ('resolved', 'closed') GROUP BY b.id) x"
        .to_string())
    .await?;

    let technicians: Value = one(format!(
        "SELECT coalesce(jsonb_agg(x ORDER BY x.resolved DESC, lower(x.name)), '[]') FROM (
             SELECT u.name,
                    (SELECT count(*) FROM c WHERE c.assignee_id = u.id) AS opened,
                    (SELECT count(*) FROM r WHERE r.assignee_id = u.id) AS resolved,
                    (SELECT count(*) FROM t WHERE t.assignee_id = u.id AND t.status_category NOT IN ('resolved', 'closed')) AS open_now,
                    (SELECT round((percentile_cont(0.5) WITHIN GROUP (ORDER BY extract(epoch FROM c.first_response_at - c.created_at) / 60))::numeric)
                       FROM c WHERE c.assignee_id = u.id AND c.first_response_at IS NOT NULL) AS median_first_response_mins,
                    (SELECT round((percentile_cont(0.5) WITHIN GROUP (ORDER BY extract(epoch FROM r.resolved_at - r.created_at) / 60))::numeric)
                       FROM r WHERE r.assignee_id = u.id) AS median_resolution_mins,
                    (SELECT count(*) FROM r WHERE r.assignee_id = u.id AND {FCR}) AS fcr,
                    (SELECT count(*) FROM r WHERE r.assignee_id = u.id AND r.source <> 'alert') AS fcr_eligible,
                    (SELECT count(*) FROM r WHERE r.assignee_id = u.id AND r.reopens > 0) AS reopened,
                    (SELECT count(*) FROM r WHERE r.assignee_id = u.id AND r.resolve_by IS NOT NULL AND r.resolved_at <= r.resolve_by) AS sla_met,
                    (SELECT count(*) FROM r WHERE r.assignee_id = u.id AND r.resolve_by IS NOT NULL) AS sla_total,
                    (SELECT count(*) FROM csat_surveys s JOIN t ON t.id = s.ticket_id
                      WHERE t.assignee_id = u.id AND s.rating = 'good' AND s.answered_at >= $3 AND s.answered_at < $4::date + 1) AS csat_good,
                    (SELECT count(*) FROM csat_surveys s JOIN t ON t.id = s.ticket_id
                      WHERE t.assignee_id = u.id AND s.rating = 'bad' AND s.answered_at >= $3 AND s.answered_at < $4::date + 1) AS csat_bad,
                    (SELECT coalesce(sum(te.minutes), 0) FROM time_entries te JOIN t ON t.id = te.ticket_id
                      WHERE te.user_id = u.id AND te.started_at >= $3 AND te.started_at < $4::date + 1) AS minutes_logged
               FROM users u
              WHERE u.id IN (SELECT assignee_id FROM t WHERE assignee_id IS NOT NULL)
                AND (EXISTS (SELECT 1 FROM c WHERE c.assignee_id = u.id) OR EXISTS (SELECT 1 FROM r WHERE r.assignee_id = u.id)
                     OR EXISTS (SELECT 1 FROM t WHERE t.assignee_id = u.id AND t.status_category NOT IN ('resolved', 'closed')))
              LIMIT 200) x"
    ))
    .await?;

    let contacts: Value = one("SELECT coalesce(jsonb_agg(x ORDER BY x.tickets DESC, lower(x.name)), '[]') FROM (
            SELECT co.name, cl.name AS client_name, count(*) AS tickets,
                   count(*) FILTER (WHERE c.status_category NOT IN ('resolved', 'closed')) AS open_now
              FROM c JOIN contacts co ON co.id = c.contact_id JOIN clients cl ON cl.id = co.client_id
             GROUP BY co.id, cl.name ORDER BY count(*) DESC LIMIT 10) x"
        .to_string())
    .await?;
    let devices: Value = one("SELECT coalesce(jsonb_agg(x ORDER BY x.tickets DESC, lower(x.hostname)), '[]') FROM (
            SELECT a.hostname, cl.name AS client_name, count(DISTINCT c.id) AS tickets
              FROM c JOIN ticket_agents ta ON ta.ticket_id = c.id JOIN agents a ON a.id = ta.agent_id
              JOIN sites s ON s.id = a.site_id JOIN clients cl ON cl.id = s.client_id
             GROUP BY a.id, cl.name ORDER BY count(DISTINCT c.id) DESC LIMIT 10) x"
        .to_string())
    .await?;

    let n = |k: &str| summary[k].as_i64().unwrap_or(0);
    let pcts = |v: &Value| {
        let a = v.as_array().cloned().unwrap_or_default();
        let at = |i: usize| a.get(i).and_then(Value::as_f64).map(f64::round);
        json!({ "p50": at(0), "p75": at(1), "p90": at(2) })
    };
    Ok(json!({
        "from": from, "to": to,
        "opened": n("opened"), "resolved": n("resolved"),
        "reopen": { "reopened": n("reopened"), "resolved": n("resolved"), "pct": pct(n("reopened"), n("resolved")) },
        "fcr": { "count": n("fcr"), "eligible": n("fcr_eligible"), "pct": pct(n("fcr"), n("fcr_eligible")) },
        "first_response_mins": pcts(&summary["first_response"]),
        "resolution_mins": pcts(&summary["resolution"]),
        "by_category": categories,
        "by_type": types,
        "ageing": ageing,
        "technicians": technicians,
        "top_contacts": contacts,
        "top_devices": devices,
    }))
}

/// One table of the report: (key, title, header, rows).
type Table = (&'static str, &'static str, Vec<String>, Vec<Vec<String>>);

/// The report's tables, for the PDF and for CSV.
fn tables(d: &Value) -> Vec<Table> {
    let s = |v: &Value| match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        v => v.to_string(),
    };
    let rows = |k: &str, cols: &[&str]| -> Vec<Vec<String>> {
        d[k].as_array().map(|a| a.iter().map(|r| cols.iter().map(|c| s(&r[*c])).collect()).collect()).unwrap_or_default()
    };
    let h = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let tech: Vec<Vec<String>> = d["technicians"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|r| {
                    let i = |k: &str| r[k].as_i64().unwrap_or(0);
                    let p = |n: i64, of: i64| pct(n, of).map_or(String::new(), |p| format!("{p}%"));
                    vec![
                        s(&r["name"]),
                        i("opened").to_string(),
                        i("resolved").to_string(),
                        i("open_now").to_string(),
                        s(&r["median_first_response_mins"]),
                        s(&r["median_resolution_mins"]),
                        p(i("fcr"), i("fcr_eligible")),
                        p(i("reopened"), i("resolved")),
                        p(i("sla_met"), i("sla_total")),
                        p(i("csat_good"), i("csat_good") + i("csat_bad")),
                        format!("{:.1}", i("minutes_logged") as f64 / 60.0),
                    ]
                })
                .collect()
        })
        .unwrap_or_default();
    let breakdown = ["name", "opened", "resolved", "reopened", "median_resolution_mins"];
    vec![
        ("categories", "By category", h(&["Category", "Opened", "Resolved", "Reopened", "Median resolution (min)"]), rows("by_category", &breakdown)),
        ("types", "By type", h(&["Type", "Opened", "Resolved", "Reopened", "Median resolution (min)"]), rows("by_type", &breakdown)),
        (
            "ageing",
            "Open tickets by age",
            h(&["Board", "Open", "Under a day", "1–3 days", "3–7 days", "7–30 days", "Over 30 days"]),
            rows("ageing", &["name", "open", "under_1d", "1_3d", "3_7d", "7_30d", "over_30d"]),
        ),
        (
            "technicians",
            "Technician performance",
            h(&[
                "Technician", "Opened", "Resolved", "Open now", "Median first response (min)", "Median resolution (min)", "First-contact resolution",
                "Reopened", "Resolved within SLA", "Satisfaction", "Hours logged",
            ]),
            tech,
        ),
        ("contacts", "Contacts with the most tickets", h(&["Contact", "Client", "Tickets", "Open now"]), rows("top_contacts", &["name", "client_name", "tickets", "open_now"])),
        ("devices", "Devices with the most tickets", h(&["Device", "Client", "Tickets"]), rows("top_devices", &["hostname", "client_name", "tickets"])),
    ]
}

/// The PDF form of [`build_tickets`].
pub(crate) fn blocks_tickets(d: &Value) -> Vec<Block> {
    let p = |v: &Value| v.as_f64().map_or("–".into(), |p| format!("{p}%"));
    let m = |v: &Value| mins(v.as_f64());
    let mut out = vec![
        Block::Heading("Summary".into()),
        Block::Figures(vec![
            ("Tickets opened".into(), d["opened"].to_string()),
            ("Tickets resolved".into(), d["resolved"].to_string()),
            ("Reopened".into(), format!("{} ({})", d["reopen"]["reopened"], p(&d["reopen"]["pct"]))),
            ("First-contact resolution".into(), p(&d["fcr"]["pct"])),
            ("First response, median".into(), m(&d["first_response_mins"]["p50"])),
            ("First response, 90th percentile".into(), m(&d["first_response_mins"]["p90"])),
            ("Resolution, median".into(), m(&d["resolution_mins"]["p50"])),
            ("Resolution, 90th percentile".into(), m(&d["resolution_mins"]["p90"])),
        ]),
        Block::Heading("Response and resolution times".into()),
        Block::Table(
            vec!["".into(), "Median".into(), "75th percentile".into(), "90th percentile".into()],
            [("First response", "first_response_mins"), ("Resolution", "resolution_mins")]
                .iter()
                .map(|(l, k)| vec![l.to_string(), m(&d[*k]["p50"]), m(&d[*k]["p75"]), m(&d[*k]["p90"])])
                .collect(),
        ),
    ];
    for (_, title, head, rows) in tables(d) {
        if rows.is_empty() {
            continue;
        }
        out.push(Block::Heading(title.into()));
        // The PDF's columns are narrow: technician performance keeps its main figures.
        if title == "Technician performance" {
            let keep = [0, 2, 3, 5, 6, 8, 9];
            out.push(Block::Table(
                keep.iter().map(|i| head[*i].replace(" (min)", "")).collect(),
                rows.iter()
                    .map(|r| keep.iter().map(|i| if *i == 5 { mins(r[*i].parse().ok()) } else { r[*i].clone() }).collect())
                    .collect(),
            ));
        } else {
            out.push(Block::Table(head.iter().map(|h| h.replace("Median resolution (min)", "Median resolution")).collect(), {
                let fix = head.iter().position(|h| h == "Median resolution (min)");
                rows.into_iter()
                    .map(|mut r| {
                        if let Some(i) = fix {
                            r[i] = mins(r[i].parse().ok());
                        }
                        r
                    })
                    .collect()
            }));
        }
    }
    out
}

/// One CSV field: quoted when it must be, and a leading `= + - @` defused so a spreadsheet
/// doesn't run it as a formula.
fn cell(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() };
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}

fn attachment(body: Vec<u8>, content_type: &'static str, name: &str) -> ApiResult<Response> {
    let mut res = body.into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")).map_err(anyhow::Error::from)?);
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    Ok(res)
}

/// `GET /reports/tickets`: JSON, `format=csv&table=...` for one table, or `format=pdf`.
pub async fn ticket_report(State(st): State<Arc<AppState>>, u: User, Query(q): Query<TicketsQuery>) -> ApiResult<Response> {
    let (from, to) = range(&Range { from: q.from, to: q.to, client_id: q.client_id })?;
    match q.format.as_deref().unwrap_or("json") {
        "json" => Ok(Json(build_tickets(&st, &u, q.client_id, from, to).await?).into_response()),
        "csv" => {
            let d = build_tickets(&st, &u, q.client_id, from, to).await?;
            let want = q.table.as_deref().unwrap_or("");
            let (key, _, head, rows) = tables(&d)
                .into_iter()
                .find(|t| t.0 == want)
                .ok_or_else(|| ApiError::BadRequest("table must be categories, types, ageing, technicians, contacts or devices".into()))?;
            let mut out = String::from("\u{feff}");
            for line in std::iter::once(head).chain(rows) {
                out.push_str(&line.iter().map(|c| cell(c)).collect::<Vec<_>>().join(","));
                out.push_str("\r\n");
            }
            attachment(out.into_bytes(), "text/csv; charset=utf-8", &format!("tickets-{key}-{}.csv", from.format("%Y-%m-%d")))
        }
        "pdf" => {
            let r = render_tickets(&st, &u, q.client_id, from, to).await?;
            let file = format!("{}.pdf", r.file);
            attachment(r.pdf(&st).await, "application/pdf", &file)
        }
        _ => Err(ApiError::BadRequest("format must be json, csv or pdf".into())),
    }
}

/// The report as a PDF for `u` (the schedules use it too).
pub(crate) async fn render_tickets(st: &AppState, u: &User, client: Option<Uuid>, from: NaiveDate, to: NaiveDate) -> ApiResult<Rendered> {
    let name: Option<String> = match client {
        Some(c) => Some(
            sqlx::query_scalar("SELECT name FROM clients WHERE id = $1").bind(c).fetch_optional(&st.db).await?.ok_or(ApiError::NotFound("client"))?,
        ),
        None => None,
    };
    let d = build_tickets(st, u, client, from, to).await?;
    Ok(Rendered {
        title: super::Kind::Tickets.title().into(),
        subtitle: match &name {
            Some(n) => format!("{n} · {}", period(from, to)),
            None => period(from, to),
        },
        blocks: blocks_tickets(&d),
        file: match &name {
            Some(n) => format!("Tickets-{}-{}", file_part(n), from.format("%Y-%m-%d")),
            None => format!("Tickets-{}", from.format("%Y-%m-%d")),
        },
        client,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_cells_are_defused() {
        assert_eq!(cell("=SUM(A1)"), "'=SUM(A1)");
        assert_eq!(cell("a, b"), "\"a, b\"");
        assert_eq!(cell("plain"), "plain");
    }

    #[test]
    fn tables_and_blocks_read_the_report() {
        let d = json!({
            "opened": 3, "resolved": 2, "reopen": { "reopened": 1, "resolved": 2, "pct": 50.0 }, "fcr": { "count": 1, "eligible": 2, "pct": 50.0 },
            "first_response_mins": { "p50": 30.0, "p75": 60.0, "p90": 120.0 }, "resolution_mins": { "p50": 600.0, "p75": null, "p90": null },
            "by_category": [{ "name": "Hardware › Printer", "opened": 2, "resolved": 1, "reopened": 0, "median_resolution_mins": 600 }],
            "by_type": [], "ageing": [], "top_contacts": [], "top_devices": [],
            "technicians": [{ "name": "Dana", "opened": 2, "resolved": 2, "open_now": 1, "median_first_response_mins": 30, "median_resolution_mins": 600,
                              "fcr": 1, "fcr_eligible": 2, "reopened": 1, "sla_met": 2, "sla_total": 2, "csat_good": 1, "csat_bad": 0, "minutes_logged": 90 }],
        });
        let t = tables(&d);
        let tech = t.iter().find(|x| x.0 == "technicians").unwrap();
        assert_eq!(tech.3[0], vec!["Dana", "2", "2", "1", "30", "600", "50%", "50%", "100%", "100%", "1.5"]);
        assert_eq!(t.iter().find(|x| x.0 == "categories").unwrap().3[0][0], "Hardware › Printer");
        let blocks = blocks_tickets(&d);
        assert!(blocks.iter().any(|b| matches!(b, Block::Heading(h) if h == "Technician performance")));
        assert!(!blocks.iter().any(|b| matches!(b, Block::Heading(h) if h == "By type")), "empty tables are left out");
    }
}
