//! The ticket page's context and actions (docs/design/ticketing-revamp.md, T4): the contact's
//! other tickets, the devices they use, tickets on the same devices, the internal summary,
//! pinned timeline entries, and turning a ticket into a knowledge base article or a project task.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, PgConnection};
use uuid::Uuid;

use super::{FROM, VISIBLE, fetch, visible};
use crate::auth::{self, Role, User};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::tickets::{self, Author};

// ---------------------------------------------------------------------------
// Context: the contact's tickets, their devices, tickets on the same devices
// ---------------------------------------------------------------------------

/// A ticket in a short list (the contact's others, the same device's).
#[derive(Serialize, sqlx::FromRow)]
pub struct BriefTicket {
    id: Uuid,
    number: i64,
    subject: String,
    status_name: String,
    status_category: String,
    priority: i16,
    assignee_name: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    resolved_at: Option<DateTime<Utc>>,
}

const BRIEF: &str = "t.id, t.number, t.subject, bs.name AS status_name, bs.category AS status_category, t.priority, ua.name AS assignee_name,
     t.created_at, t.updated_at, t.resolved_at";

/// A device that may be the contact's, and why we think so.
#[derive(Serialize, sqlx::FromRow)]
pub struct DeviceSuggestion {
    id: Uuid,
    hostname: String,
    site_name: String,
    os_name: String,
    last_seen: Option<DateTime<Utc>>,
    /// Intune lists the contact as the device's primary user.
    by_mdm: bool,
    /// The logged-in user that matched the contact, if that's why.
    by_login: Option<String>,
    /// The contact's earlier tickets it was linked to.
    on_tickets: i64,
    online: bool,
    /// Already linked to this ticket (context only).
    linked: bool,
}

/// Agents of the contact's client that are probably theirs, best match first. There is no
/// owner on an agent, so these are suggestions, from (in order of trust): Intune's primary
/// user matching the contact's email; a logged-in user matching their email, directory
/// username or UPN, or a username made from their address or name (`ann.lopez`, `alopez`,
/// `annlopez`, `ann`); and devices linked to their earlier tickets.
pub(crate) async fn device_suggestions(db: &mut PgConnection, contact: Uuid, ticket: Option<Uuid>) -> sqlx::Result<Vec<DeviceSuggestion>> {
    sqlx::query_as(
        "WITH c AS (
             SELECT id, client_id, lower(email) AS email, lower(split_part(email, '@', 1)) AS local,
                    lower(split_part(trim(name), ' ', 1)) AS first, lower(regexp_replace(trim(name), '^.*\\s', '')) AS last
               FROM contacts WHERE id = $1),
         names AS (
             SELECT x FROM c, LATERAL unnest(ARRAY[c.local, c.email, c.first || '.' || c.last, left(c.first, 1) || c.last, c.first || c.last,
                                                   CASE WHEN c.first <> c.last THEN c.first END]) x
              WHERE x IS NOT NULL AND char_length(x) >= 3
             UNION SELECT lower(iu.username) FROM identity_users iu WHERE iu.contact_id = $1 AND iu.username <> '' AND iu.deleted_at IS NULL
             UNION SELECT lower(iu.upn) FROM identity_users iu WHERE iu.contact_id = $1 AND iu.upn <> '' AND iu.deleted_at IS NULL),
         hits AS (
             SELECT a.id, a.hostname, s.name AS site_name, a.os_name, a.last_seen_at AS last_seen, a.online,
                    EXISTS (SELECT 1 FROM mdm_devices m, c WHERE m.agent_id = a.id AND c.email <> '' AND lower(m.user_upn) = c.email) AS by_mdm,
                    (SELECT st.term FROM agent_search_terms st WHERE st.agent_id = a.id AND st.kind = 'user'
                        AND (lower(st.term) IN (SELECT x FROM names) OR lower(regexp_replace(st.term, '^.*\\\\', '')) IN (SELECT x FROM names))
                      ORDER BY st.term LIMIT 1) AS by_login,
                    (SELECT count(*) FROM ticket_agents ta JOIN tickets t ON t.id = ta.ticket_id
                      WHERE ta.agent_id = a.id AND t.contact_id = $1 AND t.id IS DISTINCT FROM $2) AS on_tickets,
                    EXISTS (SELECT 1 FROM ticket_agents ta WHERE ta.agent_id = a.id AND ta.ticket_id = $2) AS linked
               FROM agents a JOIN sites s ON s.id = a.site_id JOIN c ON s.client_id = c.client_id)
         SELECT * FROM hits WHERE by_mdm OR by_login IS NOT NULL OR on_tickets > 0
          ORDER BY by_mdm DESC, by_login IS NOT NULL DESC, on_tickets DESC, lower(hostname) LIMIT 10",
    )
    .bind(contact)
    .bind(ticket)
    .fetch_all(&mut *db)
    .await
}

