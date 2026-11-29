//! Approvals on a ticket, the signed-in person's pending approvals, and the public one-click
//! page. The chain logic is [`crate::ticket_approvals`].

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::visible;
use crate::auth::{self, Role, User};
use crate::error::{ApiError, ApiResult};
use crate::ratelimit::ClientIp;
use crate::state::AppState;
use crate::ticket_approvals::{self, ApproverIn};

#[derive(Serialize, sqlx::FromRow)]
pub struct ApprovalOut {
    id: Uuid,
    step: i16,
    approver_kind: String,
    user_id: Option<Uuid>,
    contact_id: Option<Uuid>,
    approver_name: String,
    approver_email: String,
    state: String,
    comment: String,
    requested_by_name: Option<String>,
    requested_at: DateTime<Utc>,
    asked_at: Option<DateTime<Utc>>,
    decided_at: Option<DateTime<Utc>>,
    decided_by_name: String,
}

/// `GET /tickets/{id}/approvals`: the chains, newest first, with the state now.
pub async fn list_approvals(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    visible(&st, &u, id).await?;
    let rows: Vec<ApprovalOut> = sqlx::query_as(
        "SELECT a.id, a.step, a.approver_kind, a.user_id, a.contact_id, a.approver_name, a.approver_email, a.state, a.comment,
                u.name AS requested_by_name, a.requested_at, a.asked_at, a.decided_at, a.decided_by_name
           FROM ticket_approvals a LEFT JOIN users u ON u.id = a.requested_by
          WHERE a.ticket_id = $1 ORDER BY a.requested_at DESC, a.step, lower(a.approver_name)",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    let mut conn = st.db.acquire().await?;
    let state = ticket_approvals::state(&mut conn, id).await?;
    let waiting = ticket_approvals::waiting(&mut conn, id).await?;
    Ok(Json(json!({ "state": state, "waiting": waiting, "approvals": rows })))
}

#[derive(Deserialize)]
pub struct RequestIn {
    approvers: Vec<ApproverIn>,
}

/// `POST /tickets/{id}/approvals`: asks the approvers, step by step.
pub async fn request_approval(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<RequestIn>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    visible(&st, &u, id).await?;
    ticket_approvals::request(&st, id, &b.approvers, Some(u.id), &u.name).await?;
    auth::audit(&st.db, Some(u.id), "ticket.approval_request", Some(("ticket", id)), json!({ "approvers": b.approvers.len() })).await;
    crate::tickets::announce(&st, id).await;
    list_approvals(State(st), u, Path(id)).await
}

/// `DELETE /tickets/{id}/approvals`: cancels the pending chain.
pub async fn cancel_approval(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    visible(&st, &u, id).await?;
    if !ticket_approvals::cancel(&st, id, u.id).await? {
        return Err(ApiError::Conflict("no approval is waiting".into()));
    }
    auth::audit(&st.db, Some(u.id), "ticket.approval_cancel", Some(("ticket", id)), json!({})).await;
    list_approvals(State(st), u, Path(id)).await
}

#[derive(Deserialize)]
pub struct DecisionIn {
    /// approve or reject.
    decision: String,
    #[serde(default)]
    comment: String,
}

fn approve(d: &str) -> ApiResult<bool> {
    match d {
        "approve" | "approved" => Ok(true),
        "reject" | "rejected" => Ok(false),
        _ => Err(ApiError::BadRequest("decide approve or reject".into())),
    }
}

/// `POST /tickets/{id}/approvals/{aid}`: the approver decides, or someone with desk.manage
/// records the decision for them (an approval given by phone).
pub async fn decide_approval(
    State(st): State<Arc<AppState>>,
    u: User,
    Path((id, aid)): Path<(Uuid, Uuid)>,
    Json(b): Json<DecisionIn>,
) -> ApiResult<Json<Value>> {
    visible(&st, &u, id).await?;
    let ok = approve(&b.decision)?;
    let row: Option<(Uuid, Option<Uuid>)> =
        sqlx::query_as("SELECT ticket_id, user_id FROM ticket_approvals WHERE id = $1").bind(aid).fetch_optional(&st.db).await?;
    let Some((ticket, approver)) = row.filter(|r| r.0 == id) else { return Err(ApiError::NotFound("approval")) };
    if approver != Some(u.id) && u.desk_manage().is_err() {
        return Err(ApiError::Denied("only the approver can decide this".into()));
    }
    let d = ticket_approvals::decide(&st, aid, ok, &b.comment, &u.name, Some(u.id)).await?;
    auth::audit(&st.db, Some(u.id), "ticket.approval_decide", Some(("ticket", ticket)), json!({ "approval_id": aid, "decision": b.decision, "chain": d.chain }))
        .await;
    list_approvals(State(st), u, Path(id)).await
}

/// `GET /approvals`: what waits for the signed-in person's decision.
pub async fn my_approvals(State(st): State<Arc<AppState>>, u: User) -> ApiResult<Json<Value>> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(Uuid, Uuid, i64, String, Option<String>, i16, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT a.id, t.id, t.number, t.subject, c.name, a.step, a.asked_at
           FROM ticket_approvals a JOIN tickets t ON t.id = a.ticket_id LEFT JOIN clients c ON c.id = t.client_id
          WHERE a.user_id = $1 AND a.state = 'pending' AND a.asked_at IS NOT NULL AND ($2::uuid[] IS NULL OR t.client_id = ANY($2))
            AND NOT (t.board_id = ANY($3))
          ORDER BY a.asked_at",
    )
    .bind(u.id)
    .bind(u.scope())
    .bind(u.hidden_boards())
    .fetch_all(&st.db)
    .await?;
    let list: Vec<Value> = rows
        .into_iter()
        .map(|(id, ticket_id, number, subject, client, step, asked)| {
            json!({ "id": id, "ticket_id": ticket_id, "number": number, "subject": subject, "client_name": client, "step": step, "asked_at": asked })
        })
        .collect();
    Ok(Json(json!(list)))
}

