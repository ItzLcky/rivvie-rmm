//! The ticket list's filters (docs/design/ticketing-revamp.md, T2): the query parameters, and
//! the `WHERE` clause they make. Shared by the list, its group totals, the kanban board and the
//! CSV export, so a view shows the same tickets in every layout.
//!
//! The clause is built from fixed SQL fragments; every value from the request is a bound
//! parameter (`Where::bind`). `$1` is always the user's client scope (`VISIBLE`).
//!
//! Lists take comma-separated values (`priority=1,2`, `board_id=<id>,<id>`); a single value
//! works as before. People and teams also take `me` (people) and `none`.
//!
//! Extension points: built-in views are [`view_clause`]; groupings are [`group_of`]; a new
//! filter is a field on [`ListQuery`] and a few lines in [`build`] (and its key in
//! `api/views.rs` so saved views keep it).

use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::Deserialize;
use serde_json::Value;
use sqlx::Arguments;
use sqlx::postgres::PgArguments;
use uuid::Uuid;

use super::{FROM, VISIBLE};
use crate::auth::User;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

fn bad(msg: impl Into<String>) -> ApiError {
    ApiError::BadRequest(msg.into())
}

#[derive(Deserialize, Default, Clone)]
pub struct ListQuery {
    /// A built-in view: open (default), mine, team, unassigned, waiting, due_soon, breached,
    /// following, snoozed, triage, recent (resolved or closed in the last 7 days), done, all.
    pub(super) view: Option<String>,
    /// Board ids.
    pub(super) board_id: Option<String>,
    /// Status ids.
    pub(super) status_id: Option<String>,
    /// Status categories (new, open, waiting_client, waiting_vendor, resolved, closed).
    pub(super) status_category: Option<String>,
    /// Status names, on any board (case-insensitive).
    pub(super) status_name: Option<String>,
    /// 1-4.
    pub(super) priority: Option<String>,
    /// The owner: user ids, `me`, `none`.
    pub(super) assignee: Option<String>,
    /// A resource (technician working it besides the owner): user ids, `me`, `none`.
    pub(super) resource: Option<String>,
    /// Owner or resource: user ids, `me`, `none` (neither).
    pub(super) person: Option<String>,
    /// Client ids, `none` (triage).
    pub(super) client_id: Option<String>,
    /// Site ids, `none`.
    pub(super) site_id: Option<String>,
    /// Contact ids, `none`.
    pub(super) contact_id: Option<String>,
    pub(super) agent_id: Option<Uuid>,
    /// Ticket number (`T-10423` or `10423`), or words from the subject, timeline and contact.
    pub(super) q: Option<String>,
    /// Team ids, `none`.
    pub(super) team: Option<String>,
    /// Ticket type ids, `none`.
    pub(super) type_id: Option<String>,
    /// `1`: include snoozed tickets (a follow-up time in the future) in the open views.
    pub(super) snoozed: Option<String>,
    /// Only the children of this ticket.
    pub(super) parent_id: Option<Uuid>,
    /// Category ids, each with the ones below it; `none`.
    pub(super) category_id: Option<String>,
    /// dashboard, email, alert, portal, api, agent, phone, recurring, rule.
    pub(super) source: Option<String>,
    /// Tag ids: tickets carrying all of them.
    pub(super) tag: Option<String>,
    /// SLA states: ok, warning, breached, paused.
    pub(super) sla: Option<String>,
    /// `1` / `0`: is (or isn't) a child ticket.
    pub(super) has_parent: Option<String>,
    /// `1` / `0`: has (or hasn't) child tickets.
    pub(super) is_parent: Option<String>,
    /// `1`: the client wrote since the owner last looked.
    pub(super) unread: Option<String>,
    /// `1`: the contact is a VIP.
    pub(super) vip: Option<String>,
    /// Ranges: an RFC 3339 time, a date (`2026-11-28`, UTC; a `_to` date includes that day), or
    /// relative to now (`-7d`, `+3d`, `-12h`, `-2w`, `now`).
    pub(super) created_from: Option<String>,
    pub(super) created_to: Option<String>,
    pub(super) updated_from: Option<String>,
    pub(super) updated_to: Option<String>,
    pub(super) resolved_from: Option<String>,
    pub(super) resolved_to: Option<String>,
    pub(super) due_from: Option<String>,
    pub(super) due_to: Option<String>,
    /// A ticket custom field (its id): tickets with a value for it...
    pub(super) cf: Option<Uuid>,
    /// ...and, with `cf`, that value: matched exactly, or as a case-insensitive substring for text fields.
    pub(super) cfv: Option<String>,
    /// With `group_value`: only the tickets of that group (see `/tickets/groups`).
    pub(super) group: Option<String>,
    pub(super) group_value: Option<String>,
}

