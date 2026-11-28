//! Linked agents and documentation pages, jobs and sessions started from a ticket, merge and split.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{TicketRow, clean_subject, fetch, visible};
use crate::auth::{self, Role, User};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::tickets::{self, Author, NewTicket};

// ---------------------------------------------------------------------------
// Agents, documentation pages, merge
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct AgentLink {
    agent_id: Uuid,
}

pub async fn link_agent(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<AgentLink>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    let client = visible(&st, &u, id).await?;
    let agent_client = crate::api::access::agent(&st, &u, b.agent_id).await?;
    if client != Some(agent_client) {
        return Err(ApiError::BadRequest("the agent must belong to the ticket's client".into()));
    }
    let mut tx = st.db.begin().await?;
    let added = sqlx::query("INSERT INTO ticket_agents (ticket_id, agent_id, added_by) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
        .bind(id)
        .bind(b.agent_id)
        .bind(u.id)
        .execute(&mut *tx)
        .await?
        .rows_affected()
        > 0;
    if added {
        let host: String = sqlx::query_scalar("SELECT hostname FROM agents WHERE id = $1").bind(b.agent_id).fetch_one(&mut *tx).await?;
        tickets::add_event(&mut tx, id, "agent", false, &Author::user(u.id), "", json!({ "agent_id": b.agent_id, "hostname": host, "linked": true }))
            .await?;
    }
    tx.commit().await?;
    tickets::announce(&st, id).await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn unlink_agent(State(st): State<Arc<AppState>>, u: User, Path((id, agent_id)): Path<(Uuid, Uuid)>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    visible(&st, &u, id).await?;
    let mut tx = st.db.begin().await?;
    let removed = sqlx::query("DELETE FROM ticket_agents WHERE ticket_id = $1 AND agent_id = $2")
        .bind(id)
        .bind(agent_id)
        .execute(&mut *tx)
        .await?
        .rows_affected()
        > 0;
    if !removed {
        return Err(ApiError::NotFound("linked agent"));
    }
    let host: Option<String> = sqlx::query_scalar("SELECT hostname FROM agents WHERE id = $1").bind(agent_id).fetch_optional(&mut *tx).await?;
    tickets::add_event(&mut tx, id, "agent", false, &Author::user(u.id), "", json!({ "agent_id": agent_id, "hostname": host, "linked": false }))
        .await?;
    tx.commit().await?;
    tickets::announce(&st, id).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct DocLink {
    doc_id: Uuid,
}

/// Links one of the client's documentation pages (a runbook, the network overview) to the ticket.
pub async fn link_doc(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<DocLink>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    let client = visible(&st, &u, id).await?;
    let doc_client = crate::api::access::doc(&st, &u, b.doc_id).await?;
    if client != Some(doc_client) {
        return Err(ApiError::BadRequest("the page must belong to the ticket's client".into()));
    }
    let mut tx = st.db.begin().await?;
    let added = sqlx::query("INSERT INTO ticket_docs (ticket_id, doc_id, added_by) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
        .bind(id)
        .bind(b.doc_id)
        .bind(u.id)
        .execute(&mut *tx)
        .await?
        .rows_affected()
        > 0;
    if added {
        let title: String = sqlx::query_scalar("SELECT title FROM client_docs WHERE id = $1").bind(b.doc_id).fetch_one(&mut *tx).await?;
        tickets::add_event(&mut tx, id, "doc", false, &Author::user(u.id), "", json!({ "doc_id": b.doc_id, "title": title, "linked": true }))
            .await?;
    }
    tx.commit().await?;
    tickets::announce(&st, id).await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn unlink_doc(State(st): State<Arc<AppState>>, u: User, Path((id, doc_id)): Path<(Uuid, Uuid)>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    visible(&st, &u, id).await?;
    let mut tx = st.db.begin().await?;
    let removed = sqlx::query("DELETE FROM ticket_docs WHERE ticket_id = $1 AND doc_id = $2")
        .bind(id)
        .bind(doc_id)
        .execute(&mut *tx)
        .await?
        .rows_affected()
        > 0;
    if !removed {
        return Err(ApiError::NotFound("linked page"));
    }
    let title: Option<String> = sqlx::query_scalar("SELECT title FROM client_docs WHERE id = $1").bind(doc_id).fetch_optional(&mut *tx).await?;
    tickets::add_event(&mut tx, id, "doc", false, &Author::user(u.id), "", json!({ "doc_id": doc_id, "title": title, "linked": false }))
        .await?;
    tx.commit().await?;
    tickets::announce(&st, id).await;
    Ok(Json(json!({ "ok": true })))
}

/// A script started from the ticket (`POST /jobs` with `ticket_id`): note it and link the agent.
pub async fn job_started(st: &AppState, u: &User, ticket: Uuid, job: Uuid, agent: Uuid, script: Option<Uuid>) -> ApiResult<()> {
    let mut tx = st.db.begin().await?;
    sqlx::query("INSERT INTO ticket_agents (ticket_id, agent_id, added_by) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
        .bind(ticket)
        .bind(agent)
        .bind(u.id)
        .execute(&mut *tx)
        .await?;
    let (host, script_name): (String, Option<String>) =
        sqlx::query_as("SELECT a.hostname, (SELECT name FROM scripts WHERE id = $2) FROM agents a WHERE a.id = $1")
            .bind(agent)
            .bind(script)
            .fetch_one(&mut *tx)
            .await?;
    tickets::add_event(
        &mut tx,
        ticket,
        "job",
        false,
        &Author::user(u.id),
        "",
        json!({ "job_id": job, "agent_id": agent, "hostname": host, "script": script_name, "status": "started" }),
    )
    .await?;
    tx.commit().await?;
    tickets::announce(st, ticket).await;
    Ok(())
}

/// A terminal or remote desktop session started from a ticket: the ticket must be visible and
/// belong to the agent's client. Links the agent. Returns the ticket to record the session on.
pub async fn session_ticket(st: &AppState, u: &User, ticket: Option<Uuid>, agent: Uuid) -> ApiResult<Option<Uuid>> {
    let Some(t) = ticket else { return Ok(None) };
    let client = visible(st, u, t).await?;
    let agent_client = crate::api::access::agent(st, u, agent).await?;
    if client != Some(agent_client) {
        return Err(ApiError::BadRequest("the agent must belong to the ticket's client".into()));
    }
    sqlx::query("INSERT INTO ticket_agents (ticket_id, agent_id, added_by) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
        .bind(t)
        .bind(agent)
        .bind(u.id)
        .execute(&st.db)
        .await?;
    Ok(Some(t))
}

#[derive(Deserialize)]
pub struct MergeIn {
    /// The ticket this one is merged into.
    into: Uuid,
}

/// Merges a duplicate into another ticket: its timeline, attachments, agents, pages and email thread
/// move over, and it's closed with a pointer to the other.
pub async fn merge(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<MergeIn>) -> ApiResult<Json<TicketRow>> {
    u.require(Role::Technician)?;
    if id == b.into {
        return Err(ApiError::BadRequest("a ticket can't be merged into itself".into()));
    }
    let src = fetch(&st, &u, id).await?;
    let dst = fetch(&st, &u, b.into).await?;
    if src.merged_into.is_some() || dst.merged_into.is_some() {
        return Err(ApiError::BadRequest("that ticket was already merged".into()));
    }
    if src.client_id.is_some() && dst.client_id.is_some() && src.client_id != dst.client_id {
        return Err(ApiError::BadRequest("both tickets must belong to the same client".into()));
    }
    let author = Author::user(u.id);
    let mut tx = st.db.begin().await?;
    sqlx::query("SELECT 1 FROM tickets WHERE id IN ($1, $2) ORDER BY id FOR UPDATE").bind(id).bind(b.into).execute(&mut *tx).await?;
    sqlx::query("UPDATE ticket_events SET ticket_id = $2 WHERE ticket_id = $1").bind(id).bind(b.into).execute(&mut *tx).await?;
    sqlx::query("UPDATE ticket_attachments SET ticket_id = $2 WHERE ticket_id = $1").bind(id).bind(b.into).execute(&mut *tx).await?;
    sqlx::query("UPDATE email_messages SET ticket_id = $2 WHERE ticket_id = $1").bind(id).bind(b.into).execute(&mut *tx).await?;
    sqlx::query("UPDATE jobs SET ticket_id = $2 WHERE ticket_id = $1").bind(id).bind(b.into).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO ticket_agents (ticket_id, agent_id, added_by, added_at)
         SELECT $2, agent_id, added_by, added_at FROM ticket_agents WHERE ticket_id = $1 ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(b.into)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM ticket_agents WHERE ticket_id = $1").bind(id).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO ticket_docs (ticket_id, doc_id, added_by, added_at)
         SELECT $2, doc_id, added_by, added_at FROM ticket_docs WHERE ticket_id = $1 ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(b.into)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM ticket_docs WHERE ticket_id = $1").bind(id).execute(&mut *tx).await?;
    // Children move to the survivor (or, when the survivor is a child itself, to its parent:
    // tickets nest one level). A survivor that was this ticket's child stops being one.
    sqlx::query("UPDATE tickets SET parent_id = NULL WHERE id = $2 AND parent_id = $1").bind(id).bind(b.into).execute(&mut *tx).await?;
    sqlx::query("UPDATE tickets SET parent_id = coalesce((SELECT parent_id FROM tickets WHERE id = $2), $2) WHERE parent_id = $1 AND id <> $2")
        .bind(id)
        .bind(b.into)
        .execute(&mut *tx)
        .await?;
    for table in ["ticket_assignees", "ticket_followers"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO {table} (ticket_id, user_id) SELECT $2, user_id FROM {table} WHERE ticket_id = $1
               AND user_id IS DISTINCT FROM (SELECT assignee_id FROM tickets WHERE id = $2) ON CONFLICT DO NOTHING"
        )))
        .bind(id)
        .bind(b.into)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        "UPDATE tickets d SET cc = (SELECT coalesce(array_agg(DISTINCT a), '{}') FROM (SELECT unnest(d.cc || s.cc) AS a LIMIT 20) x)
           FROM tickets s WHERE d.id = $2 AND s.id = $1 AND cardinality(s.cc) > 0",
    )
    .bind(id)
    .bind(b.into)
    .execute(&mut *tx)
    .await?;
    // A triage duplicate takes the other's client; the other takes its contact if it had none.
    sqlx::query(
        "UPDATE tickets d SET contact_id = coalesce(d.contact_id, s.contact_id),
                first_response_at = least(d.first_response_at, s.first_response_at)
           FROM tickets s WHERE d.id = $2 AND s.id = $1",
    )
    .bind(id)
    .bind(b.into)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE tickets SET merged_into = $2, client_id = coalesce(client_id, $3) WHERE id = $1")
        .bind(id)
        .bind(b.into)
        .bind(dst.client_id)
        .execute(&mut *tx)
        .await?;
    if let Some(closed) = tickets::status_of(&mut tx, src.board_id, "closed").await? {
        tickets::set_status(&mut tx, id, closed, &author).await?;
    }
    tickets::add_event(&mut tx, id, "merge", false, &author, "", json!({ "into": b.into, "into_number": dst.number })).await?;
    tickets::add_event(&mut tx, b.into, "merge", false, &author, "", json!({ "from": id, "from_number": src.number, "subject": src.subject }))
        .await?;
    // Rebuild the search vector from the combined timeline.
    sqlx::query("UPDATE tickets SET subject = subject WHERE id = $1").bind(b.into).execute(&mut *tx).await?;
    tx.commit().await?;
    auth::audit(&st.db, Some(u.id), "ticket.merge", Some(("ticket", id)), json!({ "into": b.into })).await;
    tickets::announce(&st, id).await;
    tickets::announce(&st, b.into).await;
    Ok(Json(fetch(&st, &u, b.into).await?))
}

#[derive(Deserialize)]
pub struct SplitIn {
    /// The timeline entry that becomes the new ticket's request.
    event_id: i64,
    subject: Option<String>,
}

/// Splits a timeline entry (usually a client's message about something else) into a new ticket
/// for the same client and contact. Its attachments move with it; both tickets note the split.
pub async fn split(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<SplitIn>) -> ApiResult<Json<TicketRow>> {
    u.require(Role::Technician)?;
    let src = fetch(&st, &u, id).await?;
    #[allow(clippy::type_complexity)]
    let ev: Option<(String, bool, String, Option<Uuid>, Option<Uuid>, String)> = sqlx::query_as(
        "SELECT kind, public, body, author_id, author_contact_id, author_name FROM ticket_events WHERE id = $1 AND ticket_id = $2",
    )
    .bind(b.event_id)
    .bind(id)
    .fetch_optional(&st.db)
    .await?;
    let Some((kind, public, body, author_id, author_contact, author_name)) = ev else { return Err(ApiError::NotFound("timeline entry")) };
    if !matches!(kind.as_str(), "created" | "message" | "reply" | "note") {
        return Err(ApiError::BadRequest("only messages, replies and notes can be split off".into()));
    }
    let subject = match b.subject.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => clean_subject(s)?,
        None => {
            let first = body.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("Split from another ticket");
            clean_subject(&first.chars().take(120).collect::<String>())?
        }
    };
    let mut tx = st.db.begin().await?;
    let contact = author_contact.or(src.contact_id);
    let created = tickets::create(
        &mut tx,
        NewTicket {
            client_id: src.client_id,
            site_id: src.site_id,
            contact_id: contact.filter(|_| src.client_id.is_some()),
            board_id: src.board_id,
            type_id: src.type_id,
            priority: src.priority,
            subject,
            body,
            body_public: public,
            source: "dashboard",
            requester_name: src.requester_name.clone(),
            requester_email: src.requester_email.clone(),
            created_by: Some(u.id),
            author: Author { user_id: author_id, contact_id: author_contact, name: author_name },
            team_id: src.team_id,
            ..Default::default()
        },
    )
    .await?;
    sqlx::query("UPDATE ticket_attachments SET ticket_id = $2, event_id = $3 WHERE event_id = $1")
        .bind(b.event_id)
        .bind(created.id)
        .bind(created.event_id)
        .execute(&mut *tx)
        .await?;
    // Replies to the split-off message's email thread keep landing on the old ticket; new mail
    // carries the new ticket's tag.
    let author = Author::user(u.id);
    tickets::add_event(&mut tx, id, "split", false, &author, "", json!({ "to": created.id, "to_number": created.number, "event_id": b.event_id }))
        .await?;
    tickets::add_event(&mut tx, created.id, "split", false, &author, "", json!({ "from": id, "from_number": src.number })).await?;
    tx.commit().await?;
    auth::audit(&st.db, Some(u.id), "ticket.split", Some(("ticket", id)), json!({ "into": created.id })).await;
    tickets::notify_created(&st, created.id).await;
    tickets::announce(&st, id).await;
    tickets::announce(&st, created.id).await;
    Ok(Json(fetch(&st, &u, created.id).await?))
}

// ---------------------------------------------------------------------------
// Ticket links: related to, duplicate of, caused by, blocks
// ---------------------------------------------------------------------------

pub const LINK_KINDS: &[&str] = &["related", "duplicate", "caused_by", "blocks"];

/// How a link reads from one side: `outgoing` is the ticket that made it.
pub fn link_label(kind: &str, outgoing: bool) -> &'static str {
    match (kind, outgoing) {
        ("duplicate", true) => "Duplicate of",
        ("duplicate", false) => "Duplicated by",
        ("caused_by", true) => "Caused by",
        ("caused_by", false) => "Causes",
        ("blocks", true) => "Blocks",
        ("blocks", false) => "Blocked by",
        _ => "Related to",
    }
}

#[derive(Deserialize)]
pub struct TicketLinkIn {
    /// The other ticket, by id or by number.
    other_id: Option<Uuid>,
    number: Option<i64>,
    #[serde(default = "related")]
    kind: String,
}

fn related() -> String {
    "related".into()
}

/// `POST /tickets/{id}/links`: links two tickets the user can see (one link per pair; linking
/// again replaces the kind). Both timelines note it.
pub async fn link_ticket(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<TicketLinkIn>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    if !LINK_KINDS.contains(&b.kind.as_str()) {
        return Err(ApiError::BadRequest(format!("kind must be one of {}", LINK_KINDS.join(", "))));
    }
    let this = fetch(&st, &u, id).await?;
    let other = match (b.other_id, b.number) {
        (Some(o), _) => o,
        (None, Some(n)) => sqlx::query_scalar("SELECT id FROM tickets WHERE number = $1").bind(n).fetch_optional(&st.db).await?.ok_or(ApiError::NotFound("ticket"))?,
        (None, None) => return Err(ApiError::BadRequest("name the other ticket (other_id or number)".into())),
    };
    if other == id {
        return Err(ApiError::BadRequest("a ticket can't be linked to itself".into()));
    }
    let that = fetch(&st, &u, other).await?;
    let author = Author::user(u.id);
    let mut tx = st.db.begin().await?;
    sqlx::query("SELECT 1 FROM tickets WHERE id IN ($1, $2) ORDER BY id FOR UPDATE").bind(id).bind(other).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM ticket_links WHERE (ticket_id = $1 AND other_id = $2) OR (ticket_id = $2 AND other_id = $1)")
        .bind(id)
        .bind(other)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO ticket_links (ticket_id, other_id, kind, created_by) VALUES ($1, $2, $3, $4)")
        .bind(id)
        .bind(other)
        .bind(&b.kind)
        .bind(u.id)
        .execute(&mut *tx)
        .await?;
    for (t, o, out) in [(&this, &that, true), (&that, &this, false)] {
        let label = link_label(&b.kind, out);
        tickets::add_event(
            &mut tx,
            t.id,
            "link",
            false,
            &author,
            &format!("{label} T-{}.", o.number),
            json!({ "other_id": o.id, "other_number": o.number, "kind": b.kind, "outgoing": out, "label": label, "linked": true }),
        )
        .await?;
    }
    tx.commit().await?;
    tickets::announce(&st, id).await;
    tickets::announce(&st, other).await;
    Ok(Json(json!({ "ok": true, "other_id": other, "kind": b.kind })))
}

/// `DELETE /tickets/{id}/links/{other_id}`: removes the link, whichever side made it.
pub async fn unlink_ticket(State(st): State<Arc<AppState>>, u: User, Path((id, other)): Path<(Uuid, Uuid)>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    let this = fetch(&st, &u, id).await?;
    visible(&st, &u, other).await?;
    let mut tx = st.db.begin().await?;
    let gone: Option<(Uuid, String)> = sqlx::query_as(
        "DELETE FROM ticket_links WHERE (ticket_id = $1 AND other_id = $2) OR (ticket_id = $2 AND other_id = $1) RETURNING ticket_id, kind",
    )
    .bind(id)
    .bind(other)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((maker, kind)) = gone else { return Err(ApiError::NotFound("ticket link")) };
    let other_number: i64 = sqlx::query_scalar("SELECT number FROM tickets WHERE id = $1").bind(other).fetch_one(&mut *tx).await?;
    let author = Author::user(u.id);
    for (t, o, n) in [(id, other, other_number), (other, id, this.number)] {
        tickets::add_event(
            &mut tx,
            t,
            "link",
            false,
            &author,
            &format!("Unlinked T-{n}."),
            json!({ "other_id": o, "other_number": n, "kind": kind, "outgoing": t == maker, "linked": false }),
        )
        .await?;
    }
    tx.commit().await?;
    tickets::announce(&st, id).await;
    tickets::announce(&st, other).await;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_read_from_both_sides() {
        assert_eq!(link_label("blocks", true), "Blocks");
        assert_eq!(link_label("blocks", false), "Blocked by");
        assert_eq!(link_label("duplicate", false), "Duplicated by");
        assert_eq!((link_label("related", true), link_label("related", false)), ("Related to", "Related to"));
        assert!(LINK_KINDS.iter().all(|k| !link_label(k, true).is_empty()));
    }
}