#[derive(Serialize)]
pub struct TicketContext {
    /// The contact's other open tickets (up to 10) and last five finished ones.
    contact_open: Vec<BriefTicket>,
    contact_closed: Vec<BriefTicket>,
    /// The contact's devices, as suggestions.
    devices: Vec<DeviceSuggestion>,
    /// Other tickets on this ticket's linked devices in the last 30 days.
    device_tickets: Vec<BriefTicket>,
}

/// `GET /tickets/{id}/context`: what the left column shows besides the ticket itself.
pub async fn context(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<TicketContext>> {
    let t = fetch(&st, &u, id).await?;
    let mut db = st.db.acquire().await?;
    let (contact_open, contact_closed, devices) = match t.contact_id {
        Some(c) => {
            let open = sqlx::query_as(AssertSqlSafe(format!(
                "SELECT {BRIEF} {FROM} WHERE {VISIBLE} AND t.contact_id = $2 AND t.id <> $3 AND t.merged_into IS NULL
                   AND bs.category NOT IN ('resolved', 'closed') ORDER BY t.updated_at DESC LIMIT 10"
            )))
            .bind(u.scope())
            .bind(c)
            .bind(id)
            .fetch_all(&mut *db)
            .await?;
            let closed = sqlx::query_as(AssertSqlSafe(format!(
                "SELECT {BRIEF} {FROM} WHERE {VISIBLE} AND t.contact_id = $2 AND t.id <> $3 AND t.merged_into IS NULL
                   AND bs.category IN ('resolved', 'closed') ORDER BY coalesce(t.resolved_at, t.updated_at) DESC LIMIT 5"
            )))
            .bind(u.scope())
            .bind(c)
            .bind(id)
            .fetch_all(&mut *db)
            .await?;
            (open, closed, device_suggestions(&mut db, c, Some(id)).await?)
        }
        None => (vec![], vec![], vec![]),
    };
    let device_tickets = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT {BRIEF} {FROM} WHERE {VISIBLE} AND t.id <> $2 AND t.merged_into IS NULL AND t.created_at > now() - interval '30 days'
           AND EXISTS (SELECT 1 FROM ticket_agents x JOIN ticket_agents y ON y.agent_id = x.agent_id WHERE x.ticket_id = $2 AND y.ticket_id = t.id)
         ORDER BY t.created_at DESC LIMIT 10"
    )))
    .bind(u.scope())
    .bind(id)
    .fetch_all(&mut *db)
    .await?;
    Ok(Json(TicketContext { contact_open, contact_closed, devices, device_tickets }))
}

#[derive(Deserialize)]
pub struct DevicesQuery {
    contact_id: Uuid,
}