/// A bound parameter.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Arg {
    Scope(Option<Vec<Uuid>>),
    Uuid(Uuid),
    Uuids(Vec<Uuid>),
    Text(String),
    Texts(Vec<String>),
    Smalls(Vec<i16>),
    Int(i64),
    Time(DateTime<Utc>),
    Json(Value),
}

/// A `FROM ... WHERE ...` over the tickets, with its parameters.
#[derive(Clone)]
pub(super) struct Where {
    pub(super) clauses: Vec<String>,
    pub(super) args: Vec<Arg>,
}

impl Where {
    pub(super) fn new(scope: Option<&[Uuid]>) -> Self {
        Self { clauses: vec![VISIBLE.into()], args: vec![Arg::Scope(scope.map(<[Uuid]>::to_vec))] }
    }

    /// Leaves out restricted boards the user may not see (`super::board_ok`).
    pub(super) fn hide_boards(&mut self, hidden: &[Uuid]) {
        let n = self.next();
        self.args.push(Arg::Uuids(hidden.to_vec()));
        self.and(super::board_ok("t", n));
    }

    /// Adds a parameter; returns its placeholder.
    pub(super) fn bind(&mut self, a: Arg) -> String {
        self.args.push(a);
        format!("${}", self.args.len())
    }

    pub(super) fn and(&mut self, clause: impl Into<String>) {
        self.clauses.push(clause.into());
    }

    /// The next free `$n` (for the page cursor).
    pub(super) fn next(&self) -> usize {
        self.args.len() + 1
    }

    pub(super) fn sql(&self) -> String {
        let w: Vec<String> = self.clauses.iter().map(|c| format!("({c})")).collect();
        format!("{FROM} WHERE {}", w.join(" AND "))
    }

    pub(super) fn pg(&self) -> PgArguments {
        let mut a = PgArguments::default();
        for x in &self.args {
            let r = match x {
                Arg::Scope(v) => a.add(v.clone()),
                Arg::Uuid(v) => a.add(*v),
                Arg::Uuids(v) => a.add(v.clone()),
                Arg::Text(v) => a.add(v.clone()),
                Arg::Texts(v) => a.add(v.clone()),
                Arg::Smalls(v) => a.add(v.clone()),
                Arg::Int(v) => a.add(*v),
                Arg::Time(v) => a.add(*v),
                Arg::Json(v) => a.add(v.clone()),
            };
            // Encoding these types can't fail.
            debug_assert!(r.is_ok());
        }
        a
    }
}

/// Snoozed tickets are left out of the views of work to do.
const AWAKE: &str = "(t.follow_up_at IS NULL OR t.follow_up_at <= now())";
const OPEN: &str = "t.merged_into IS NULL AND bs.category NOT IN ('resolved', 'closed')";
/// The next running SLA deadline (as in `COLS`).
pub(super) const SLA_NEXT: &str = "least(CASE WHEN t.first_response_at IS NULL THEN t.respond_by END,
                                CASE WHEN t.first_response_at IS NOT NULL THEN t.update_by END, t.resolve_by)";
/// A message from the client: what they wrote in, by mail or the portal.
const CLIENT_EVENT: &str =
    "e.public AND e.author_id IS NULL AND (e.kind = 'message' OR (e.kind = 'created' AND t.source IN ('email', 'portal')))";

/// The list's extra columns: the unread marker and who wrote last. `TicketRow` has defaults for
/// them, so other queries of the row needn't select them.
pub(super) fn list_extra() -> String {
    format!(
        "{UNREAD} AS unread,
         (SELECT CASE WHEN e.kind = 'reply' THEN 'us' ELSE 'client' END FROM ticket_events e
           WHERE e.ticket_id = t.id AND (e.kind = 'reply' AND e.public OR ({CLIENT_EVENT})) ORDER BY e.id DESC LIMIT 1) AS last_reply_by,
         (SELECT e.created_at FROM ticket_events e
           WHERE e.ticket_id = t.id AND (e.kind = 'reply' AND e.public OR ({CLIENT_EVENT})) ORDER BY e.id DESC LIMIT 1) AS last_reply_at",
        UNREAD = unread_sql()
    )
}

