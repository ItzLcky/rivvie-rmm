//! The portal's service desk (T5): the request catalog and its forms, knowledge base
//! suggestions while a request is written, and the ticket page's extras: CC, the fields the
//! client may see and edit, approvals, the inline satisfaction rating and reopening.
//!
//! Everything goes through the parent's [`visible`] (the contact's client, and their own tickets
//! unless they see every one). Internal notes, the internal summary, rule and audit entries and
//! fields not marked for the portal never leave here.

use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::{Contact, PortalTicket, attachments, record_files, visible};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::tickets::{self, NewTicket};

fn bad(m: impl Into<String>) -> ApiError {
    ApiError::BadRequest(m.into())
}

fn done(t: &PortalTicket) -> bool {
    tickets::DONE.contains(&t.status_category.as_str())
}

/// Closed, or merged away: nothing more can be changed from the portal.
fn locked(t: &PortalTicket) -> bool {
    t.merged_into.is_some() || t.status_category == "closed"
}

// ---------------------------------------------------------------------------
// The ticket page
// ---------------------------------------------------------------------------

/// `$1` ticket, `$2` board, `$3` type: the ticket fields the client sees, with values.
const PORTAL_FIELDS: &str = "SELECT f.id, f.name, f.label, f.description, f.kind, f.options, f.portal_editable, v.value,
        ((cardinality(f.board_ids) = 0 OR $2 = ANY(f.board_ids)) AND (cardinality(f.type_ids) = 0 OR coalesce($3 = ANY(f.type_ids), false))) AS applies
   FROM custom_fields f LEFT JOIN custom_field_values v ON v.field_id = f.id AND v.ticket_id = $1
  WHERE f.entity = 'ticket' AND f.portal_visible
    AND (((cardinality(f.board_ids) = 0 OR $2 = ANY(f.board_ids)) AND (cardinality(f.type_ids) = 0 OR coalesce($3 = ANY(f.type_ids), false)))
         OR v.value IS NOT NULL)
  ORDER BY f.position, lower(f.label)";

#[derive(sqlx::FromRow)]
struct PortalField {
    id: Uuid,
    name: String,
    label: String,
    description: String,
    kind: String,
    options: Vec<String>,
    portal_editable: bool,
    value: Option<Value>,
    applies: bool,
}

async fn portal_fields(st: &AppState, t: &PortalTicket) -> ApiResult<Vec<PortalField>> {
    Ok(sqlx::query_as(PORTAL_FIELDS).bind(t.id).bind(t.board_id).bind(t.type_id).fetch_all(&st.db).await?)
}

fn fields_json(t: &PortalTicket, list: &[PortalField]) -> Value {
    json!(list
        .iter()
        .map(|f| json!({
            "name": f.name, "label": f.label, "description": f.description, "kind": f.kind, "options": f.options, "value": f.value,
            "editable": f.portal_editable && f.applies && !locked(t),
        }))
        .collect::<Vec<_>>())
}

/// Until when a resolved ticket can be reopened from the portal: while it waits to be closed
/// (the board's auto-close days, else the server's).
async fn reopen_until(st: &AppState, t: &PortalTicket) -> ApiResult<Option<DateTime<Utc>>> {
    if t.status_category != "resolved" || t.merged_into.is_some() {
        return Ok(None);
    }
    let days: Option<i32> = sqlx::query_scalar("SELECT auto_close_days FROM boards WHERE id = $1").bind(t.board_id).fetch_one(&st.db).await?;
    let days = i64::from(days.unwrap_or(st.cfg.ticket_close_days as i32));
    Ok(Some(t.resolved_at.unwrap_or_else(Utc::now) + Duration::days(days)))
}

