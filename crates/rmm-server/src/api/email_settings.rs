//! Service desk email settings (docs/design/ticketing-revamp.md, T1): the templates, mail on
//! entering a status, the company signature and inbound options, and blocked senders. Needs
//! `desk.manage`; every change is audited. A technician's own signature is under `/me`.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::auth::{self, Role, User};
use crate::email_templates::{self as tpl, Audience, BUILT_IN, Reader, Template};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

#[derive(Serialize)]
pub struct TemplateRow {
    event: &'static str,
    label: &'static str,
    reader: Reader,
    subject: String,
    body_md: String,
    enabled: bool,
    /// Edited (a stored row); false: the built-in wording.
    customized: bool,
    default_subject: &'static str,
    default_body: &'static str,
    /// Variables this template has beyond the common ones.
    extra: &'static [&'static str],
    updated_at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
pub struct EmailSettings {
    options: crate::email::EmailOptions,
    templates: Vec<TemplateRow>,
    common_vars: &'static [&'static str],
}

pub async fn get(State(st): State<Arc<AppState>>, u: User) -> ApiResult<Json<EmailSettings>> {
    u.desk_manage()?;
    let rows: Vec<(String, String, String, bool, DateTime<Utc>)> =
        sqlx::query_as("SELECT event, subject, body_md, enabled, updated_at FROM email_templates").fetch_all(&st.db).await?;
    let templates = BUILT_IN
        .iter()
        .map(|b| {
            let row = rows.iter().find(|r| r.0 == b.event);
            TemplateRow {
                event: b.event,
                label: b.label,
                reader: b.reader,
                subject: row.map(|r| r.1.clone()).unwrap_or_else(|| b.subject.into()),
                body_md: row.map(|r| r.2.clone()).unwrap_or_else(|| b.body.into()),
                enabled: row.is_none_or(|r| r.3),
                customized: row.is_some(),
                default_subject: b.subject,
                default_body: b.body,
                extra: b.extra,
                updated_at: row.map(|r| r.4),
            }
        })
        .collect();
    Ok(Json(EmailSettings { options: crate::email::options(&st.db).await?, templates, common_vars: tpl::COMMON_VARS }))
}

fn check_signature(s: &str) -> ApiResult<String> {
    let s = s.trim().to_string();
    if s.chars().count() > 2000 {
        return Err(ApiError::BadRequest("a signature is limited to 2,000 characters".into()));
    }
    Ok(s)
}