/// `GET /tickets/devices?contact_id=`: the contact's devices, for the new-ticket form.
pub async fn contact_devices(State(st): State<Arc<AppState>>, u: User, Query(q): Query<DevicesQuery>) -> ApiResult<Json<Vec<DeviceSuggestion>>> {
    u.require(Role::Technician)?;
    let client: Option<Uuid> = sqlx::query_scalar("SELECT client_id FROM contacts WHERE id = $1").bind(q.contact_id).fetch_optional(&st.db).await?;
    if !client.is_some_and(|c| u.can_see_client(c)) {
        return Err(ApiError::NotFound("contact"));
    }
    let mut db = st.db.acquire().await?;
    Ok(Json(device_suggestions(&mut db, q.contact_id, None).await?))
}

// ---------------------------------------------------------------------------
// Internal summary and pinned entries
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct SummaryIn {
    summary: String,
}

/// `PUT /tickets/{id}/summary`: the internal state of play, shown at the top of the conversation.
pub async fn put_summary(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<SummaryIn>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    visible(&st, &u, id).await?;
    let summary = b.summary.trim().to_string();
    if summary.chars().count() > 4000 {
        return Err(ApiError::BadRequest("the summary is limited to 4,000 characters".into()));
    }
    let mut tx = st.db.begin().await?;
    let cur: String = sqlx::query_scalar("SELECT summary FROM tickets WHERE id = $1 FOR UPDATE").bind(id).fetch_one(&mut *tx).await?;
    if cur != summary {
        sqlx::query("UPDATE tickets SET summary = $2 WHERE id = $1").bind(id).bind(&summary).execute(&mut *tx).await?;
        let short = |s: &str| -> Value {
            if s.is_empty() {
                return Value::Null;
            }
            let mut out: String = s.lines().next().unwrap_or("").chars().take(80).collect();
            if out.chars().count() < s.chars().count() {
                out.push('…');
            }
            json!(out)
        };
        tickets::add_event(&mut tx, id, "change", false, &Author::user(u.id), "", json!({ "field": "summary", "from": short(&cur), "to": short(&summary) }))
            .await?;
    }
    tx.commit().await?;
    tickets::announce(&st, id).await;
    Ok(Json(json!({ "summary": summary })))
}

/// At most this many pinned entries per ticket.
const MAX_PINNED: i64 = 20;

#[derive(Deserialize)]
pub struct PinIn {
    pinned: bool,
}

/// `PUT /tickets/{id}/events/{event_id}/pin`: pins an entry to the top of the conversation
/// (`data.pinned`), or unpins it.
pub async fn pin_event(State(st): State<Arc<AppState>>, u: User, Path((id, event)): Path<(Uuid, i64)>, Json(b): Json<PinIn>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    visible(&st, &u, id).await?;
    let mut tx = st.db.begin().await?;
    sqlx::query("SELECT 1 FROM tickets WHERE id = $1 FOR UPDATE").bind(id).execute(&mut *tx).await?;
    if b.pinned {
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM ticket_events WHERE ticket_id = $1 AND (data->>'pinned')::boolean IS TRUE")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
        if n >= MAX_PINNED {
            return Err(ApiError::BadRequest(format!("at most {MAX_PINNED} pinned entries per ticket")));
        }
    }
    let sql = if b.pinned {
        "UPDATE ticket_events SET data = data || jsonb_build_object('pinned', true, 'pinned_by', $3::text, 'pinned_at', now()) WHERE id = $1 AND ticket_id = $2"
    } else {
        "UPDATE ticket_events SET data = data - 'pinned' - 'pinned_by' - 'pinned_at' WHERE id = $1 AND ticket_id = $2"
    };
    let n = sqlx::query(sql).bind(event).bind(id).bind(&u.name).execute(&mut *tx).await?.rows_affected();
    if n == 0 {
        return Err(ApiError::NotFound("timeline entry"));
    }
    tx.commit().await?;
    tickets::announce(&st, id).await;
    Ok(Json(json!({ "pinned": b.pinned })))
}

// ---------------------------------------------------------------------------
// Tags
// ---------------------------------------------------------------------------