/// What the ticket page adds to the parent's detail.
pub(super) async fn extend_detail(st: &AppState, c: &Contact, t: &PortalTicket, v: &mut Value) -> ApiResult<()> {
    v["cc"] = json!(t.cc);
    v["can_edit_cc"] = json!(!locked(t));
    v["fields"] = fields_json(t, &portal_fields(st, t).await?);
    // The contact's own part in an approval, and where the chain stands.
    let mine: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(jsonb_build_object('id', a.id, 'step', a.step, 'state', a.state, 'comment', a.comment,
                                                       'waiting', a.state = 'pending' AND a.asked_at IS NOT NULL,
                                                       'asked_at', a.asked_at, 'decided_at', a.decided_at) ORDER BY a.requested_at DESC, a.step), '[]')
           FROM ticket_approvals a WHERE a.ticket_id = $1 AND a.contact_id = $2 AND a.state <> 'cancelled'",
    )
    .bind(t.id)
    .bind(c.id)
    .fetch_one(&st.db)
    .await?;
    let mut conn = st.db.acquire().await?;
    v["approval_state"] = json!(crate::ticket_approvals::state(&mut conn, t.id).await?);
    v["approvals"] = mine;
    let csat: Option<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('rating', rating, 'comment', comment, 'answered_at', answered_at) FROM csat_surveys WHERE ticket_id = $1",
    )
    .bind(t.id)
    .fetch_optional(&mut *conn)
    .await?;
    let can_rate = done(t) && t.merged_into.is_none() && (csat.is_some() || (st.company().csat_enabled && t.source != "alert"));
    v["csat"] = json!(csat);
    v["can_rate"] = json!(can_rate);
    let until = reopen_until(st, t).await?;
    v["reopen_until"] = json!(until);
    v["can_reopen"] = json!(until.is_some_and(|u| u > Utc::now()));
    Ok(())
}

#[derive(Deserialize)]
pub struct CcIn {
    cc: Vec<String>,
}

/// `PUT /portal/tickets/{id}/cc`: who else gets our replies. The contact's own address is
/// always the To, so it's left out.
pub async fn put_cc(State(st): State<Arc<AppState>>, c: Contact, Path(id): Path<Uuid>, Json(b): Json<CcIn>) -> ApiResult<Json<Value>> {
    let t = visible(&st, &c, id).await?;
    if locked(&t) {
        return Err(ApiError::Conflict("this request is closed".into()));
    }
    let own = c.email.to_ascii_lowercase();
    let cc: Vec<String> = tickets::clean_cc(&b.cc).map_err(bad)?.into_iter().filter(|a| *a != own).collect();
    if cc != t.cc {
        let mut tx = st.db.begin().await?;
        sqlx::query("UPDATE tickets SET cc = $2, updated_at = now() WHERE id = $1").bind(id).bind(&cc).execute(&mut *tx).await?;
        tickets::add_event(&mut tx, id, "change", false, &c.author(), "", json!({ "field": "CC", "from": t.cc, "to": cc, "via": "portal" })).await?;
        tx.commit().await?;
        tickets::announce(&st, id).await;
    }
    Ok(Json(json!({ "cc": cc })))
}

#[derive(Deserialize)]
pub struct FieldsIn {
    values: Map<String, Value>,
}

/// `PUT /portal/tickets/{id}/fields`: name → value for the fields the client may edit.
pub async fn put_fields(State(st): State<Arc<AppState>>, c: Contact, Path(id): Path<Uuid>, Json(b): Json<FieldsIn>) -> ApiResult<Json<Value>> {
    let t = visible(&st, &c, id).await?;
    if locked(&t) {
        return Err(ApiError::Conflict("this request is closed".into()));
    }
    if b.values.is_empty() || b.values.len() > 100 {
        return Err(bad("values must name 1-100 fields"));
    }
    let list = portal_fields(&st, &t).await?;
    let mut changes = vec![];
    for (name, input) in &b.values {
        // Fields the client can't edit (or doesn't see) read as missing.
        let f = list
            .iter()
            .find(|f| f.name == *name && f.portal_editable && f.applies)
            .ok_or_else(|| bad(format!("there is no field named {name} you can change")))?;
        let new = crate::fields::coerce(&f.kind, &f.options, input).map_err(|e| bad(format!("{}: {e}", f.label)))?;
        if new != f.value {
            changes.push((f, new));
        }
    }
    if !changes.is_empty() {
        let mut tx = st.db.begin().await?;
        sqlx::query("SELECT 1 FROM tickets WHERE id = $1 FOR UPDATE").bind(id).execute(&mut *tx).await?;
        for (f, new) in &changes {
            match new {
                Some(v) => {
                    sqlx::query(
                        "INSERT INTO custom_field_values (field_id, ticket_id, value, source, updated_by, updated_at) VALUES ($1, $2, $3, 'user', NULL, now())
                         ON CONFLICT (ticket_id, field_id) WHERE ticket_id IS NOT NULL DO UPDATE SET value = $3, source = 'user', updated_by = NULL, updated_at = now()",
                    )
                    .bind(f.id)
                    .bind(id)
                    .bind(v)
                    .execute(&mut *tx)
                    .await?;
                }
                None => {
                    sqlx::query("DELETE FROM custom_field_values WHERE field_id = $1 AND ticket_id = $2").bind(f.id).bind(id).execute(&mut *tx).await?;
                }
            }
            tickets::add_event(
                &mut tx,
                id,
                "change",
                false,
                &c.author(),
                "",
                json!({ "field": f.label, "custom_field": f.name, "from": f.value, "to": new, "via": "portal" }),
            )
            .await?;
        }
        tx.commit().await?;
        tickets::announce(&st, id).await;
    }
    Ok(Json(json!({ "fields": fields_json(&t, &portal_fields(&st, &t).await?) })))
}