pub async fn put_options(State(st): State<Arc<AppState>>, u: User, Json(b): Json<crate::email::EmailOptions>) -> ApiResult<Json<crate::email::EmailOptions>> {
    u.desk_manage()?;
    let sig = check_signature(&b.email_signature)?;
    let out: crate::email::EmailOptions = sqlx::query_as(
        "UPDATE company_settings SET email_signature = $1, email_trim_signatures = $2, email_history = $3, updated_at = now(), updated_by = $4
         RETURNING email_signature, email_trim_signatures, email_history",
    )
    .bind(&sig)
    .bind(b.email_trim_signatures)
    .bind(b.email_history)
    .bind(u.id)
    .fetch_one(&st.db)
    .await?;
    auth::audit(&st.db, Some(u.id), "settings.email", None, json!({ "trim_signatures": out.email_trim_signatures, "history": out.email_history })).await;
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct TemplateBody {
    subject: String,
    body_md: String,
    #[serde(default = "yes")]
    enabled: bool,
}

fn yes() -> bool {
    true
}

fn check_template(event: &str, b: &TemplateBody) -> ApiResult<(String, String)> {
    if tpl::built_in(event).is_none() {
        return Err(ApiError::NotFound("template"));
    }
    let subject = b.subject.split_whitespace().collect::<Vec<_>>().join(" ");
    if subject.is_empty() || subject.chars().count() > 300 {
        return Err(ApiError::BadRequest("the subject must be 1-300 characters".into()));
    }
    let body = b.body_md.trim().to_string();
    if body.is_empty() || body.chars().count() > 20_000 {
        return Err(ApiError::BadRequest("the body must be 1-20,000 characters".into()));
    }
    Ok((subject, body))
}

pub async fn put_template(State(st): State<Arc<AppState>>, u: User, Path(event): Path<String>, Json(b): Json<TemplateBody>) -> ApiResult<Json<Value>> {
    u.desk_manage()?;
    let (subject, body) = check_template(&event, &b)?;
    sqlx::query(
        "INSERT INTO email_templates (event, subject, body_md, enabled, updated_by) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (event) DO UPDATE SET subject = $2, body_md = $3, enabled = $4, updated_by = $5, updated_at = now()",
    )
    .bind(&event)
    .bind(&subject)
    .bind(&body)
    .bind(b.enabled)
    .bind(u.id)
    .execute(&st.db)
    .await?;
    auth::audit(&st.db, Some(u.id), "settings.email_template", None, json!({ "event": event, "enabled": b.enabled })).await;
    Ok(Json(json!({ "ok": true })))
}

/// Back to the built-in wording.
pub async fn reset_template(State(st): State<Arc<AppState>>, u: User, Path(event): Path<String>) -> ApiResult<Json<Value>> {
    u.desk_manage()?;
    if tpl::built_in(&event).is_none() {
        return Err(ApiError::NotFound("template"));
    }
    sqlx::query("DELETE FROM email_templates WHERE event = $1").bind(&event).execute(&st.db).await?;
    auth::audit(&st.db, Some(u.id), "settings.email_template_reset", None, json!({ "event": event })).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct PreviewBody {
    event: String,
    subject: String,
    body_md: String,
    /// Fill the variables from this ticket (`10423` or `T-10423`); none: sample values.
    ticket: Option<String>,
}

/// A ticket the user may see, by number.
async fn ticket_by_number(st: &AppState, u: &User, n: &str) -> ApiResult<Uuid> {
    let n: i64 = n.trim().trim_start_matches(['T', 't']).trim_start_matches('-').parse().map_err(|_| ApiError::BadRequest("give a ticket number such as T-10423".into()))?;
    let id: Option<Uuid> = sqlx::query_scalar("SELECT id FROM tickets WHERE number = $1").bind(n).fetch_optional(&st.db).await?;
    let id = id.ok_or(ApiError::NotFound("ticket"))?;
    crate::api::tickets::visible(st, u, id).await?;
    Ok(id)
}

async fn preview_of(st: &AppState, u: &User, b: &PreviewBody) -> ApiResult<(tpl::Rendered, Option<Uuid>)> {
    let tb = TemplateBody { subject: b.subject.clone(), body_md: b.body_md.clone(), enabled: true };
    let (subject, body) = check_template(&b.event, &tb)?;
    let t = Template { event: b.event.clone(), subject, body_md: body, enabled: true };
    let reader = tpl::reader_of(&b.event);
    let (vars, ticket, client, marker) = match b.ticket.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(n) => {
            let id = ticket_by_number(st, u, n).await?;
            let mut v = tpl::sample_vars(st);
            v.extend(tpl::ticket_vars(st, id, Some(&u.name)).await?);
            let (number, subj, client): (i64, String, Option<Uuid>) =
                sqlx::query_as("SELECT number, subject, client_id FROM tickets WHERE id = $1").bind(id).fetch_one(&st.db).await?;
            (v, Some(id), client, Some((number, subj)))
        }
        None => (tpl::sample_vars(st), None, None, Some((10423, "Printer on floor 2 is offline".to_string()))),
    };
    let logo = crate::branding::resolve(st, client).image_key(crate::branding::Variant::LogoLight).is_some();
    let marker = if reader == Reader::Client { marker } else { None };
    let frame = tpl::Frame { client_id: client, ticket_id: ticket, marker: marker.as_ref().map(|(n, s)| (*n, s.as_str())), history: &[], logo };
    Ok((tpl::compose(st, &t, reader, &vars, &frame), client))
}

/// `POST /settings/email/preview`: the subject, text and HTML a template makes (the logo shown
/// from the branding URL instead of its `cid:` part).
pub async fn preview(State(st): State<Arc<AppState>>, u: User, Json(b): Json<PreviewBody>) -> ApiResult<Json<tpl::Rendered>> {
    u.desk_manage()?;
    let (mut r, client) = preview_of(&st, &u, &b).await?;
    if let Some(url) = crate::branding::resolve(&st, client).logo_light {
        r.html = r.html.replace("cid:brand-logo", &url);
    }
    Ok(Json(r))
}

/// `POST /settings/email/test`: sends the template, as previewed, to the signed-in user.
pub async fn send_test(State(st): State<Arc<AppState>>, u: User, Json(b): Json<PreviewBody>) -> ApiResult<Json<Value>> {
    u.desk_manage()?;
    if !crate::email::smtp_configured(&st) {
        return Err(ApiError::BadRequest("set up a mail server under Notifications first".into()));
    }
    let (r, _) = preview_of(&st, &u, &b).await?;
    crate::email::queue_test(&st, &u.email, r).await?;
    Ok(Json(json!({ "ok": true, "to": u.email })))
}

// ---------------------------------------------------------------------------
// Status notifications
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone)]
pub struct StatusRule {
    audience: Audience,
    template_event: String,
}