/// The ticket's tags: `[{id, name, color}]`.
pub(crate) async fn tags_of(db: &mut PgConnection, id: Uuid) -> sqlx::Result<Value> {
    sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(jsonb_build_object('id', g.id, 'name', g.name, 'color', g.color) ORDER BY lower(g.name)), '[]')
           FROM ticket_tags tt JOIN tags g ON g.id = tt.tag_id WHERE tt.ticket_id = $1",
    )
    .bind(id)
    .fetch_one(&mut *db)
    .await
}

#[derive(Deserialize)]
pub struct TagsIn {
    tag_ids: Vec<Uuid>,
}

/// `PUT /tickets/{id}/tags`: the whole list of the ticket's tags (the MSP-wide tags).
pub async fn put_tags(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<TagsIn>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    visible(&st, &u, id).await?;
    let mut want: Vec<Uuid> = vec![];
    for t in b.tag_ids {
        if !want.contains(&t) {
            want.push(t);
        }
    }
    if want.len() > 20 {
        return Err(ApiError::BadRequest("at most 20 tags on a ticket".into()));
    }
    let mut tx = st.db.begin().await?;
    sqlx::query("SELECT 1 FROM tickets WHERE id = $1 FOR UPDATE").bind(id).execute(&mut *tx).await?;
    let known: i64 = sqlx::query_scalar("SELECT count(*) FROM tags WHERE id = ANY($1)").bind(&want).fetch_one(&mut *tx).await?;
    if known as usize != want.len() {
        return Err(ApiError::NotFound("tag"));
    }
    let names = |v: &Value| -> Vec<String> { v.as_array().into_iter().flatten().filter_map(|t| t["name"].as_str().map(String::from)).collect() };
    let before = tags_of(&mut tx, id).await?;
    sqlx::query("DELETE FROM ticket_tags WHERE ticket_id = $1 AND NOT (tag_id = ANY($2))").bind(id).bind(&want).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO ticket_tags (ticket_id, tag_id) SELECT $1, unnest($2::uuid[]) ON CONFLICT DO NOTHING").bind(id).bind(&want).execute(&mut *tx).await?;
    let after = tags_of(&mut tx, id).await?;
    if before != after {
        tickets::add_event(&mut tx, id, "change", false, &Author::user(u.id), "", json!({ "field": "tags", "from": names(&before), "to": names(&after) }))
            .await?;
    }
    tx.commit().await?;
    tickets::announce(&st, id).await;
    Ok(Json(after))
}

// ---------------------------------------------------------------------------
// Convert: to a knowledge base article, to a project task
// ---------------------------------------------------------------------------

/// The knowledge base article's first draft: the request, then the resolution.
fn kb_body(number: i64, request: &str, resolution: &str) -> String {
    let mut out = String::new();
    out.push_str("## Problem\n\n");
    out.push_str(if request.trim().is_empty() { "(Describe the problem.)" } else { request.trim() });
    out.push_str("\n\n## Solution\n\n");
    out.push_str(if resolution.trim().is_empty() { "(Describe what fixed it.)" } else { resolution.trim() });
    out.push_str(&format!("\n\n---\nFrom ticket T-{number}.\n"));
    out
}

#[derive(Deserialize)]
pub struct KbIn {
    title: Option<String>,
}