#[derive(Deserialize)]
pub struct ReopenIn {
    #[serde(default)]
    reason: String,
}

/// `POST /portal/tickets/{id}/reopen`: it isn't fixed after all, while the ticket is resolved
/// and not yet closed.
pub async fn reopen(State(st): State<Arc<AppState>>, c: Contact, Path(id): Path<Uuid>, Json(b): Json<ReopenIn>) -> ApiResult<Json<Value>> {
    let t = visible(&st, &c, id).await?;
    let until = reopen_until(&st, &t).await?;
    if !until.is_some_and(|u| u > Utc::now()) {
        return Err(ApiError::Conflict(if t.status_category == "closed" {
            "this request is closed: open a new one instead".into()
        } else {
            "only a resolved request can be reopened".into()
        }));
    }
    let reason = b.reason.trim();
    if reason.chars().count() > 5000 {
        return Err(bad("the reason is limited to 5,000 characters"));
    }
    let body = if reason.is_empty() { "Reopened: it isn't fixed yet.".to_string() } else { format!("Reopened: {reason}") };
    let mut tx = st.db.begin().await?;
    sqlx::query("SELECT 1 FROM tickets WHERE id = $1 FOR UPDATE").bind(id).execute(&mut *tx).await?;
    let event = tickets::add_event(&mut tx, id, "message", true, &c.author(), &body, json!({ "via": "portal", "reopen": true })).await?;
    tickets::client_wrote(&mut tx, id).await?;
    if let Some(s) = tickets::status_of(&mut tx, t.board_id, "open").await? {
        tickets::set_status(&mut tx, id, s, &c.author()).await?;
    }
    tx.commit().await?;
    if let Err(e) = crate::email::queue_client_message(&st, id, &c.name).await {
        tracing::warn!(ticket = %id, "telling the assignee about a portal reopen: {e:#}");
    }
    crate::ticket_rules::fire(&st, id, crate::ticket_rules::Trigger::ClientReplied).await;
    tickets::announce(&st, id).await;
    Ok(Json(json!({ "id": event })))
}

#[derive(Deserialize)]
pub struct RateIn {
    rating: String,
    #[serde(default)]
    comment: String,
}

/// `POST /portal/tickets/{id}/csat`: the satisfaction rating, on the page instead of by mail.
pub async fn rate(State(st): State<Arc<AppState>>, c: Contact, Path(id): Path<Uuid>, Json(b): Json<RateIn>) -> ApiResult<Json<Value>> {
    let t = visible(&st, &c, id).await?;
    if !matches!(b.rating.as_str(), "good" | "bad") {
        return Err(bad("rating must be good or bad"));
    }
    if !done(&t) || t.merged_into.is_some() {
        return Err(ApiError::Conflict("you can rate a request once it's resolved".into()));
    }
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM csat_surveys WHERE ticket_id = $1)").bind(id).fetch_one(&st.db).await?;
    if !exists {
        if !st.company().csat_enabled || t.source == "alert" {
            return Err(ApiError::Conflict("ratings aren't asked for on this request".into()));
        }
        crate::csat::open_for(&st, id, c.id, &c.email).await?;
    }
    let comment: String = b.comment.trim().chars().take(5000).collect();
    crate::csat::answer_ticket(&st, id, &b.rating, &comment).await?;
    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Approvals
