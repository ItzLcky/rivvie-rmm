//! Field changes, each recorded on the timeline.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, PgConnection};
use uuid::Uuid;

use super::{
    TicketRow, check_assignee, check_billing, check_category, check_client_links, check_contract, check_estimate, check_level, check_parent,
    clean_cc, clean_subject, fetch,
};
use crate::auth::{Role, User};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::tickets::{self, Author};

// ---------------------------------------------------------------------------
// Update
// ---------------------------------------------------------------------------

/// Distinguishes "set to null" (`Some(None)`) from "not given" (`None`).
pub(super) fn some<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Deserialize, Default)]
pub struct Patch {
    pub(super) subject: Option<String>,
    pub(super) board_id: Option<Uuid>,
    pub(super) status_id: Option<Uuid>,
    pub(super) priority: Option<i16>,
    #[serde(default, deserialize_with = "some")]
    pub(super) impact: Option<Option<i16>>,
    #[serde(default, deserialize_with = "some")]
    pub(super) urgency: Option<Option<i16>>,
    #[serde(default, deserialize_with = "some")]
    pub(super) type_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "some")]
    pub(super) assignee_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "some")]
    pub(super) client_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "some")]
    pub(super) site_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "some")]
    pub(super) contact_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "some")]
    pub(super) team_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "some")]
    pub(super) category_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "some")]
    pub(super) parent_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "some")]
    pub(super) due_at: Option<Option<DateTime<Utc>>>,
    /// Snooze until then (null wakes it).
    #[serde(default, deserialize_with = "some")]
    pub(super) follow_up_at: Option<Option<DateTime<Utc>>>,
    #[serde(default, deserialize_with = "some")]
    pub(super) estimated_minutes: Option<Option<i32>>,
    #[serde(default, deserialize_with = "some")]
    pub(super) contract_id: Option<Option<Uuid>>,
    /// default, billable or no_charge.
    pub(super) billing: Option<String>,
    /// The whole CC list.
    pub(super) cc: Option<Vec<String>>,
    /// With a move to a resolved or closed status: move the open children the same way, and
    /// give them this ticket's resolution if they have none.
    #[serde(default)]
    pub(super) cascade: bool,
}

pub(super) async fn name_of(db: &mut PgConnection, table: &str, id: Option<Uuid>) -> sqlx::Result<Value> {
    let Some(id) = id else { return Ok(Value::Null) };
    let name: Option<String> = sqlx::query_scalar(AssertSqlSafe(format!("SELECT name FROM {table} WHERE id = $1")))
        .bind(id)
        .fetch_optional(&mut *db)
        .await?;
    Ok(name.map(Value::String).unwrap_or(Value::Null))
}

pub(super) async fn change(db: &mut PgConnection, id: Uuid, author: &Author, field: &str, from: Value, to: Value) -> sqlx::Result<()> {
    tickets::add_event(db, id, "change", false, author, "", json!({ "field": field, "from": from, "to": to })).await.map(drop)
}