// ---------------------------------------------------------------------------
// The one-click page (no sign-in: the token is the credential)
// ---------------------------------------------------------------------------

/// `GET /approve/{token}`: what's being approved.
pub async fn approval_page(State(st): State<Arc<AppState>>, Path(token): Path<String>) -> ApiResult<Json<Value>> {
    let row: Option<(i64, String, String, i16, String, String, bool)> = sqlx::query_as(
        "SELECT t.number, t.subject, a.approver_name, a.step, a.state,
                coalesce((SELECT e.body FROM ticket_events e WHERE e.ticket_id = t.id AND e.kind = 'created' AND e.public ORDER BY e.id LIMIT 1), ''),
                a.token_expires_at <= now()
           FROM ticket_approvals a JOIN tickets t ON t.id = a.ticket_id WHERE a.token_hash = $1",
    )
    .bind(auth::token_hash(token.trim()))
    .fetch_optional(&st.db)
    .await?;
    let (number, subject, name, step, state, description, expired) = row.ok_or(ApiError::NotFound("approval"))?;
    Ok(Json(json!({
        "number": number, "subject": subject, "approver_name": name, "step": step, "state": state,
        "description": description.chars().take(2000).collect::<String>(), "expired": expired,
        "company_name": crate::email::brand(&st),
    })))
}

/// `POST /approve/{token}`: approves or rejects, once.
pub async fn approval_answer(
    State(st): State<Arc<AppState>>,
    ClientIp(ip): ClientIp,
    Path(token): Path<String>,
    Json(b): Json<DecisionIn>,
) -> ApiResult<Json<Value>> {
    let ok = approve(&b.decision)?;
    let key = format!("approve:{ip}");
    st.limits.login_ip.check(&key).map_err(ApiError::TooManyRequests)?;
    let Some(id) = ticket_approvals::by_token(&st.db, &token).await? else {
        st.limits.login_ip.fail(&key);
        return Err(ApiError::NotFound("approval"));
    };
    let name: String = sqlx::query_scalar("SELECT approver_name FROM ticket_approvals WHERE id = $1").bind(id).fetch_one(&st.db).await?;
    let d = ticket_approvals::decide(&st, id, ok, &b.comment, &name, None).await?;
    auth::audit(&st.db, None, "ticket.approval_decide", Some(("ticket", d.ticket_id)), json!({ "approval_id": id, "decision": b.decision, "via": "link" })).await;
    Ok(Json(json!({ "ok": true, "state": if ok { "approved" } else { "rejected" } })))
}