/// `GET /settings/email/status-notifications`: per board and status, who is mailed on entering it.
pub async fn status_notifications(State(st): State<Arc<AppState>>, u: User) -> ApiResult<Json<Value>> {
    u.desk_manage()?;
    let v: Value = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(jsonb_build_object('board_id', b.id, 'board_name', b.name, 'statuses',
                    (SELECT coalesce(jsonb_agg(jsonb_build_object('id', s.id, 'name', s.name, 'category', s.category, 'rules',
                        (SELECT coalesce(jsonb_agg(jsonb_build_object('audience', n.audience, 'template_event', n.template_event)
                                                   ORDER BY n.audience), '[]')
                           FROM board_status_notifications n WHERE n.status_id = s.id)) ORDER BY s.position, s.name), '[]')
                       FROM board_statuses s WHERE s.board_id = b.id)) ORDER BY lower(b.name)), '[]')
           FROM boards b WHERE NOT b.archived",
    )
    .fetch_one(&st.db)
    .await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct StatusRules {
    rules: Vec<StatusRule>,
}

pub async fn put_status_notifications(State(st): State<Arc<AppState>>, u: User, Path(status): Path<Uuid>, Json(b): Json<StatusRules>) -> ApiResult<Json<Value>> {
    u.desk_manage()?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM board_statuses WHERE id = $1)").bind(status).fetch_one(&st.db).await?;
    if !exists {
        return Err(ApiError::NotFound("status"));
    }
    let mut seen: Vec<Audience> = vec![];
    for r in &b.rules {
        if tpl::built_in(&r.template_event).is_none() || matches!(r.template_event.as_str(), "client_message" | "follow_up" | "forward") {
            return Err(ApiError::BadRequest(format!("{} can't be sent on a status change", r.template_event)));
        }
        if seen.contains(&r.audience) {
            return Err(ApiError::BadRequest(format!("{} is listed twice", r.audience.as_str())));
        }
        seen.push(r.audience);
    }
    let mut tx = st.db.begin().await?;
    sqlx::query("DELETE FROM board_status_notifications WHERE status_id = $1").bind(status).execute(&mut *tx).await?;
    for r in &b.rules {
        sqlx::query("INSERT INTO board_status_notifications (status_id, audience, template_event) VALUES ($1, $2, $3)")
            .bind(status)
            .bind(r.audience.as_str())
            .bind(&r.template_event)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    auth::audit(&st.db, Some(u.id), "settings.status_notifications", None, json!({ "status_id": status, "rules": b.rules.len() })).await;
    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Blocked senders
// ---------------------------------------------------------------------------

#[derive(Serialize, sqlx::FromRow)]
pub struct BlockedRow {
    id: Uuid,
    pattern: String,
    reason: String,
    created_by_name: Option<String>,
    created_at: DateTime<Utc>,
}

pub async fn list_blocked(State(st): State<Arc<AppState>>, u: User) -> ApiResult<Json<Vec<BlockedRow>>> {
    u.require(Role::Technician)?;
    Ok(Json(
        sqlx::query_as(
            "SELECT b.id, b.pattern, b.reason, u.name AS created_by_name, b.created_at
               FROM blocked_senders b LEFT JOIN users u ON u.id = b.created_by ORDER BY b.pattern",
        )
        .fetch_all(&st.db)
        .await?,
    ))
}

/// An address, or `*@domain`.
pub fn clean_pattern(p: &str) -> Result<String, String> {
    let p = p.trim().to_ascii_lowercase();
    let (local, domain) = p.split_once('@').ok_or("give an address or *@domain")?;
    let domain_ok = domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.') && domain.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    if !domain_ok || local.is_empty() || p.len() > 254 {
        return Err("give an address or *@domain".into());
    }
    if local == "*" {
        return Ok(p);
    }
    crate::tickets::clean_cc(std::slice::from_ref(&p)).map(|mut v| v.remove(0))
}