/// The client wrote after the owner's last look (anyone's while there's no owner), or, if
/// nobody has looked, after our last public reply.
fn unread_sql() -> String {
    format!(
        "coalesce((SELECT max(e.created_at) FROM ticket_events e WHERE e.ticket_id = t.id AND {CLIENT_EVENT})
                  > coalesce((SELECT max(r.read_at) FROM ticket_reads r WHERE r.ticket_id = t.id AND (t.assignee_id IS NULL OR r.user_id = t.assignee_id)),
                             (SELECT max(e.created_at) FROM ticket_events e WHERE e.ticket_id = t.id AND e.public AND e.kind = 'reply'),
                             '-infinity'), false)"
    )
}

/// The `WHERE` of a built-in view; `me` is the signed-in user's placeholder. New built-in views
/// (T3's approvals, for one) are an arm here plus an entry in the web's `builtinViews`.
pub(crate) fn view_clause(view: &str, me: &str, include_snoozed: bool) -> Option<String> {
    let awake = if include_snoozed { "true" } else { AWAKE };
    let mine = format!("(t.assignee_id = {me} OR EXISTS (SELECT 1 FROM ticket_assignees r WHERE r.ticket_id = t.id AND r.user_id = {me}))");
    Some(match view {
        "open" => format!("{OPEN} AND {awake}"),
        "mine" => format!("{OPEN} AND {awake} AND {mine}"),
        "unassigned" => format!("{OPEN} AND {awake} AND t.assignee_id IS NULL"),
        "waiting" => "bs.category IN ('waiting_client', 'waiting_vendor')".into(),
        "triage" => format!("t.client_id IS NULL AND {OPEN}"),
        "team" => format!("{OPEN} AND {awake} AND t.team_id IN (SELECT team_id FROM team_members WHERE user_id = {me})"),
        "breached" => format!("{OPEN} AND cardinality(t.sla_breached) > 0"),
        "due_soon" => format!(
            "t.merged_into IS NULL AND bs.category NOT IN ('resolved', 'closed', 'waiting_client') AND t.sla_paused_at IS NULL
             AND {SLA_NEXT} < now() + interval '4 hours'"
        ),
        "snoozed" => format!("{OPEN} AND t.follow_up_at > now()"),
        "following" => format!("{OPEN} AND EXISTS (SELECT 1 FROM ticket_followers f WHERE f.ticket_id = t.id AND f.user_id = {me})"),
        "recent" => "t.merged_into IS NULL AND bs.category IN ('resolved', 'closed')
                     AND coalesce(t.closed_at, t.resolved_at, t.updated_at) > now() - interval '7 days'"
            .into(),
        "done" => "bs.category IN ('resolved', 'closed')".into(),
        // Waiting for the signed-in user's decision (T3).
        "approvals" => format!(
            "EXISTS (SELECT 1 FROM ticket_approvals ap WHERE ap.ticket_id = t.id AND ap.state = 'pending'
                      AND ap.asked_at IS NOT NULL AND ap.user_id = {me})"
        ),
        "all" => "true".into(),
        _ => return None,
    })
}

/// A way to group the list: the group's key and label per row, and how groups sort.
pub(super) struct Grouping {
    pub(super) key: &'static str,
    pub(super) label: &'static str,
    pub(super) order: &'static str,
}

pub(super) fn group_of(name: &str) -> Option<Grouping> {
    Some(match name {
        // By name: boards that share a status name share its group.
        "status" => Grouping {
            key: "lower(bs.name)",
            label: "bs.name",
            order: "array_position(ARRAY['new','open','waiting_client','waiting_vendor','resolved','closed'], bs.category) * 1000 + bs.position",
        },
        "owner" => Grouping {
            key: "coalesce(t.assignee_id::text, 'none')",
            label: "coalesce(ua.name, 'Unassigned')",
            order: "CASE WHEN t.assignee_id IS NULL THEN 0 ELSE 1 END",
        },
        "priority" => Grouping { key: "t.priority::text", label: "'P' || t.priority", order: "t.priority" },
        "client" => Grouping {
            key: "coalesce(t.client_id::text, 'none')",
            label: "coalesce(c.name, 'Triage')",
            order: "CASE WHEN t.client_id IS NULL THEN 0 ELSE 1 END",
        },
        "board" => Grouping { key: "t.board_id::text", label: "b.name", order: "b.position" },
        "category" => Grouping {
            key: "coalesce(t.category_id::text, 'none')",
            label: "coalesce(nullif(concat_ws(' › ', cat3.name, cat2.name, cat.name), ''), 'No category')",
            order: "CASE WHEN t.category_id IS NULL THEN 1 ELSE 0 END",
        },
        "team" => Grouping {
            key: "coalesce(t.team_id::text, 'none')",
            label: "coalesce(tm.name, 'No team')",
            order: "CASE WHEN t.team_id IS NULL THEN 1 ELSE 0 END",
        },
        "type" => Grouping {
            key: "coalesce(t.type_id::text, 'none')",
            label: "coalesce(ty.name, 'No type')",
            order: "CASE WHEN t.type_id IS NULL THEN 1 ELSE 0 END",
        },
        _ => return None,
    })
}