/// Applies `p` to the ticket as `u`, recording each change. Returns the new assignee when it
/// changed to someone else (to notify them).
pub(super) async fn apply(_st: &AppState, u: &User, db: &mut PgConnection, cur: &TicketRow, p: &Patch) -> ApiResult<Option<Uuid>> {
    let author = Author::user(u.id);
    let id = cur.id;
    if let Some(s) = &p.subject {
        let s = clean_subject(s)?;
        if s != cur.subject {
            sqlx::query("UPDATE tickets SET subject = $2 WHERE id = $1").bind(id).bind(&s).execute(&mut *db).await?;
            change(db, id, &author, "subject", json!(cur.subject), json!(s)).await?;
        }
    }
    // Client first: the site, contact, assignee, agents and pages are checked against the new one.
    let mut client = cur.client_id;
    if let Some(new) = p.client_id
        && new != cur.client_id
    {
        match new {
            Some(c) => {
                crate::api::access::client(u, c)?;
                let exists: bool =
                    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM clients WHERE id = $1)").bind(c).fetch_one(&mut *db).await?;
                if !exists {
                    return Err(ApiError::NotFound("client"));
                }
            }
            None if u.scope().is_some() => return Err(ApiError::BadRequest("choose a client".into())),
            None => {}
        }
        client = new;
        // What belonged to the old client no longer applies.
        sqlx::query(
            "UPDATE tickets SET client_id = $2,
                    site_id = CASE WHEN site_id IN (SELECT id FROM sites WHERE client_id = $2) THEN site_id END,
                    contact_id = CASE WHEN contact_id IN (SELECT id FROM contacts WHERE client_id = $2) THEN contact_id END
              WHERE id = $1",
        )
        .bind(id)
        .bind(client)
        .execute(&mut *db)
        .await?;
        sqlx::query(
            "DELETE FROM ticket_agents ta USING agents a JOIN sites s ON s.id = a.site_id
              WHERE ta.ticket_id = $1 AND a.id = ta.agent_id AND s.client_id IS DISTINCT FROM $2",
        )
        .bind(id)
        .bind(client)
        .execute(&mut *db)
        .await?;
        sqlx::query(
            "DELETE FROM ticket_docs td USING client_docs d
              WHERE td.ticket_id = $1 AND d.id = td.doc_id AND d.client_id IS DISTINCT FROM $2",
        )
        .bind(id)
        .bind(client)
        .execute(&mut *db)
        .await?;
        let (from, to) = (name_of(db, "clients", cur.client_id).await?, name_of(db, "clients", client).await?);
        change(db, id, &author, "client", from, to).await?;
    }
    let (site_now, contact_now): (Option<Uuid>, Option<Uuid>) =
        sqlx::query_as("SELECT site_id, contact_id FROM tickets WHERE id = $1").bind(id).fetch_one(&mut *db).await?;
    if let Some(s) = p.site_id
        && s != site_now
    {
        check_client_links(db, client, s, None).await?;
        sqlx::query("UPDATE tickets SET site_id = $2 WHERE id = $1").bind(id).bind(s).execute(&mut *db).await?;
        let (from, to) = (name_of(db, "sites", site_now).await?, name_of(db, "sites", s).await?);
        change(db, id, &author, "site", from, to).await?;
    }
    if let Some(c) = p.contact_id
        && c != contact_now
    {
        check_client_links(db, client, None, c).await?;
        sqlx::query("UPDATE tickets SET contact_id = $2 WHERE id = $1").bind(id).bind(c).execute(&mut *db).await?;
        let (from, to) = (name_of(db, "contacts", contact_now).await?, name_of(db, "contacts", c).await?);
        change(db, id, &author, "contact", from, to).await?;
    }
    // Board: keep the status's category on the new board.
    if let Some(bid) = p.board_id
        && bid != cur.board_id
    {
        let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM boards WHERE id = $1)").bind(bid).fetch_one(&mut *db).await?;
        // A restricted board the user may not see can't be moved to.
        if !exists || !u.can_see_board(bid) {
            return Err(ApiError::NotFound("board"));
        }
        let status = match p.status_id {
            Some(s) => s,
            None => tickets::status_of(db, bid, &cur.status_category)
                .await?
                .or(tickets::status_of(db, bid, "open").await?)
                .ok_or_else(|| ApiError::BadRequest("that board has no statuses".into()))?,
        };
        let on_board: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM board_statuses WHERE id = $1 AND board_id = $2)")
            .bind(status)
            .bind(bid)
            .fetch_one(&mut *db)
            .await?;
        if !on_board {
            return Err(ApiError::BadRequest("that status isn't on the board".into()));
        }
        sqlx::query("UPDATE tickets SET board_id = $2 WHERE id = $1").bind(id).bind(bid).execute(&mut *db).await?;
        let (from, to) = (name_of(db, "boards", Some(cur.board_id)).await?, name_of(db, "boards", Some(bid)).await?);
        change(db, id, &author, "board", from, to).await?;
        gate(db, id, status).await?;
        tickets::set_status(db, id, status, &author).await?;
        // A category not used on the new board no longer applies.
        let category: Option<Uuid> = sqlx::query_scalar("SELECT category_id FROM tickets WHERE id = $1").bind(id).fetch_one(&mut *db).await?;
        if let Some(c) = category
            && p.category_id.is_none()
            && !super::category_allowed(db, c, bid).await?
        {
            let from = category_path(db, Some(c)).await?;
            sqlx::query("UPDATE tickets SET category_id = NULL WHERE id = $1").bind(id).execute(&mut *db).await?;
            change(db, id, &author, "category", from, Value::Null).await?;
        }
    } else if let Some(s) = p.status_id {
        let on_board: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM board_statuses WHERE id = $1 AND board_id = $2)")
            .bind(s)
            .bind(cur.board_id)
            .fetch_one(&mut *db)
            .await?;
        if !on_board {
            return Err(ApiError::BadRequest("that status isn't on the ticket's board".into()));
        }
        crate::ticket_rules::check_move(db, u, id, s).await?;
        gate(db, id, s).await?;
        tickets::set_status(db, id, s, &author).await?;
    }
    if p.cascade && p.status_id.is_some() {
        cascade(db, id, &author).await?;
    }
    // Priority: explicit, else from impact × urgency when both are known.
    check_level(p.priority, "priority", 4)?;
    check_level(p.impact.flatten(), "impact", 3)?;
    check_level(p.urgency.flatten(), "urgency", 3)?;
    let impact = p.impact.unwrap_or(cur.impact);
    let urgency = p.urgency.unwrap_or(cur.urgency);
    if impact != cur.impact || urgency != cur.urgency {
        sqlx::query("UPDATE tickets SET impact = $2, urgency = $3 WHERE id = $1").bind(id).bind(impact).bind(urgency).execute(&mut *db).await?;
    }
    let priority = p.priority.or_else(|| match (impact, urgency) {
        (Some(i), Some(ur)) if impact != cur.impact || urgency != cur.urgency => Some(tickets::matrix_priority(i, ur)),
        _ => None,
    });
    if let Some(pr) = priority.filter(|pr| *pr != cur.priority) {
        sqlx::query("UPDATE tickets SET priority = $2 WHERE id = $1").bind(id).bind(pr).execute(&mut *db).await?;
        change(db, id, &author, "priority", json!(cur.priority), json!(pr)).await?;
    }
    if let Some(t) = p.type_id
        && t != cur.type_id
    {
        if let Some(tid) = t {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ticket_types WHERE id = $1)").bind(tid).fetch_one(&mut *db).await?;
            if !exists {
                return Err(ApiError::NotFound("ticket type"));
            }
        }
        sqlx::query("UPDATE tickets SET type_id = $2 WHERE id = $1").bind(id).bind(t).execute(&mut *db).await?;
        let (from, to) = (name_of(db, "ticket_types", cur.type_id).await?, name_of(db, "ticket_types", t).await?);
        change(db, id, &author, "type", from, to).await?;
    }
    let mut notify = None;
    let (assignee_now, board_now): (Option<Uuid>, Uuid) =
        sqlx::query_as("SELECT assignee_id, board_id FROM tickets WHERE id = $1").bind(id).fetch_one(&mut *db).await?;
    if let Some(a) = p.assignee_id
        && a != assignee_now
    {
        if let Some(uid) = a {
            check_assignee(db, uid, client, Some(board_now)).await?;
        }
        sqlx::query("UPDATE tickets SET assignee_id = $2 WHERE id = $1").bind(id).bind(a).execute(&mut *db).await?;
        // The owner isn't also a resource.
        sqlx::query("DELETE FROM ticket_assignees WHERE ticket_id = $1 AND user_id = $2").bind(id).bind(a).execute(&mut *db).await?;
        let (from, to) = (name_of(db, "users", assignee_now).await?, name_of(db, "users", a).await?);
        change(db, id, &author, "assignee", from, to).await?;
        notify = a.filter(|x| *x != u.id);
    } else if (client != cur.client_id || board_now != cur.board_id)
        && let Some(a) = assignee_now
        && check_assignee(db, a, client, Some(board_now)).await.is_err()
    {
        // The assignee can't see the new client, or the (restricted) board it moved to.
        sqlx::query("UPDATE tickets SET assignee_id = NULL WHERE id = $1").bind(id).execute(&mut *db).await?;
        let from = name_of(db, "users", Some(a)).await?;
        change(db, id, &author, "assignee", from, Value::Null).await?;
    }
    if let Some(t) = p.team_id
        && t != cur.team_id
    {
        if let Some(tid) = t {
            let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM teams WHERE id = $1)").bind(tid).fetch_one(&mut *db).await?;
            if !exists {
                return Err(ApiError::NotFound("team"));
            }
        }
        sqlx::query("UPDATE tickets SET team_id = $2 WHERE id = $1").bind(id).bind(t).execute(&mut *db).await?;
        let (from, to) = (name_of(db, "teams", cur.team_id).await?, name_of(db, "teams", t).await?);
        change(db, id, &author, "team", from, to).await?;
    }
    // Category: checked against the board the ticket is on now.
    if let Some(c) = p.category_id
        && c != cur.category_id
    {
        let board: Uuid = sqlx::query_scalar("SELECT board_id FROM tickets WHERE id = $1").bind(id).fetch_one(&mut *db).await?;
        if let Some(cid) = c {
            check_category(db, cid, board).await?;
        }
        let from = category_path(db, cur.category_id).await?;
        sqlx::query("UPDATE tickets SET category_id = $2 WHERE id = $1").bind(id).bind(c).execute(&mut *db).await?;
        let to = category_path(db, c).await?;
        change(db, id, &author, "category", from, to).await?;
    }
    if let Some(par) = p.parent_id
        && par != cur.parent_id
    {
        if let Some(pid) = par {
            check_parent(db, u, Some(id), pid, client).await?;
        }
        sqlx::query("UPDATE tickets SET parent_id = $2 WHERE id = $1").bind(id).bind(par).execute(&mut *db).await?;
        let from = json!(cur.parent_number);
        let to: Value = match par {
            Some(t) => json!(sqlx::query_scalar::<_, i64>("SELECT number FROM tickets WHERE id = $1").bind(t).fetch_one(&mut *db).await?),
            None => Value::Null,
        };
        change(db, id, &author, "parent", from, to).await?;
    }
    if let Some(d) = p.due_at
        && d != cur.due_at
    {
        sqlx::query("UPDATE tickets SET due_at = $2 WHERE id = $1").bind(id).bind(d).execute(&mut *db).await?;
        change(db, id, &author, "due", json!(cur.due_at), json!(d)).await?;
    }
    if let Some(f) = p.follow_up_at
        && f != cur.follow_up_at
    {
        sqlx::query("UPDATE tickets SET follow_up_at = $2 WHERE id = $1").bind(id).bind(f).execute(&mut *db).await?;
        change(db, id, &author, "follow_up", json!(cur.follow_up_at), json!(f)).await?;
    }
    if let Some(m) = p.estimated_minutes
        && m != cur.estimated_minutes
    {
        check_estimate(m)?;
        sqlx::query("UPDATE tickets SET estimated_minutes = $2 WHERE id = $1").bind(id).bind(m).execute(&mut *db).await?;
        change(db, id, &author, "estimate", json!(cur.estimated_minutes), json!(m)).await?;
    }
    let contract_now: Option<Uuid> = sqlx::query_scalar("SELECT contract_id FROM tickets WHERE id = $1").bind(id).fetch_one(&mut *db).await?;
    if let Some(c) = p.contract_id
        && c != contract_now
    {
        if let Some(cid) = c {
            check_contract(db, cid, client).await?;
        }
        sqlx::query("UPDATE tickets SET contract_id = $2 WHERE id = $1").bind(id).bind(c).execute(&mut *db).await?;
        let (from, to) = (name_of(db, "contracts", contract_now).await?, name_of(db, "contracts", c).await?);
        change(db, id, &author, "contract", from, to).await?;
    } else if client != cur.client_id
        && let Some(c) = contract_now
    {
        // Another client's agreement doesn't apply.
        let from = name_of(db, "contracts", Some(c)).await?;
        sqlx::query("UPDATE tickets SET contract_id = NULL WHERE id = $1").bind(id).execute(&mut *db).await?;
        change(db, id, &author, "contract", from, Value::Null).await?;
    }
    if let Some(b) = &p.billing
        && *b != cur.billing
    {
        check_billing(b)?;
        sqlx::query("UPDATE tickets SET billing = $2 WHERE id = $1").bind(id).bind(b).execute(&mut *db).await?;
        change(db, id, &author, "billing", json!(cur.billing), json!(b)).await?;
    }
    if let Some(cc) = &p.cc {
        let cc = clean_cc(cc)?;
        if cc != cur.cc {
            sqlx::query("UPDATE tickets SET cc = $2 WHERE id = $1").bind(id).bind(&cc).execute(&mut *db).await?;
            change(db, id, &author, "cc", json!(cur.cc), json!(cc)).await?;
        }
    }
    // Priority or client may have changed the SLA.
    crate::sla::refresh(db, id).await?;
    Ok(notify)
}