// ---------------------------------------------------------------------------

/// `GET /portal/approvals`: what waits on the signed-in contact's decision.
pub async fn approvals(State(st): State<Arc<AppState>>, c: Contact) -> ApiResult<Json<Value>> {
    let rows: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(jsonb_build_object(
                    'id', a.id, 'step', a.step, 'asked_at', a.asked_at, 'ticket_id', t.id, 'number', t.number, 'subject', t.subject,
                    'description', left(coalesce(e.body, ''), 4000), 'format', e.data->>'format', 'requested_by', coalesce(u.name, ''),
                    'can_open', $3 OR t.contact_id = $1) ORDER BY a.asked_at), '[]')
           FROM ticket_approvals a JOIN tickets t ON t.id = a.ticket_id LEFT JOIN users u ON u.id = a.requested_by
           LEFT JOIN LATERAL (SELECT body, data FROM ticket_events WHERE ticket_id = t.id AND kind = 'created' AND public ORDER BY id LIMIT 1) e ON true
          WHERE a.contact_id = $1 AND a.state = 'pending' AND a.asked_at IS NOT NULL AND t.client_id = $2 AND t.merged_into IS NULL",
    )
    .bind(c.id)
    .bind(c.client_id)
    .bind(c.sees_all())
    .fetch_one(&st.db)
    .await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct DecideIn {
    /// approve or reject.
    decision: String,
    #[serde(default)]
    comment: String,
}

/// `POST /portal/approvals/{id}`: approves or rejects, as the contact asked.
pub async fn decide(State(st): State<Arc<AppState>>, c: Contact, Path(aid): Path<Uuid>, Json(b): Json<DecideIn>) -> ApiResult<Json<Value>> {
    let approve = match b.decision.as_str() {
        "approve" => true,
        "reject" => false,
        _ => return Err(bad("decision must be approve or reject")),
    };
    if b.comment.trim().chars().count() > 5000 {
        return Err(bad("the comment is limited to 5,000 characters"));
    }
    let mine: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM ticket_approvals a JOIN tickets t ON t.id = a.ticket_id
                         WHERE a.id = $1 AND a.contact_id = $2 AND t.client_id = $3)",
    )
    .bind(aid)
    .bind(c.id)
    .bind(c.client_id)
    .fetch_one(&st.db)
    .await?;
    if !mine {
        return Err(ApiError::NotFound("approval"));
    }
    let d = crate::ticket_approvals::decide(&st, aid, approve, &b.comment, &c.name, None).await?;
    crate::auth::audit(&st.db, None, "portal.approval", Some(("ticket", d.ticket_id)), json!({ "contact": c.id, "approval": aid, "approve": approve })).await;
    Ok(Json(json!({ "ok": true, "chain": d.chain })))
}

// ---------------------------------------------------------------------------
// Knowledge base suggestions
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct SuggestQuery {
    q: Option<String>,
}

/// `GET /portal/kb/suggest?q=`: public articles like what the client is writing, best first.
pub async fn kb_suggest(State(st): State<Arc<AppState>>, c: Contact, Query(q): Query<SuggestQuery>) -> ApiResult<Json<Value>> {
    let text: String = q.q.unwrap_or_default().chars().take(2000).collect();
    let Some(query) = crate::api::kb::any_words(&text) else { return Ok(Json(json!([]))) };
    let rows: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(x), '[]') FROM (
             SELECT id, title, category, left(body, 240) AS excerpt, updated_at FROM kb_articles
              WHERE public AND (client_id IS NULL OR client_id = $1) AND search @@ to_tsquery('simple', $2)
              ORDER BY ts_rank(search, to_tsquery('simple', $2)) DESC, updated_at DESC LIMIT 5) x",
    )
    .bind(c.client_id)
    .bind(&query)
    .fetch_one(&st.db)
    .await?;
    Ok(Json(rows))
}