fn list(v: &Option<String>) -> Vec<String> {
    v.as_deref().unwrap_or("").split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
}

fn parse_ids(items: &[String], what: &str) -> ApiResult<Vec<Uuid>> {
    if items.len() > 200 {
        return Err(bad(format!("at most 200 values for {what}")));
    }
    items.iter().map(|s| s.parse::<Uuid>().map_err(|_| bad(format!("{what} must be ids")))).collect()
}

/// Ids with `none` (and `me`, for people).
struct Pick {
    ids: Vec<Uuid>,
    none: bool,
}

fn pick(v: &Option<String>, what: &str, me: Option<Uuid>) -> ApiResult<Option<Pick>> {
    let items = list(v);
    if items.is_empty() {
        return Ok(None);
    }
    let none = items.iter().any(|s| s == "none");
    let mut ids = vec![];
    for s in items.iter().filter(|s| *s != "none") {
        match (s.as_str(), me) {
            ("me", Some(me)) => ids.push(me),
            _ => ids.extend(parse_ids(std::slice::from_ref(s), what).map_err(|_| {
                bad(if me.is_some() { format!("{what} must be user ids, me or none") } else { format!("{what} must be ids or none") })
            })?),
        }
    }
    Ok(Some(Pick { ids, none }))
}

/// `col = ANY(ids) OR col IS NULL` for the picked values.
fn pick_clause(w: &mut Where, p: Pick, matches: impl Fn(&str) -> String, empty: &str) -> String {
    let mut parts = vec![];
    if !p.ids.is_empty() {
        let n = w.bind(Arg::Uuids(p.ids));
        parts.push(matches(&n));
    }
    if p.none {
        parts.push(empty.to_string());
    }
    parts.join(" OR ")
}

fn flag(v: &Option<String>, what: &str) -> ApiResult<Option<bool>> {
    match v.as_deref() {
        None | Some("") => Ok(None),
        Some("1" | "true" | "yes") => Ok(Some(true)),
        Some("0" | "false" | "no") => Ok(Some(false)),
        Some(_) => Err(bad(format!("{what} must be 1 or 0"))),
    }
}

/// A range bound: an RFC 3339 time, a date (UTC midnight; the day after for an upper bound),
/// `now`, or `±N` hours, days or weeks from now.
pub(super) fn bound(s: &str, upper: bool, now: DateTime<Utc>) -> Result<DateTime<Utc>, String> {
    let s = s.trim();
    if s == "now" {
        return Ok(now);
    }
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Ok(t.with_timezone(&Utc));
    }
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        let d = if upper { d.succ_opt().unwrap_or(d) } else { d };
        return Ok(d.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc());
    }
    let (sign, rest) = match s.as_bytes().first() {
        Some(b'-') => (-1, &s[1..]),
        Some(b'+') => (1, &s[1..]),
        _ => (1, s),
    };
    if rest.len() >= 2 && rest.is_char_boundary(rest.len() - 1) {
        let (n, unit) = rest.split_at(rest.len() - 1);
        if let Ok(n) = n.parse::<i64>()
            && (0..=3660).contains(&n)
        {
            let d = match unit {
                "h" => Some(Duration::hours(n)),
                "d" => Some(Duration::days(n)),
                "w" => Some(Duration::weeks(n)),
                _ => None,
            };
            if let Some(d) = d {
                return Ok(now + d * sign);
            }
        }
    }
    Err(format!("{s} isn't a time: use a date, an RFC 3339 time, now, or -7d / +3d / -12h"))
}

const SOURCES: &[&str] = &["dashboard", "email", "alert", "portal", "api", "agent", "phone", "recurring", "rule"];
const SLA_STATES: &[&str] = &["ok", "warning", "breached", "paused"];

