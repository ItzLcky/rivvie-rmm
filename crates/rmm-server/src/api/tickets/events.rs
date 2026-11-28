//! Replies, notes and attachments; editing and pinning entries; mail to third parties; and the
//! triage actions on a sender (block them, or file them under a client).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::update::{Patch, apply};
use super::{AttachmentRow, check_text, fetch, visible};
use crate::api::attachments;
use crate::auth::{Role, User};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::tickets::{self, Author};

// ---------------------------------------------------------------------------
// Replies, notes, attachments
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct NewEvent {
    /// `reply` (public: emailed to the contact), `note` (internal) or `resolution` (sets the
    /// ticket's resolution; public, and emailed, unless `public` is false).
    kind: String,
    body: String,
    #[serde(default)]
    attachment_ids: Vec<Uuid>,
    /// Change the status in the same step ("reply and set to Waiting on client").
    status_id: Option<Uuid>,
    /// For a resolution: whether the client sees it (default true).
    public: Option<bool>,
    /// With `status_id` into resolved or closed: the open children follow (see `PATCH`).
    #[serde(default)]
    cascade: bool,
    /// A public reply on a parent: also send it to each open child's contact.
    #[serde(default)]
    to_children: bool,
    /// `md`: the body is Markdown (stored with `data.format = "md"`); absent: plain text.
    format: Option<String>,
    /// A reply: the ticket's CC list from now on (it's copied on this reply and remembered).
    cc: Option<Vec<String>>,
    /// A reply: also send it (as a blind copy) to the ticket's resources.
    #[serde(default)]
    to_resources: bool,
    /// Technicians @mentioned: they follow the ticket and are told.
    #[serde(default)]
    mentions: Vec<Uuid>,
}

fn format_of(f: Option<&str>) -> ApiResult<bool> {
    match f {
        None | Some("" | "text") => Ok(false),
        Some("md") => Ok(true),
        Some(other) => Err(ApiError::BadRequest(format!("format must be md or text, not {other}"))),
    }
}

/// Mentioned ids: deduplicated, at most 20, each an active technician who can see the client.
async fn check_mentions(db: &mut sqlx::PgConnection, ids: &[Uuid], client: Option<Uuid>) -> ApiResult<Vec<Uuid>> {
    let mut out: Vec<Uuid> = vec![];
    for id in ids {
        if !out.contains(id) {
            out.push(*id);
        }
    }
    if out.len() > 20 {
        return Err(ApiError::BadRequest("at most 20 mentions".into()));
    }
    for id in &out {
        super::check_assignee(db, *id, client).await.map_err(|_| ApiError::BadRequest("mention an active technician who can see this client".into()))?;
    }
    Ok(out)
}

/// Tells the mentioned (other than the writer) after the commit.
async fn notify_mentions(st: &AppState, ticket: Uuid, ids: &[Uuid], u: &User, body: &str, markdown: bool) {
    let md = if markdown { body.to_string() } else { crate::email_templates::plain_to_md(body) };
    for m in ids.iter().filter(|m| **m != u.id) {
        if let Err(e) = crate::email::queue_mention(st, ticket, *m, &u.name, &md).await {
            tracing::warn!(%ticket, "queueing a mention: {e:#}");
        }
    }
}