/// `POST /tickets/{id}/kb`: drafts an internal knowledge base article from the ticket's subject,
/// request and resolution, for the ticket's client (or everyone, for someone who sees every
/// client and a triage ticket), and notes it on the timeline.
pub async fn to_kb(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, body: Option<Json<KbIn>>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    let t = fetch(&st, &u, id).await?;
    let title = body.and_then(|Json(b)| b.title).map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty());
    let title: String = title.unwrap_or_else(|| t.subject.clone()).chars().take(300).collect();
    let request: String = sqlx::query_scalar("SELECT body FROM ticket_events WHERE ticket_id = $1 AND kind = 'created' ORDER BY id LIMIT 1")
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .unwrap_or_default();
    // An MSP-wide article needs someone who sees every client; otherwise it's the client's.
    let client = if u.scope().is_none() { None } else { t.client_id };
    let article = Uuid::new_v4();
    let mut tx = st.db.begin().await?;
    sqlx::query(
        "INSERT INTO kb_articles (id, title, body, category, public, client_id, created_by, updated_by) VALUES ($1, $2, $3, $4, false, $5, $6, $6)",
    )
    .bind(article)
    .bind(&title)
    .bind(kb_body(t.number, &request, &t.resolution))
    .bind(t.category_name.as_deref().unwrap_or("").chars().take(100).collect::<String>())
    .bind(client)
    .bind(u.id)
    .execute(&mut *tx)
    .await?;
    tickets::add_event(
        &mut tx,
        id,
        "link",
        false,
        &Author::user(u.id),
        &format!("Drafted the knowledge base article “{title}”."),
        json!({ "kb_article_id": article, "title": title }),
    )
    .await?;
    tx.commit().await?;
    auth::audit(&st.db, Some(u.id), "kb.create", Some(("kb_article", article)), json!({ "title": title, "public": false, "ticket": t.number })).await;
    tickets::announce(&st, id).await;
    Ok(Json(json!({ "id": article, "title": title })))
}

#[derive(Deserialize)]
pub struct ProjectTaskIn {
    project_id: Uuid,
    #[serde(default)]
    phase: String,
}

/// `POST /tickets/{id}/project-task`: adds the ticket to one of its client's projects as a task
/// linked to it (the ticket also records the project).
pub async fn to_project_task(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<ProjectTaskIn>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    let t = fetch(&st, &u, id).await?;
    let project: Option<(Uuid, String)> = sqlx::query_as("SELECT client_id, name FROM projects WHERE id = $1").bind(b.project_id).fetch_optional(&st.db).await?;
    let Some((pclient, pname)) = project.filter(|(c, _)| u.can_see_client(*c)) else { return Err(ApiError::NotFound("project")) };
    if t.client_id != Some(pclient) {
        return Err(ApiError::BadRequest("the project must be one of the ticket's client's".into()));
    }
    let phase: String = b.phase.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(100).collect();
    let task = Uuid::new_v4();
    let mut tx = st.db.begin().await?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM project_tasks WHERE project_id = $1 AND ticket_id = $2)")
        .bind(b.project_id)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    if exists {
        return Err(ApiError::Conflict(format!("this ticket is already a task in {pname}")));
    }
    sqlx::query(
        "INSERT INTO project_tasks (id, project_id, phase, title, status, estimate_minutes, assignee_id, ticket_id, due_date, position)
         VALUES ($1, $2, $3, $4, 'doing', $5, $6, $7, ($8::timestamptz)::date,
                 (SELECT coalesce(max(position), -1) + 1 FROM project_tasks WHERE project_id = $2))",
    )
    .bind(task)
    .bind(b.project_id)
    .bind(&phase)
    .bind(&t.subject)
    .bind(t.estimated_minutes.unwrap_or(0))
    .bind(t.assignee_id)
    .bind(id)
    .bind(t.due_at)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE tickets SET project_id = $2 WHERE id = $1").bind(id).bind(b.project_id).execute(&mut *tx).await?;
    tickets::add_event(
        &mut tx,
        id,
        "link",
        false,
        &Author::user(u.id),
        &format!("Added as a task to the project {pname}."),
        json!({ "project_id": b.project_id, "project": pname, "task_id": task }),
    )
    .await?;
    tx.commit().await?;
    tickets::announce(&st, id).await;
    Ok(Json(json!({ "project_id": b.project_id, "task_id": task })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kb_draft() {
        let b = kb_body(10423, "Printer prints blank pages.\n", "Replaced the drum.");
        assert!(b.starts_with("## Problem\n\nPrinter prints blank pages.\n\n## Solution\n\nReplaced the drum."), "{b}");
        assert!(b.ends_with("From ticket T-10423.\n"));
        assert!(kb_body(1, "", "").contains("(Describe what fixed it.)"));
    }
}