/// The filters as a clause, all but the custom field one (it needs the database), so the clause
/// can be tested without one.
fn build_with(scope: Option<&[Uuid]>, user: Uuid, q: &ListQuery, now: DateTime<Utc>) -> ApiResult<Where> {
    let mut w = Where::new(scope);
    let me = w.bind(Arg::Uuid(user));
    let view = q.view.as_deref().filter(|v| !v.is_empty()).unwrap_or("open");
    let include_snoozed = matches!(q.snoozed.as_deref(), Some("1" | "true"));
    let v = view_clause(view, &me, include_snoozed).ok_or_else(|| bad(format!("unknown view {view}")))?;
    w.and(v);

    for (value, col, what) in [(&q.board_id, "t.board_id", "board_id"), (&q.status_id, "t.status_id", "status_id")] {
        let items = list(value);
        if !items.is_empty() {
            let n = w.bind(Arg::Uuids(parse_ids(&items, what)?));
            w.and(format!("{col} = ANY({n})"));
        }
    }
    let cats = list(&q.status_category);
    if !cats.is_empty() {
        if let Some(c) = cats.iter().find(|c| !crate::tickets::CATEGORIES.contains(&c.as_str())) {
            return Err(bad(format!("unknown status category {c}")));
        }
        let n = w.bind(Arg::Texts(cats));
        w.and(format!("bs.category = ANY({n})"));
    }
    let names: Vec<String> = list(&q.status_name).into_iter().map(|s| s.to_lowercase()).collect();
    if !names.is_empty() {
        let n = w.bind(Arg::Texts(names));
        w.and(format!("lower(bs.name) = ANY({n})"));
    }
    let prio = list(&q.priority);
    if !prio.is_empty() {
        let p: Vec<i16> = prio.iter().map(|x| x.parse::<i16>().map_err(|_| bad("priority must be 1-4"))).collect::<ApiResult<_>>()?;
        let n = w.bind(Arg::Smalls(p));
        w.and(format!("t.priority = ANY({n})"));
    }

    const RESOURCE: &str = "EXISTS (SELECT 1 FROM ticket_assignees r WHERE r.ticket_id = t.id AND r.user_id = ANY(";
    if let Some(p) = pick(&q.assignee, "assignee", Some(user))? {
        let c = pick_clause(&mut w, p, |n| format!("t.assignee_id = ANY({n})"), "t.assignee_id IS NULL");
        w.and(c);
    }
    if let Some(p) = pick(&q.resource, "resource", Some(user))? {
        let c = pick_clause(&mut w, p, |n| format!("{RESOURCE}{n}))"), "NOT EXISTS (SELECT 1 FROM ticket_assignees r WHERE r.ticket_id = t.id)");
        w.and(c);
    }
    if let Some(p) = pick(&q.person, "person", Some(user))? {
        let c = pick_clause(
            &mut w,
            p,
            |n| format!("t.assignee_id = ANY({n}) OR {RESOURCE}{n}))"),
            "t.assignee_id IS NULL AND NOT EXISTS (SELECT 1 FROM ticket_assignees r WHERE r.ticket_id = t.id)",
        );
        w.and(c);
    }
    for (value, col, what) in [
        (&q.team, "t.team_id", "team"),
        (&q.client_id, "t.client_id", "client_id"),
        (&q.site_id, "t.site_id", "site_id"),
        (&q.contact_id, "t.contact_id", "contact_id"),
        (&q.type_id, "t.type_id", "type_id"),
    ] {
        if let Some(p) = pick(value, what, None)? {
            let c = pick_clause(&mut w, p, |n| format!("{col} = ANY({n})"), &format!("{col} IS NULL"));
            w.and(c);
        }
    }
    if let Some(p) = pick(&q.category_id, "category_id", None)? {
        let c = pick_clause(
            &mut w,
            p,
            |n| {
                format!(
                    "t.category_id IN (WITH RECURSIVE sub AS (SELECT id FROM ticket_categories WHERE id = ANY({n})
                                          UNION ALL SELECT c.id FROM ticket_categories c JOIN sub ON c.parent_id = sub.id)
                                        SELECT id FROM sub)"
                )
            },
            "t.category_id IS NULL",
        );
        w.and(c);
    }
    if let Some(a) = q.agent_id {
        let n = w.bind(Arg::Uuid(a));
        w.and(format!("EXISTS (SELECT 1 FROM ticket_agents ta WHERE ta.ticket_id = t.id AND ta.agent_id = {n})"));
    }
    if let Some(p) = q.parent_id {
        let n = w.bind(Arg::Uuid(p));
        w.and(format!("t.parent_id = {n}"));
    }
    let sources = list(&q.source);
    if !sources.is_empty() {
        if let Some(s) = sources.iter().find(|s| !SOURCES.contains(&s.as_str())) {
            return Err(bad(format!("unknown source {s}")));
        }
        let n = w.bind(Arg::Texts(sources));
        w.and(format!("t.source = ANY({n})"));
    }
    let tags = list(&q.tag);
    if !tags.is_empty() {
        let mut ids = parse_ids(&tags, "tag")?;
        ids.dedup();
        let n = w.bind(Arg::Uuids(ids));
        w.and(format!("(SELECT count(*) FROM ticket_tags x WHERE x.ticket_id = t.id AND x.tag_id = ANY({n})) = cardinality({n})"));
    }
    let sla = list(&q.sla);
    if !sla.is_empty() {
        let mut parts = vec![];
        for s in &sla {
            parts.push(match s.as_str() {
                "breached" => "cardinality(t.sla_breached) > 0",
                "warning" => "cardinality(t.sla_warned) > 0 AND cardinality(t.sla_breached) = 0",
                "paused" => "t.sla_paused_at IS NOT NULL",
                "ok" => "t.sla_policy_id IS NOT NULL AND t.sla_paused_at IS NULL AND cardinality(t.sla_warned) = 0 AND cardinality(t.sla_breached) = 0",
                other => return Err(bad(format!("unknown SLA state {other}: {}", SLA_STATES.join(", ")))),
            });
        }
        w.and(parts.iter().map(|p| format!("({p})")).collect::<Vec<_>>().join(" OR "));
    }
    match flag(&q.has_parent, "has_parent")? {
        Some(true) => w.and("t.parent_id IS NOT NULL"),
        Some(false) => w.and("t.parent_id IS NULL"),
        None => {}
    }
    let children = "EXISTS (SELECT 1 FROM tickets ch WHERE ch.parent_id = t.id)";
    match flag(&q.is_parent, "is_parent")? {
        Some(true) => w.and(children),
        Some(false) => w.and(format!("NOT {children}")),
        None => {}
    }
    match flag(&q.unread, "unread")? {
        Some(true) => w.and(unread_sql()),
        Some(false) => w.and(format!("NOT {}", unread_sql())),
        None => {}
    }
    match flag(&q.vip, "vip")? {
        Some(true) => w.and("coalesce(co.vip, false)"),
        Some(false) => w.and("NOT coalesce(co.vip, false)"),
        None => {}
    }
    for (from, to, col, what) in [
        (&q.created_from, &q.created_to, "t.created_at", "created"),
        (&q.updated_from, &q.updated_to, "t.updated_at", "updated"),
        (&q.resolved_from, &q.resolved_to, "coalesce(t.resolved_at, t.closed_at)", "resolved"),
        (&q.due_from, &q.due_to, "t.due_at", "due"),
    ] {
        for (v, upper) in [(from, false), (to, true)] {
            if let Some(s) = v.as_deref().filter(|s| !s.trim().is_empty()) {
                let at = bound(s, upper, now).map_err(|e| bad(format!("{what}_{}: {e}", if upper { "to" } else { "from" })))?;
                let n = w.bind(Arg::Time(at));
                w.and(format!("{col} {} {n}", if upper { "<" } else { ">=" }));
            }
        }
    }
    if let Some(s) = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let s: String = s.chars().take(200).collect();
        let number: Option<i64> = s.trim_start_matches(['T', 't']).trim_start_matches('-').parse().ok();
        let n = w.bind(Arg::Text(s));
        let by_number = match number {
            Some(num) => format!("t.number = {} OR ", w.bind(Arg::Int(num))),
            None => String::new(),
        };
        w.and(format!("{by_number}t.search @@ websearch_to_tsquery('simple', {n}) OR t.subject ILIKE '%' || {n} || '%'"));
    }
    if let Some(g) = q.group.as_deref().filter(|g| !g.is_empty()) {
        let grouping = group_of(g).ok_or_else(|| bad(format!("can't group by {g}")))?;
        if let Some(v) = q.group_value.as_deref().filter(|v| !v.is_empty()) {
            let n = w.bind(Arg::Text(v.chars().take(100).collect()));
            w.and(format!("{} = {n}", grouping.key));
        }
    }
    Ok(w)
}