#[derive(Deserialize)]
pub struct NewBlocked {
    pattern: String,
    #[serde(default)]
    reason: String,
}

pub async fn add_blocked(State(st): State<Arc<AppState>>, u: User, Json(b): Json<NewBlocked>) -> ApiResult<Json<Value>> {
    u.desk_manage()?;
    let pattern = clean_pattern(&b.pattern).map_err(ApiError::BadRequest)?;
    let reason: String = b.reason.trim().chars().take(200).collect();
    let id = Uuid::new_v4();
    let n = sqlx::query("INSERT INTO blocked_senders (id, pattern, reason, created_by) VALUES ($1, $2, $3, $4) ON CONFLICT (pattern) DO NOTHING")
        .bind(id)
        .bind(&pattern)
        .bind(&reason)
        .bind(u.id)
        .execute(&st.db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(ApiError::Conflict(format!("{pattern} is blocked already")));
    }
    auth::audit(&st.db, Some(u.id), "email.block_sender", None, json!({ "pattern": pattern })).await;
    Ok(Json(json!({ "id": id, "pattern": pattern })))
}

pub async fn remove_blocked(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    u.desk_manage()?;
    let p: Option<String> = sqlx::query_scalar("DELETE FROM blocked_senders WHERE id = $1 RETURNING pattern").bind(id).fetch_optional(&st.db).await?;
    let p = p.ok_or(ApiError::NotFound("blocked sender"))?;
    auth::audit(&st.db, Some(u.id), "email.unblock_sender", None, json!({ "pattern": p })).await;
    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// The signed-in technician's signature
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize)]
pub struct Signature {
    signature: String,
}

pub async fn get_signature(State(st): State<Arc<AppState>>, u: User) -> ApiResult<Json<Signature>> {
    u.require(Role::Technician)?;
    let signature: String = sqlx::query_scalar("SELECT signature FROM users WHERE id = $1").bind(u.id).fetch_one(&st.db).await?;
    Ok(Json(Signature { signature }))
}

pub async fn put_signature(State(st): State<Arc<AppState>>, u: User, Json(b): Json<Signature>) -> ApiResult<Json<Signature>> {
    u.require(Role::Technician)?;
    let signature = check_signature(&b.signature)?;
    sqlx::query("UPDATE users SET signature = $2 WHERE id = $1").bind(u.id).bind(&signature).execute(&st.db).await?;
    Ok(Json(Signature { signature }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocked_patterns() {
        assert_eq!(clean_pattern(" Spam@Example.COM ").unwrap(), "spam@example.com");
        assert_eq!(clean_pattern("*@bulk.example").unwrap(), "*@bulk.example");
        for bad in ["example.com", "*@", "@x.co", "*@nodot", "a b@x.co", "*@x.co/evil"] {
            assert!(clean_pattern(bad).is_err(), "{bad}");
        }
    }
}