/// People are held to the status's requirements (a resolution, logged time) and, when
/// resolving, the ticket's required custom fields.
pub(super) async fn gate(db: &mut PgConnection, id: Uuid, status: Uuid) -> ApiResult<()> {
    match tickets::status_gate(db, id, status).await? {
        Some((field, msg)) => Err(ApiError::Field(field, msg.into())),
        None => crate::api::fields::resolve_gate(db, id, status).await,
    }
}

/// The ticket was resolved or closed with `cascade`: its open children follow, in the status of
/// the same category on their own board, taking the parent's resolution if they have none.
pub(super) async fn cascade(db: &mut PgConnection, id: Uuid, author: &Author) -> ApiResult<Vec<Uuid>> {
    let (category, resolution): (String, String) = sqlx::query_as(
        "SELECT s.category, t.resolution FROM tickets t JOIN board_statuses s ON s.id = t.status_id WHERE t.id = $1",
    )
    .bind(id)
    .fetch_one(&mut *db)
    .await?;
    if !tickets::DONE.contains(&category.as_str()) {
        return Ok(vec![]);
    }
    let children: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "SELECT t.id, t.board_id, t.resolution FROM tickets t JOIN board_statuses s ON s.id = t.status_id
          WHERE t.parent_id = $1 AND t.merged_into IS NULL AND s.category NOT IN ('resolved', 'closed') ORDER BY t.number",
    )
    .bind(id)
    .fetch_all(&mut *db)
    .await?;
    let mut moved = vec![];
    for (child, board, res) in children {
        if res.is_empty() && !resolution.is_empty() {
            sqlx::query("UPDATE tickets SET resolution = $2 WHERE id = $1").bind(child).bind(&resolution).execute(&mut *db).await?;
            tickets::add_event(db, child, "resolution", true, author, &resolution, json!({ "from_parent": id })).await?;
        }
        if let Some(s) = tickets::status_of(db, board, &category).await? {
            tickets::set_status(db, child, s, author).await?;
            moved.push(child);
        }
    }
    Ok(moved)
}