/// The list's filters for `u`, custom field included.
pub(super) async fn build(st: &AppState, u: &User, q: &ListQuery) -> ApiResult<Where> {
    let mut w = build_with(u.scope(), u.id, q, Utc::now())?;
    w.hide_boards(u.hidden_boards());
    if let Some(field) = q.cf {
        custom(st, u, &mut w, field, q.cfv.as_deref()).await?;
    }
    Ok(w)
}

/// Tickets with a value for the ticket field `field`, or (with `value`) that value.
async fn custom(st: &AppState, u: &User, w: &mut Where, field: Uuid, value: Option<&str>) -> ApiResult<()> {
    let def: Option<(String, String, Vec<String>, Option<Uuid>)> =
        sqlx::query_as("SELECT entity, kind, options, client_id FROM custom_fields WHERE id = $1").bind(field).fetch_optional(&st.db).await?;
    let Some((entity, kind, options, client)) = def else { return Err(ApiError::NotFound("custom field")) };
    if client.is_some_and(|c| !u.can_see_client(c)) {
        return Err(ApiError::NotFound("custom field"));
    }
    if entity != "ticket" {
        return Err(bad("tickets can only be filtered on ticket fields"));
    }
    let f = w.bind(Arg::Uuid(field));
    let base = format!("EXISTS (SELECT 1 FROM custom_field_values v WHERE v.field_id = {f} AND v.ticket_id = t.id");
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        None => w.and(format!("{base})")),
        Some(v) if kind == "text" => {
            let n = w.bind(Arg::Text(v.chars().take(200).collect()));
            w.and(format!("{base} AND strpos(lower(v.value #>> '{{}}'), lower({n})) > 0)"));
        }
        Some(v) => {
            let exact = crate::fields::coerce(&kind, &options, &Value::String(v.to_string())).map_err(|e| bad(format!("cfv: {e}")))?;
            let n = w.bind(Arg::Json(exact.unwrap_or(Value::Null)));
            w.and(format!("{base} AND v.value = {n})"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(pairs: &str) -> ListQuery {
        serde_urlencoded::from_str(pairs).unwrap()
    }

    fn now() -> DateTime<Utc> {
        "2026-11-28T12:00:00Z".parse().unwrap()
    }

    fn built(pairs: &str) -> ApiResult<Where> {
        build_with(None, Uuid::nil(), &q(pairs), now())
    }

    #[test]
    fn defaults_to_the_open_view() {
        let w = built("").unwrap();
        assert_eq!(w.args, vec![Arg::Scope(None), Arg::Uuid(Uuid::nil())]);
        assert!(w.clauses[0].contains("$1::uuid[]"), "scope first");
        assert!(w.clauses[1].contains("NOT IN ('resolved', 'closed')") && w.clauses[1].contains("follow_up_at"));
        assert!(w.sql().starts_with("FROM tickets t"));
        assert!(built("view=nope").is_err());
        // Every built-in view the web lists is known.
        for v in ["open", "mine", "team", "unassigned", "waiting", "due_soon", "breached", "following", "snoozed", "triage", "recent", "done", "all"] {
            assert!(view_clause(v, "$2", false).is_some(), "{v}");
        }
    }

    #[test]
    fn values_are_bound_not_spliced() {
        let evil = "x'); DROP TABLE tickets; --";
        let w = built(&format!("q={}&status_name={}", urlencode(evil), urlencode(evil))).unwrap();
        assert!(!w.sql().contains("DROP TABLE"), "{}", w.sql());
        assert!(w.args.contains(&Arg::Text(evil.into())));
        assert!(w.args.contains(&Arg::Texts(vec![evil.to_lowercase()])));
    }

    fn urlencode(s: &str) -> String {
        serde_urlencoded::to_string([("v", s)]).unwrap().trim_start_matches("v=").to_string()
    }

    #[test]
    fn lists_and_single_values() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        // A single id works as before; a list matches any.
        let w = built(&format!("board_id={a}")).unwrap();
        assert_eq!(w.args[2], Arg::Uuids(vec![a]));
        assert!(w.clauses.last().unwrap().contains("t.board_id = ANY($3)"));
        let w = built(&format!("status_id={a},{b}&priority=1,2")).unwrap();
        assert_eq!(w.args[2], Arg::Uuids(vec![a, b]));
        assert_eq!(w.args[3], Arg::Smalls(vec![1, 2]));
        assert!(built("board_id=nope").is_err());
        assert!(built("priority=high").is_err());
        assert!(built("status_category=open,someday").is_err());
        assert!(built("source=fax").is_err());
        assert!(built("sla=late").is_err());
    }

    #[test]
    fn people_take_me_and_none() {
        let a = Uuid::new_v4();
        let w = built(&format!("assignee=me,{a},none")).unwrap();
        assert_eq!(w.args[2], Arg::Uuids(vec![Uuid::nil(), a]));
        assert_eq!(w.clauses.last().unwrap(), "t.assignee_id = ANY($3) OR t.assignee_id IS NULL");
        let w = built("assignee=none").unwrap();
        assert_eq!(w.args.len(), 2, "none binds nothing");
        let w = built("resource=me").unwrap();
        assert!(w.clauses.last().unwrap().contains("ticket_assignees"));
        let w = built("person=none").unwrap();
        assert!(w.clauses.last().unwrap().contains("t.assignee_id IS NULL AND NOT EXISTS"));
        assert!(built("assignee=someone").is_err());
        // Teams and clients take none but not me.
        assert!(built("team=none").unwrap().clauses.last().unwrap().contains("t.team_id IS NULL"));
        assert!(built("team=me").is_err());
        assert!(built("client_id=none").unwrap().clauses.last().unwrap().contains("t.client_id IS NULL"));
    }

    #[test]
    fn categories_include_their_children() {
        let a = Uuid::new_v4();
        let w = built(&format!("category_id={a}")).unwrap();
        assert!(w.clauses.last().unwrap().contains("WITH RECURSIVE"));
        assert_eq!(w.args[2], Arg::Uuids(vec![a]));
    }

    #[test]
    fn tags_must_all_match() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let w = built(&format!("tag={a},{b}")).unwrap();
        assert!(w.clauses.last().unwrap().contains("= cardinality($3)"));
    }

    #[test]
    fn flags_and_sla() {
        let w = built("has_parent=1&is_parent=0&unread=1&vip=1&sla=breached,paused").unwrap();
        let sql = w.sql();
        assert!(sql.contains("t.parent_id IS NOT NULL") && sql.contains("NOT EXISTS (SELECT 1 FROM tickets ch"));
        assert!(sql.contains("ticket_reads") && sql.contains("co.vip"));
        assert!(sql.contains("(cardinality(t.sla_breached) > 0) OR (t.sla_paused_at IS NOT NULL)"));
        assert!(built("unread=maybe").is_err());
    }

    #[test]
    fn ranges() {
        let n = now();
        assert_eq!(bound("now", false, n).unwrap(), n);
        assert_eq!(bound("-7d", false, n).unwrap(), n - Duration::days(7));
        assert_eq!(bound("+3d", true, n).unwrap(), n + Duration::days(3));
        assert_eq!(bound("12h", false, n).unwrap(), n + Duration::hours(12));
        assert_eq!(bound("-2w", false, n).unwrap(), n - Duration::weeks(2));
        assert_eq!(bound("2026-11-01", false, n).unwrap().to_rfc3339(), "2026-11-01T00:00:00+00:00");
        // An upper date includes the day.
        assert_eq!(bound("2026-11-01", true, n).unwrap().to_rfc3339(), "2026-11-02T00:00:00+00:00");
        assert_eq!(bound("2026-11-01T08:30:00+01:00", false, n).unwrap().to_rfc3339(), "2026-11-01T07:30:00+00:00");
        for bad in ["", "soon", "-7y", "-99999d", "d", "-é"] {
            assert!(bound(bad, false, n).is_err(), "{bad}");
        }
        let w = built("created_from=-7d&due_to=now").unwrap();
        assert!(w.args.contains(&Arg::Time(n - Duration::days(7))) && w.args.contains(&Arg::Time(n)));
        assert!(w.sql().contains("t.created_at >= $3") && w.sql().contains("t.due_at < $4"));
        assert!(built("created_from=yesterday").is_err());
    }

    #[test]
    fn search_by_number_or_words() {
        let w = built("q=T-10423").unwrap();
        assert!(w.args.contains(&Arg::Int(10423)));
        let w = built("q=printer").unwrap();
        assert!(!w.args.iter().any(|a| matches!(a, Arg::Int(_))));
        assert!(w.clauses.last().unwrap().contains("websearch_to_tsquery"));
    }

    #[test]
    fn groups() {
        for g in ["status", "owner", "priority", "client", "board", "category", "team", "type"] {
            assert!(group_of(g).is_some(), "{g}");
        }
        assert!(built("group=colour").is_err());
        let w = built("group=owner&group_value=none").unwrap();
        assert!(w.clauses.last().unwrap().starts_with("coalesce(t.assignee_id::text, 'none') = $3"));
        assert_eq!(w.args[2], Arg::Text("none".into()));
        // Without a value, grouping doesn't filter.
        assert_eq!(built("group=owner").unwrap().clauses.len(), 2);
    }

    #[test]
    fn scope_is_the_first_parameter() {
        let c = Uuid::new_v4();
        let w = build_with(Some(&[c]), Uuid::nil(), &q("view=all"), now()).unwrap();
        assert_eq!(w.args[0], Arg::Scope(Some(vec![c])));
        assert_eq!(w.next(), 3);
    }
}