/// `POST /portal/kb/{id}/opened`: the client opened a suggested article (once a day counts).
pub async fn kb_opened(State(st): State<Arc<AppState>>, c: Contact, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let ok: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM kb_articles WHERE id = $1 AND public AND (client_id IS NULL OR client_id = $2))")
        .bind(id)
        .bind(c.client_id)
        .fetch_one(&st.db)
        .await?;
    if !ok {
        return Err(ApiError::NotFound("article"));
    }
    sqlx::query(
        "INSERT INTO kb_article_uses (article_id, kind, contact_id)
         SELECT $1, 'suggested', $2 WHERE NOT EXISTS (
             SELECT 1 FROM kb_article_uses WHERE article_id = $1 AND contact_id = $2 AND kind = 'suggested' AND created_at > now() - interval '1 day')",
    )
    .bind(id)
    .bind(c.id)
    .execute(&st.db)
    .await?;
    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// The request catalog
// ---------------------------------------------------------------------------

/// Forms this contact's client may use: enabled, for every client or theirs, of a type the
/// portal offers.
const FORM_VISIBLE: &str = "f.enabled AND (cardinality(f.client_ids) = 0 OR $1 = ANY(f.client_ids))
     AND coalesce((SELECT ty.portal_visible AND NOT ty.archived FROM ticket_types ty WHERE ty.id = f.type_id), true)";

/// `GET /portal/catalog`: the cards on "New request", each with its questions.
pub async fn catalog(State(st): State<Arc<AppState>>, c: Contact) -> ApiResult<Json<Value>> {
    let rows: Value = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT coalesce(jsonb_agg(jsonb_build_object('id', f.id, 'name', f.name, 'description', f.description, 'icon', f.icon,
                    'questions', coalesce((SELECT jsonb_agg(jsonb_build_object(
                        'id', q.id, 'label', q.label, 'help', q.help, 'kind', q.kind, 'required', q.required,
                        'options', CASE WHEN q.field_id IS NOT NULL AND q.kind = 'select' THEN to_jsonb(cf.options) ELSE to_jsonb(q.options) END)
                        ORDER BY q.position, q.id)
                      FROM request_form_questions q LEFT JOIN custom_fields cf ON cf.id = q.field_id WHERE q.form_id = f.id), '[]'))
                  ORDER BY f.position, lower(f.name)), '[]')
           FROM request_forms f WHERE {FORM_VISIBLE}"
    )))
    .bind(c.client_id)
    .fetch_one(&st.db)
    .await?;
    Ok(Json(rows))
}

#[derive(sqlx::FromRow)]
struct FormRow {
    id: Uuid,
    name: String,
    type_id: Option<Uuid>,
    category_id: Option<Uuid>,
    board_id: Option<Uuid>,
    template_id: Option<Uuid>,
}

#[derive(sqlx::FromRow)]
struct QuestionRow {
    id: Uuid,
    label: String,
    kind: String,
    options: Vec<String>,
    required: bool,
    field_id: Option<Uuid>,
    /// The mapped field's kind and choices.
    field_kind: Option<String>,
    field_options: Option<Vec<String>>,
}

/// One answer, checked: the value for a mapped field, and the text for the description.
fn answer(q: &QuestionRow, raw: Option<&str>, files: &[&str]) -> ApiResult<(Option<Value>, Option<String>)> {
    let raw = raw.map(str::trim).unwrap_or("");
    let err = |m: &str| bad(format!("{}: {m}", q.label));
    if q.kind == "file" {
        if files.is_empty() {
            return if q.required { Err(err("attach a file")) } else { Ok((None, None)) };
        }
        return Ok((None, Some(files.join(", "))));
    }
    if q.kind == "checkbox" {
        let yes = matches!(raw.to_ascii_lowercase().as_str(), "true" | "on" | "yes" | "1");
        if q.required && !yes {
            return Err(err("this has to be ticked"));
        }
        return Ok((q.field_id.map(|_| json!(yes)), Some(if yes { "Yes" } else { "No" }.into())));
    }
    if raw.is_empty() {
        return if q.required { Err(err("answer this question")) } else { Ok((None, None)) };
    }
    let options = q.field_options.as_deref().filter(|_| q.field_id.is_some()).unwrap_or(&q.options);
    let value = match q.kind.as_str() {
        "number" => {
            let n: f64 = raw.parse().map_err(|_| err("enter a number"))?;
            if !n.is_finite() || n.abs() >= 1e15 {
                return Err(err("enter a number"));
            }
            if n.fract() == 0.0 { json!(n as i64) } else { json!(n) }
        }
        "date" => json!(NaiveDate::parse_from_str(raw, "%Y-%m-%d").map_err(|_| err("enter a date"))?.format("%Y-%m-%d").to_string()),
        "select" => {
            if !options.iter().any(|o| o == raw) {
                return Err(err("choose one of the options"));
            }
            json!(raw)
        }
        _ => {
            let max = if q.kind == "long" && q.field_id.is_none() { 20_000 } else { crate::fields::TEXT_MAX };
            if raw.chars().count() > max {
                return Err(err(&format!("at most {max} characters")));
            }
            json!(raw)
        }
    };
    // A mapped answer must also suit its field (a long answer into a short text field, say).
    let stored = match (&q.field_id, &q.field_kind) {
        (Some(_), Some(kind)) => crate::fields::coerce(kind, options, &value).map_err(|e| err(&e))?,
        _ => None,
    };
    let text = match &value {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    };
    Ok((stored, Some(text)))
}

