//! Field changes, each recorded on the timeline.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, PgConnection};
use uuid::Uuid;

use super::{TicketRow, check_assignee, check_client_links, check_level, clean_subject, fetch};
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
        if !exists {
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
        tickets::set_status(db, id, status, &author).await?;
    } else if let Some(s) = p.status_id {
        let on_board: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM board_statuses WHERE id = $1 AND board_id = $2)")
            .bind(s)
            .bind(cur.board_id)
            .fetch_one(&mut *db)
            .await?;
        if !on_board {
            return Err(ApiError::BadRequest("that status isn't on the ticket's board".into()));
        }
        tickets::set_status(db, id, s, &author).await?;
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
    let assignee_now: Option<Uuid> = sqlx::query_scalar("SELECT assignee_id FROM tickets WHERE id = $1").bind(id).fetch_one(&mut *db).await?;
    if let Some(a) = p.assignee_id
        && a != assignee_now
    {
        if let Some(uid) = a {
            check_assignee(db, uid, client).await?;
        }
        sqlx::query("UPDATE tickets SET assignee_id = $2 WHERE id = $1").bind(id).bind(a).execute(&mut *db).await?;
        let (from, to) = (name_of(db, "users", assignee_now).await?, name_of(db, "users", a).await?);
        change(db, id, &author, "assignee", from, to).await?;
        notify = a.filter(|x| *x != u.id);
    } else if client != cur.client_id
        && let Some(a) = assignee_now
        && check_assignee(db, a, client).await.is_err()
    {
        // The assignee can't see the new client.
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
    // Priority or client may have changed the SLA.
    crate::sla::refresh(db, id).await?;
    Ok(notify)
}

pub async fn update(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(p): Json<Patch>) -> ApiResult<Json<TicketRow>> {
    u.require(Role::Technician)?;
    let cur = fetch(&st, &u, id).await?;
    let mut tx = st.db.begin().await?;
    sqlx::query("SELECT 1 FROM tickets WHERE id = $1 FOR UPDATE").bind(id).execute(&mut *tx).await?;
    let notify = apply(&st, &u, &mut tx, &cur, &p).await?;
    tx.commit().await?;
    after_change(&st, &u, id, notify).await;
    Ok(Json(fetch(&st, &u, id).await?))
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