pub async fn add_event(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<NewEvent>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    let cur = fetch(&st, &u, id).await?;
    let public = match b.kind.as_str() {
        "reply" => true,
        "note" => false,
        "resolution" => b.public.unwrap_or(true),
        other => return Err(ApiError::BadRequest(format!("kind must be reply, note or resolution, not {other}"))),
    };
    let markdown = format_of(b.format.as_deref())?;
    let body = b.body.trim();
    if body.is_empty() && (b.attachment_ids.is_empty() || b.kind == "resolution") {
        return Err(ApiError::BadRequest("write something first".into()));
    }
    check_text(body, 100_000)?;
    if b.attachment_ids.len() > 20 {
        return Err(ApiError::BadRequest("at most 20 attachments".into()));
    }
    let cc = match (&b.cc, b.kind.as_str()) {
        (Some(list), "reply") => Some(super::clean_cc(list)?),
        (Some(_), _) => return Err(ApiError::BadRequest("only a reply has a CC list".into())),
        (None, _) => None,
    };
    let mut tx = st.db.begin().await?;
    let mentions = check_mentions(&mut tx, &b.mentions, cur.client_id).await?;
    let mut data = serde_json::Map::new();
    if markdown {
        data.insert("format".into(), json!("md"));
    }
    if !mentions.is_empty() {
        data.insert("mentions".into(), json!(mentions));
    }
    let event_id = tickets::add_event(&mut tx, id, &b.kind, public, &Author::user(u.id), body, Value::Object(data.clone())).await?;
    if b.kind == "resolution" {
        sqlx::query("UPDATE tickets SET resolution = $2 WHERE id = $1").bind(id).bind(body).execute(&mut *tx).await?;
    }
    if !b.attachment_ids.is_empty() {
        let n = sqlx::query("UPDATE ticket_attachments SET event_id = $3 WHERE ticket_id = $1 AND id = ANY($2) AND event_id IS NULL")
            .bind(id)
            .bind(&b.attachment_ids)
            .bind(event_id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        if n as usize != b.attachment_ids.len() {
            return Err(ApiError::BadRequest("unknown or already used attachment".into()));
        }
    }
    if public {
        // First response (and the update clock) count only a technician's public reply.
        crate::sla::replied(&mut tx, id).await?;
    }
    // Writing on a ticket keeps you posted on it, and so does being mentioned.
    tickets::add_follower(&mut tx, id, u.id).await?;
    for m in &mentions {
        tickets::add_follower(&mut tx, id, *m).await?;
    }
    // The same reply to each open child, for its own contact.
    let mut copies: Vec<(Uuid, i64)> = vec![];
    if b.to_children && public && b.kind == "reply" {
        let children: Vec<Uuid> = sqlx::query_scalar(
            "SELECT t.id FROM tickets t JOIN board_statuses s ON s.id = t.status_id
              WHERE t.parent_id = $1 AND t.merged_into IS NULL AND s.category NOT IN ('resolved', 'closed') ORDER BY t.number",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        for c in children {
            let mut cdata = json!({ "from_parent": id, "parent_number": cur.number });
            if markdown {
                cdata["format"] = json!("md");
            }
            let e = tickets::add_event(&mut tx, c, "reply", true, &Author::user(u.id), body, cdata).await?;
            crate::sla::replied(&mut tx, c).await?;
            copies.push((c, e));
        }
    }
    // The CC list is remembered on the ticket (recorded as a change like any other).
    if cc.as_ref().is_some_and(|c| *c != cur.cc) || b.status_id.is_some() {
        let p = Patch { status_id: b.status_id, cascade: b.cascade, cc: cc.clone().filter(|c| *c != cur.cc), ..Default::default() };
        apply(&st, &u, &mut tx, &cur, &p).await?;
    }
    if public {
        // The reply reaches the contact and CC already: no separate status mail for them.
        crate::email_templates::status_mail_covered(&mut tx, id).await?;
    }
    tx.commit().await?;
    let mut sent = crate::email::Sent::default();
    if public {
        let bcc: Vec<String> = if b.to_resources {
            sqlx::query_scalar("SELECT u.email FROM ticket_assignees a JOIN users u ON u.id = a.user_id WHERE a.ticket_id = $1 AND NOT u.disabled AND u.id <> $2")
                .bind(id)
                .bind(u.id)
                .fetch_all(&st.db)
                .await?
        } else {
            vec![]
        };
        let template = if b.kind == "resolution" { "resolved" } else { "reply" };
        match crate::email::send_reply(&st, crate::email::Reply { ticket_id: id, event_id, body, markdown, author_id: Some(u.id), author: &u.name, cc: true, bcc: bcc.clone(), template }).await {
            Ok(s) => sent = s,
            Err(e) => tracing::warn!(ticket = %id, "queueing reply email: {e:#}"),
        }
        if sent.id.is_some() {
            // Who it went to, for the timeline (the message row has the To).
            let rec = json!({ "cc": sent.cc, "bcc_resources": !bcc.is_empty() });
            sqlx::query("UPDATE ticket_events SET data = data || $2 WHERE id = $1").bind(event_id).bind(rec).execute(&st.db).await?;
        }
    }
    for (c, e) in &copies {
        let r = crate::email::Reply { ticket_id: *c, event_id: *e, body, markdown, author_id: Some(u.id), author: &u.name, cc: true, bcc: vec![], template: "reply" };
        if let Err(err) = crate::email::send_reply(&st, r).await {
            tracing::warn!(ticket = %c, "queueing reply email: {err:#}");
        }
        tickets::announce(&st, *c).await;
    }
    if b.cascade {
        let children: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM tickets WHERE parent_id = $1").bind(id).fetch_all(&st.db).await?;
        for c in children {
            tickets::announce(&st, c).await;
        }
    }
    crate::ticket_rules::fire(&st, id, crate::ticket_rules::Trigger::Replied { public, since: cur.updated_at }).await;
    notify_mentions(&st, id, &mentions, &u, body, markdown).await;
    tickets::announce(&st, id).await;
    Ok(Json(json!({ "id": event_id, "emailed": sent.id.is_some(), "to": sent.to, "cc": sent.cc, "children": copies.len() })))
}

// ---------------------------------------------------------------------------
// Editing, pinning
// ---------------------------------------------------------------------------

/// How long you can still correct your own note.
pub const EDIT_MINUTES: i64 = 15;

#[derive(Deserialize)]
pub struct EditEvent {
    body: String,
    /// The mentions in the corrected text; newly mentioned people are told.
    mentions: Option<Vec<Uuid>>,
}

/// `PATCH /tickets/{id}/events/{eid}`: corrects your own internal note within
/// [`EDIT_MINUTES`]. The earlier text is kept in `data.history`.
pub async fn edit_event(State(st): State<Arc<AppState>>, u: User, Path((id, eid)): Path<(Uuid, i64)>, Json(b): Json<EditEvent>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    let cur = fetch(&st, &u, id).await?;
    let body = b.body.trim();
    if body.is_empty() {
        return Err(ApiError::BadRequest("write something first".into()));
    }
    check_text(body, 100_000)?;
    let mut tx = st.db.begin().await?;
    let row: Option<(String, Option<Uuid>, bool, String, Value)> = sqlx::query_as(
        "SELECT kind, author_id, created_at > now() - make_interval(mins => $3), body, data FROM ticket_events WHERE id = $2 AND ticket_id = $1 FOR UPDATE",
    )
    .bind(id)
    .bind(eid)
    .bind(EDIT_MINUTES as i32)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((kind, author, recent, old, data)) = row else { return Err(ApiError::NotFound("event")) };
    if kind != "note" || author != Some(u.id) {
        return Err(ApiError::Denied("only your own internal notes can be edited".into()));
    }
    if !recent {
        return Err(ApiError::BadRequest(format!("notes can be edited for {EDIT_MINUTES} minutes after they're written")));
    }
    let before: Vec<Uuid> = data["mentions"].as_array().into_iter().flatten().filter_map(|v| v.as_str().and_then(|s| Uuid::parse_str(s).ok())).collect();
    let mentions = match &b.mentions {
        Some(m) => check_mentions(&mut tx, m, cur.client_id).await?,
        None => before.clone(),
    };
    let mut history = data["history"].as_array().cloned().unwrap_or_default();
    history.push(json!({ "body": old, "at": data.get("edited_at").cloned().unwrap_or(Value::Null) }));
    let patch = json!({ "edited_at": Utc::now(), "history": history, "mentions": mentions });
    sqlx::query("UPDATE ticket_events SET body = $2, data = data || $3 WHERE id = $1").bind(eid).bind(body).bind(&patch).execute(&mut *tx).await?;
    let added: Vec<Uuid> = mentions.iter().filter(|m| !before.contains(m)).copied().collect();
    for m in &added {
        tickets::add_follower(&mut tx, id, *m).await?;
    }
    tx.commit().await?;
    notify_mentions(&st, id, &added, &u, body, data["format"] == "md").await;
    tickets::announce(&st, id).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct PinEvent {
    pinned: bool,
}

/// `PUT /tickets/{id}/events/{eid}/pin`: pins an entry to the top of the conversation (or unpins it).
pub async fn pin_event(State(st): State<Arc<AppState>>, u: User, Path((id, eid)): Path<(Uuid, i64)>, Json(b): Json<PinEvent>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    visible(&st, &u, id).await?;
    let sql = if b.pinned {
        "UPDATE ticket_events SET data = data || jsonb_build_object('pinned', true, 'pinned_by', $3::text) WHERE id = $2 AND ticket_id = $1"
    } else {
        "UPDATE ticket_events SET data = data - 'pinned' - 'pinned_by' WHERE id = $2 AND ticket_id = $1 AND $3::text IS NOT NULL"
    };
    let n = sqlx::query(sql).bind(id).bind(eid).bind(&u.name).execute(&st.db).await?.rows_affected();
    if n == 0 {
        return Err(ApiError::NotFound("event"));
    }
    tickets::announce(&st, id).await;
    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Email a third party
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct Forward {
    to: Vec<String>,
    #[serde(default)]
    cc: Vec<String>,
    body: String,
    format: Option<String>,
    /// Timeline entries to quote under the text.
    #[serde(default)]
    event_ids: Vec<i64>,
    #[serde(default)]
    attachment_ids: Vec<Uuid>,
}

/// `POST /tickets/{id}/forward`: emails the text (and the quoted entries) to people outside the
/// ticket, such as a vendor. Recorded as an internal `forward` entry; their answer threads back
/// as an internal message.
pub async fn forward(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<Forward>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    let cur = fetch(&st, &u, id).await?;
    let markdown = format_of(b.format.as_deref())?;
    let to = super::clean_cc(&b.to)?;
    let cc = super::clean_cc(&b.cc)?;
    if to.is_empty() {
        return Err(ApiError::BadRequest("add at least one address to send to".into()));
    }
    let body = b.body.trim();
    if body.is_empty() {
        return Err(ApiError::BadRequest("write something first".into()));
    }
    check_text(body, 100_000)?;
    if b.event_ids.len() > 20 || b.attachment_ids.len() > 20 {
        return Err(ApiError::BadRequest("at most 20 quoted entries and 20 attachments".into()));
    }
    let quoted: Vec<(String, chrono::DateTime<Utc>, String, bool)> = sqlx::query_as(
        "SELECT coalesce(u.name, co.name, nullif(e.author_name, ''), 'System'), e.created_at, e.body, coalesce(e.data ->> 'format' = 'md', false)
           FROM ticket_events e LEFT JOIN users u ON u.id = e.author_id LEFT JOIN contacts co ON co.id = e.author_contact_id
          WHERE e.ticket_id = $1 AND e.id = ANY($2) AND e.body <> '' ORDER BY e.id",
    )
    .bind(id)
    .bind(&b.event_ids)
    .fetch_all(&st.db)
    .await?;
    if quoted.len() != b.event_ids.len() {
        return Err(ApiError::BadRequest("quote entries of this ticket that have text".into()));
    }
    let mut message = if markdown { body.to_string() } else { crate::email_templates::plain_to_md(body) };
    for (author, at, text, md) in &quoted {
        let text = if *md { text.clone() } else { crate::email_templates::plain_to_md(text) };
        message.push_str(&format!(
            "\n\n{} wrote on {}:\n\n{}",
            crate::markdown::escape(author),
            at.format("%-d %b %Y %H:%M UTC"),
            text.lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n")
        ));
    }
    let mut tx = st.db.begin().await?;
    let mut data = json!({ "to": to, "cc": cc, "quoted": b.event_ids });
    if markdown {
        data["format"] = json!("md");
    }
    let event_id = tickets::add_event(&mut tx, id, "forward", false, &Author::user(u.id), body, data).await?;
    if !b.attachment_ids.is_empty() {
        let n = sqlx::query("UPDATE ticket_attachments SET event_id = $3 WHERE ticket_id = $1 AND id = ANY($2) AND event_id IS NULL")
            .bind(id)
            .bind(&b.attachment_ids)
            .bind(event_id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        if n as usize != b.attachment_ids.len() {
            return Err(ApiError::BadRequest("unknown or already used attachment".into()));
        }
    }
    tickets::add_follower(&mut tx, id, u.id).await?;
    tx.commit().await?;
    let emailed = match crate::email::queue_forward(&st, id, event_id, (to, cc), &message, u.id, &u.name).await {
        Ok(m) => m.is_some(),
        Err(e) => {
            tracing::warn!(ticket = %id, "queueing a forward: {e:#}");
            false
        }
    };
    let _ = cur;
    tickets::announce(&st, id).await;
    Ok(Json(json!({ "id": event_id, "emailed": emailed })))
}

// ---------------------------------------------------------------------------
// Triage: block the sender, or file them under a client
// ---------------------------------------------------------------------------

/// The address a triage ticket came from.
async fn sender_of(st: &AppState, id: Uuid) -> ApiResult<String> {
    let (requester, contact): (String, Option<String>) = sqlx::query_as(
        "SELECT t.requester_email, co.email FROM tickets t LEFT JOIN contacts co ON co.id = t.contact_id WHERE t.id = $1",
    )
    .bind(id)
    .fetch_one(&st.db)
    .await?;
    let from = contact.filter(|c| !c.is_empty()).unwrap_or(requester).trim().to_ascii_lowercase();
    if !from.contains('@') {
        return Err(ApiError::BadRequest("this ticket has no sender address".into()));
    }
    Ok(from)
}

#[derive(Deserialize)]
pub struct BlockSender {
    /// Block the whole domain (`*@example.com`) instead of the address.
    #[serde(default)]
    domain: bool,
    #[serde(default)]
    reason: String,
}

/// `POST /tickets/{id}/block-sender`: mail from the ticket's sender (or their domain) no longer
/// opens or updates tickets.
pub async fn block_sender(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<BlockSender>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    visible(&st, &u, id).await?;
    let from = sender_of(&st, id).await?;
    let pattern = if b.domain {
        let (_, d) = from.rsplit_once('@').unwrap_or_default();
        let own: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM mailboxes WHERE lower(split_part(address, '@', 2)) = $1)")
            .bind(d)
            .fetch_one(&st.db)
            .await?;
        if own {
            return Err(ApiError::BadRequest("that's one of our own mail domains".into()));
        }
        format!("*@{d}")
    } else {
        from
    };
    let reason: String = b.reason.trim().chars().take(200).collect();
    sqlx::query("INSERT INTO blocked_senders (id, pattern, reason, created_by) VALUES ($1, $2, $3, $4) ON CONFLICT (pattern) DO NOTHING")
        .bind(Uuid::new_v4())
        .bind(&pattern)
        .bind(&reason)
        .bind(u.id)
        .execute(&st.db)
        .await?;
    let mut conn = st.db.acquire().await?;
    tickets::add_event(&mut conn, id, "note", false, &Author::user(u.id), &format!("Blocked mail from {pattern}."), json!({ "blocked": pattern })).await?;
    drop(conn);
    crate::auth::audit(&st.db, Some(u.id), "email.block_sender", Some(("ticket", id)), json!({ "pattern": pattern })).await;
    tickets::announce(&st, id).await;
    Ok(Json(json!({ "pattern": pattern })))
}

#[derive(Deserialize)]
pub struct FileSender {
    client_id: Uuid,
    name: Option<String>,
}

/// `POST /tickets/{id}/file-sender`: makes the triage ticket's sender a contact at the client
/// (or finds the one they are), and files every triage ticket from that address under it.
pub async fn file_sender(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<FileSender>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    let cur = fetch(&st, &u, id).await?;
    if cur.client_id.is_some() {
        return Err(ApiError::BadRequest("this ticket already has a client".into()));
    }
    if !u.can_see_client(b.client_id) {
        return Err(ApiError::NotFound("client"));
    }
    let from = sender_of(&st, id).await?;
    let mut tx = st.db.begin().await?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM clients WHERE id = $1)").bind(b.client_id).fetch_one(&mut *tx).await?;
    if !exists {
        return Err(ApiError::NotFound("client"));
    }
    let found: Option<Uuid> = sqlx::query_scalar("SELECT id FROM contacts WHERE client_id = $1 AND lower(email) = $2")
        .bind(b.client_id)
        .bind(&from)
        .fetch_optional(&mut *tx)
        .await?;
    let contact = match found {
        Some(c) => c,
        None => {
            let name: String = b
                .name
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| if cur.requester_name.trim().is_empty() { from.as_str() } else { cur.requester_name.trim() })
                .chars()
                .take(200)
                .collect();
            let cid = Uuid::new_v4();
            sqlx::query("INSERT INTO contacts (id, client_id, name, email) VALUES ($1, $2, $3, $4)")
                .bind(cid)
                .bind(b.client_id)
                .bind(&name)
                .bind(&from)
                .execute(&mut *tx)
                .await?;
            cid
        }
    };
    let client_name: String = sqlx::query_scalar("SELECT name FROM clients WHERE id = $1").bind(b.client_id).fetch_one(&mut *tx).await?;
    let filed: Vec<Uuid> = sqlx::query_scalar(
        "UPDATE tickets SET client_id = $1, contact_id = $2, requester_name = '', requester_email = ''
          WHERE client_id IS NULL AND merged_into IS NULL AND lower(requester_email) = $3 RETURNING id",
    )
    .bind(b.client_id)
    .bind(contact)
    .bind(&from)
    .fetch_all(&mut *tx)
    .await?;
    for t in &filed {
        tickets::add_event(&mut tx, *t, "change", false, &Author::user(u.id), "", json!({ "field": "client", "from": null, "to": client_name })).await?;
    }
    tx.commit().await?;
    crate::auth::audit(&st.db, Some(u.id), "contact.create_from_ticket", Some(("contact", contact)), json!({ "client_id": b.client_id, "tickets": filed.len() })).await;
    for t in &filed {
        tickets::announce(&st, *t).await;
    }
    Ok(Json(json!({ "contact_id": contact, "tickets": filed.len() })))
}

/// Files per upload request.
pub(crate) const MAX_UPLOAD_FILES: usize = 20;

/// Uploads files to the ticket (multipart, field `file`, one or more, each up to
/// RMM_ATTACHMENT_MAX_MB). Attach them to a reply or note by passing their ids to
/// `POST /tickets/{id}/events`.
pub async fn upload(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, mut form: Multipart) -> ApiResult<Json<Vec<AttachmentRow>>> {
    u.require(Role::Technician)?;
    visible(&st, &u, id).await?;
    let mut saved: Vec<attachments::Saved> = vec![];
    let res = async {
        while let Some(field) = form.next_field().await.map_err(|e| attachments::multipart_error(&st, e))? {
            if field.name() != Some("file") {
                continue;
            }
            if saved.len() >= MAX_UPLOAD_FILES {
                return Err(ApiError::BadRequest(format!("at most {MAX_UPLOAD_FILES} files at once")));
            }
            let name = clean_filename(field.file_name().unwrap_or("attachment"));
            match attachments::save(&st, field).await? {
                Some(f) => saved.push(f),
                None => return Err(ApiError::BadRequest(format!("{name} is empty"))),
            }
        }
        if saved.is_empty() {
            return Err(ApiError::BadRequest("no file in the upload".into()));
        }
        let mut tx = st.db.begin().await?;
        for f in &saved {
            sqlx::query(
                "INSERT INTO ticket_attachments (id, ticket_id, name, content_type, size, sha256, storage_key, uploaded_by)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            )
            .bind(f.id)
            .bind(id)
            .bind(&f.name)
            .bind(&f.content_type)
            .bind(f.size)
            .bind(&f.sha256)
            .bind(&f.key)
            .bind(u.id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
    .await;
    if let Err(e) = res {
        attachments::discard(&st, &saved).await;
        return Err(e);
    }
    Ok(Json(
        saved
            .into_iter()
            .map(|f| AttachmentRow {
                id: f.id,
                event_id: None,
                name: f.name,
                content_type: f.content_type,
                size: f.size,
                uploaded_by_name: Some(u.name.clone()),
                created_at: Utc::now(),
            })
            .collect(),
    ))
}

pub(crate) fn clean_filename(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control() && !matches!(c, '/' | '\\')).take(200).collect();
    let n = n.trim().trim_start_matches('.').to_string();
    if n.is_empty() { "attachment".into() } else { n }
}

#[derive(Deserialize)]
pub struct DownloadQuery {
    /// `1` or `true`: show images in the page instead of downloading.
    inline: Option<String>,
}

pub async fn download(
    State(st): State<Arc<AppState>>,
    u: User,
    Path((id, aid)): Path<(Uuid, Uuid)>,
    Query(q): Query<DownloadQuery>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    visible(&st, &u, id).await?;
    let (name, ct, key, size): (String, String, String, i64) =
        sqlx::query_as("SELECT name, content_type, storage_key, size FROM ticket_attachments WHERE id = $1 AND ticket_id = $2")
            .bind(aid)
            .bind(id)
            .fetch_optional(&st.db)
            .await?
            .ok_or(ApiError::NotFound("attachment"))?;
    attachments::serve(&st, &headers, &key, size, &name, &ct, matches!(q.inline.as_deref(), Some("1" | "true"))).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filenames() {
        assert_eq!(clean_filename("../a/b.txt"), "ab.txt");
        assert_eq!(clean_filename("..."), "attachment");
    }
}