/// "Parent › Child" for the timeline, or null.
async fn category_path(db: &mut PgConnection, id: Option<Uuid>) -> sqlx::Result<Value> {
    let Some(id) = id else { return Ok(Value::Null) };
    let name: Option<String> = sqlx::query_scalar(
        "SELECT concat_ws(' › ', c3.name, c2.name, c.name) FROM ticket_categories c
           LEFT JOIN ticket_categories c2 ON c2.id = c.parent_id LEFT JOIN ticket_categories c3 ON c3.id = c2.parent_id WHERE c.id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *db)
    .await?;
    Ok(name.map(Value::String).unwrap_or(Value::Null))
}

pub async fn update(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(p): Json<Patch>) -> ApiResult<Json<TicketRow>> {
    u.require(Role::Technician)?;
    let cur = fetch(&st, &u, id).await?;
    let mut tx = st.db.begin().await?;
    sqlx::query("SELECT 1 FROM tickets WHERE id = $1 FOR UPDATE").bind(id).execute(&mut *tx).await?;
    let notify = apply(&st, &u, &mut tx, &cur, &p).await?;
    tx.commit().await?;
    after_change(&st, &u, id, notify).await;
    crate::ticket_rules::fire(&st, id, crate::ticket_rules::Trigger::Updated(cur.updated_at)).await;
    // Parents show their children, and children their parent.
    let now = fetch(&st, &u, id).await?;
    for t in [cur.parent_id, now.parent_id].into_iter().flatten().filter(|_| cur.parent_id != now.parent_id) {
        tickets::announce(&st, t).await;
    }
    if p.cascade {
        let children: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM tickets WHERE parent_id = $1").bind(id).fetch_all(&st.db).await?;
        for c in children {
            tickets::announce(&st, c).await;
        }
    }
    Ok(Json(now))
}

pub(super) async fn after_change(st: &AppState, u: &User, id: Uuid, notify: Option<Uuid>) {
    if let Some(a) = notify
        && let Err(e) = crate::email::queue_assigned(st, id, a, &u.name).await
    {
        tracing::warn!("queueing assignment email: {e:#}");
    }
    tickets::announce(st, id).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_tells_null_from_missing() {
        let p: Patch = serde_json::from_value(json!({ "assignee_id": null })).unwrap();
        assert_eq!(p.assignee_id, Some(None));
        assert!(p.contact_id.is_none());
        let p: Patch = serde_json::from_value(json!({ "contact_id": Uuid::nil() })).unwrap();
        assert_eq!(p.contact_id, Some(Some(Uuid::nil())));
    }
}