/// A catalog request: `form_id`, `subject` (default: the form's name), `description`, `urgency`,
/// an answer per question as `q:<question id>`, and files as `file` or `file:<question id>`.
pub(super) async fn create_from_form(
    st: &Arc<AppState>,
    c: &Contact,
    form_id: Uuid,
    fields: &HashMap<String, String>,
    files: &[attachments::Saved],
    file_fields: &[String],
) -> ApiResult<Json<Value>> {
    let form: FormRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT f.id, f.name, f.type_id, f.category_id, f.board_id, f.template_id FROM request_forms f WHERE f.id = $2 AND {FORM_VISIBLE}"
    )))
    .bind(c.client_id)
    .bind(form_id)
    .fetch_optional(&st.db)
    .await?
    .ok_or(ApiError::NotFound("request form"))?;
    let questions: Vec<QuestionRow> = sqlx::query_as(
        "SELECT q.id, q.label, q.kind, q.options, q.required, q.field_id, cf.kind AS field_kind, cf.options AS field_options
           FROM request_form_questions q LEFT JOIN custom_fields cf ON cf.id = q.field_id
          WHERE q.form_id = $1 ORDER BY q.position, q.id",
    )
    .bind(form.id)
    .fetch_all(&st.db)
    .await?;
    let subject = fields.get("subject").map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty()).unwrap_or(form.name.clone());
    if subject.chars().count() > 300 {
        return Err(bad("the subject is limited to 300 characters"));
    }
    let description = fields.get("description").map(|s| s.trim().to_string()).unwrap_or_default();
    if description.chars().count() > 100_000 {
        return Err(bad("the description is limited to 100,000 characters"));
    }
    let priority = match fields.get("urgency").map(String::as_str).unwrap_or("normal") {
        "high" => 2,
        "normal" => 3,
        "low" => 4,
        _ => return Err(bad("urgency must be low, normal or high")),
    };
    // Every question answered as it must be, before anything is written.
    let mut values: Vec<(Uuid, Value)> = vec![];
    let mut lines: Vec<String> = vec![];
    for q in &questions {
        let key = format!("file:{}", q.id);
        let names: Vec<&str> = file_fields.iter().zip(files).filter(|(f, _)| **f == key).map(|(_, s)| s.name.as_str()).collect();
        let (stored, text) = answer(q, fields.get(&format!("q:{}", q.id)).map(String::as_str), &names)?;
        if let (Some(fid), Some(v)) = (q.field_id, stored) {
            values.push((fid, v));
        }
        // Mapped answers live in their field; the rest are added to the description.
        if let (None, Some(text)) = (q.field_id, text) {
            lines.push(format!("**{}**  \n{}", q.label.replace(['*', '_'], ""), text.trim()));
        }
    }
    let mut body = description;
    if !lines.is_empty() {
        if !body.is_empty() {
            body.push_str("\n\n");
        }
        body.push_str(&lines.join("\n\n"));
    }

    let mut tx = st.db.begin().await?;
    let type_row: Option<(Option<Uuid>, Option<Uuid>)> =
        sqlx::query_as("SELECT default_board_id, template_id FROM ticket_types WHERE id = $1").bind(form.type_id).fetch_optional(&mut *tx).await?;
    let (type_board, type_template) = type_row.unwrap_or((None, None));
    let board: Uuid = sqlx::query_scalar(
        "SELECT coalesce((SELECT id FROM boards WHERE id = $1 AND NOT archived), (SELECT id FROM boards WHERE id = $2 AND NOT archived),
                         (SELECT portal_board_id FROM company_settings), (SELECT id FROM boards ORDER BY position, name LIMIT 1))",
    )
    .bind(form.board_id)
    .bind(type_board)
    .fetch_optional(&mut *tx)
    .await?
    .flatten()
    .ok_or_else(|| ApiError::Conflict("the service desk isn't set up yet".into()))?;
    let category = match form.category_id {
        Some(cat) if crate::api::tickets::category_allowed(&mut tx, cat, board).await? => Some(cat),
        _ => None,
    };
    let created = tickets::create(
        &mut tx,
        NewTicket {
            client_id: Some(c.client_id),
            site_id: c.site_id,
            contact_id: Some(c.id),
            board_id: board,
            type_id: form.type_id,
            category_id: category,
            priority,
            subject,
            body,
            body_public: true,
            source: "portal",
            author: c.author(),
            ..Default::default()
        },
    )
    .await
    .map_err(|e| match e {
        sqlx::Error::RowNotFound => ApiError::Conflict("the service desk isn't set up yet".into()),
        e => e.into(),
    })?;
    // The answers are Markdown (bold labels); the request records the form it came from.
    sqlx::query("UPDATE ticket_events SET data = data || jsonb_build_object('format', 'md', 'request_form_id', $2::text) WHERE id = $1")
        .bind(created.event_id)
        .bind(form.id)
        .execute(&mut *tx)
        .await?;
    for (field, v) in &values {
        sqlx::query("INSERT INTO custom_field_values (field_id, ticket_id, value, source, updated_at) VALUES ($1, $2, $3, 'user', now())")
            .bind(field)
            .bind(created.id)
            .bind(v)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(tpl) = form.template_id.or(type_template) {
        match crate::api::tickets::apply_checklist(&mut tx, created.id, tpl, Some(c.client_id)).await {
            Ok(()) | Err(ApiError::BadRequest(_) | ApiError::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    tx.commit().await?;
    record_files(st, created.id, created.event_id, c.id, files).await?;
    crate::ticket_rules::fire(st, created.id, crate::ticket_rules::Trigger::Created).await;
    tickets::notify_created(st, created.id).await;
    tickets::announce(st, created.id).await;
    Ok(Json(json!({ "id": created.id, "number": created.number })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(kind: &str, required: bool) -> QuestionRow {
        QuestionRow {
            id: Uuid::nil(),
            label: "Asset".into(),
            kind: kind.into(),
            options: vec!["A".into(), "B".into()],
            required,
            field_id: None,
            field_kind: None,
            field_options: None,
        }
    }

    #[test]
    fn answers_are_checked_by_kind() {
        assert!(answer(&q("text", true), Some("  "), &[]).is_err());
        assert_eq!(answer(&q("text", false), None, &[]).unwrap(), (None, None));
        assert_eq!(answer(&q("number", true), Some("4.5"), &[]).unwrap().1.as_deref(), Some("4.5"));
        assert!(answer(&q("number", true), Some("four"), &[]).is_err());
        assert!(answer(&q("date", true), Some("2026-13-01"), &[]).is_err());
        assert!(answer(&q("select", true), Some("C"), &[]).is_err());
        assert_eq!(answer(&q("checkbox", false), None, &[]).unwrap().1.as_deref(), Some("No"));
        assert!(answer(&q("checkbox", true), Some("off"), &[]).is_err());
        assert!(answer(&q("file", true), None, &[]).is_err());
        assert_eq!(answer(&q("file", true), None, &["a.png", "b.pdf"]).unwrap().1.as_deref(), Some("a.png, b.pdf"));
        // Mapped: the value goes into the field as its kind wants.
        let mut m = q("checkbox", false);
        m.field_id = Some(Uuid::nil());
        m.field_kind = Some("bool".into());
        assert_eq!(answer(&m, Some("on"), &[]).unwrap().0, Some(json!(true)));
        let mut m = q("long", false);
        m.field_id = Some(Uuid::nil());
        m.field_kind = Some("text".into());
        assert!(answer(&m, Some(&"x".repeat(3000)), &[]).is_err(), "a mapped text field keeps its own limit");
    }
}
