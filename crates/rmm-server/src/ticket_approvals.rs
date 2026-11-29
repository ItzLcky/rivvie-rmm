//! Approvals: a chain of steps on a ticket, each step one or more approvers (a user, a contact,
//! or the client's primary contact). Step 1's approvers are asked first; when every approver of
//! a step has approved, the next step is asked; one rejection rejects the chain and cancels the
//! rest. Each approver gets the `approval_request` mail with one-click links: a random token,
//! stored hashed, single use, valid for 14 days. Technicians decide in the dashboard.
//!
//! Types with `requires_approval` ask the client's primary contact when a ticket of the type is
//! opened ([`auto_request`], from `ticket_rules::fire`). Statuses in `status_approval_holds`
//! can't be left while a ticket waits ([`waiting`], checked by `ticket_rules::check_move`).
//! A decision runs the `approval_decided` rules.

use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use tracing::warn;
use uuid::Uuid;

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::email_templates::{self as tpl, Recipient};
use crate::tickets::{self, Author};

pub const TOKEN_DAYS: i64 = 14;
const MAX_APPROVERS: usize = 10;

/// One approver as asked for.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ApproverIn {
    /// user, contact or primary_contact.
    pub kind: String,
    #[serde(default)]
    pub user_id: Option<Uuid>,
    #[serde(default)]
    pub contact_id: Option<Uuid>,
    /// 1-10; approvers of one step are asked together. Default: the next step after the one before.
    #[serde(default)]
    pub step: Option<i16>,
}

/// none, pending, approved or rejected (cancelled rows don't count).
pub async fn state(db: &mut PgConnection, ticket_id: Uuid) -> sqlx::Result<String> {
    sqlx::query_scalar(
        "SELECT CASE WHEN bool_or(state = 'rejected') THEN 'rejected' WHEN bool_or(state = 'pending') THEN 'pending'
                     WHEN bool_or(state = 'approved') THEN 'approved' ELSE 'none' END
           FROM ticket_approvals WHERE ticket_id = $1 AND state <> 'cancelled'",
    )
    .bind(ticket_id)
    .fetch_one(&mut *db)
    .await
}

/// Whether the ticket is held for approval: a chain that isn't approved, or none yet on a type
/// that needs one.
pub async fn waiting(db: &mut PgConnection, ticket_id: Uuid) -> sqlx::Result<bool> {
    let s = state(db, ticket_id).await?;
    if s == "none" {
        return sqlx::query_scalar("SELECT coalesce(ty.requires_approval, false) FROM tickets t LEFT JOIN ticket_types ty ON ty.id = t.type_id WHERE t.id = $1")
            .bind(ticket_id)
            .fetch_one(&mut *db)
            .await;
    }
    Ok(s != "approved")
}

/// Steps renumbered 1.. in order, each approver resolved to a person with an address.
struct Resolved {
    step: i16,
    kind: String,
    user_id: Option<Uuid>,
    contact_id: Option<Uuid>,
    name: String,
    email: String,
}

async fn resolve(db: &mut PgConnection, ticket_id: Uuid, list: &[ApproverIn]) -> ApiResult<Vec<Resolved>> {
    if list.is_empty() || list.len() > MAX_APPROVERS {
        return Err(ApiError::BadRequest(format!("ask 1-{MAX_APPROVERS} approvers")));
    }
    let client: Option<Uuid> = sqlx::query_scalar("SELECT client_id FROM tickets WHERE id = $1").bind(ticket_id).fetch_one(&mut *db).await?;
    // Steps as given (or following on), then renumbered without gaps.
    let mut last = 0i16;
    let mut raw: Vec<(i16, &ApproverIn)> = vec![];
    for a in list {
        let s = a.step.unwrap_or(last + 1);
        if !(1..=10).contains(&s) {
            return Err(ApiError::BadRequest("steps are 1-10".into()));
        }
        last = s;
        raw.push((s, a));
    }
    let mut steps: Vec<i16> = raw.iter().map(|r| r.0).collect();
    steps.sort();
    steps.dedup();
    let mut out = vec![];
    for (s, a) in raw {
        let step = steps.iter().position(|x| *x == s).unwrap_or(0) as i16 + 1;
        let (user_id, contact_id, name, email) = match a.kind.as_str() {
            "user" => {
                let id = a.user_id.ok_or_else(|| ApiError::BadRequest("choose the approver".into()))?;
                let row: Option<(String, String, bool)> = sqlx::query_as(
                    "SELECT name, email, ticket_board_visible((SELECT board_id FROM tickets WHERE id = $2), id) FROM users WHERE id = $1 AND NOT disabled",
                )
                .bind(id)
                .bind(ticket_id)
                .fetch_optional(&mut *db)
                .await?;
                let (n, e, sees) = row.ok_or_else(|| ApiError::BadRequest("the approver must be an active user".into()))?;
                // A restricted board: the approver must be someone who may see its tickets.
                if !sees {
                    return Err(ApiError::BadRequest(format!("{n} has no access to this ticket's board")));
                }
                (Some(id), None, n, e)
            }
            "contact" | "primary_contact" => {
                let row: Option<(Uuid, String, String)> = if a.kind == "contact" {
                    let id = a.contact_id.ok_or_else(|| ApiError::BadRequest("choose the contact".into()))?;
                    sqlx::query_as("SELECT id, name, email FROM contacts WHERE id = $1 AND client_id = $2")
                        .bind(id)
                        .bind(client)
                        .fetch_optional(&mut *db)
                        .await?
                } else {
                    sqlx::query_as("SELECT id, name, email FROM contacts WHERE client_id = $1 AND is_primary ORDER BY lower(name) LIMIT 1")
                        .bind(client)
                        .fetch_optional(&mut *db)
                        .await?
                };
                let (id, n, e) = row.ok_or_else(|| {
                    ApiError::BadRequest(if a.kind == "contact" {
                        "the approver must be one of the ticket's client's contacts".into()
                    } else {
                        "the client has no primary contact".into()
                    })
                })?;
                if e.trim().is_empty() {
                    return Err(ApiError::BadRequest(format!("{n} has no email address to send the request to")));
                }
                (None, Some(id), n, e)
            }
            other => return Err(ApiError::BadRequest(format!("an approver is a user, a contact or the primary contact, not {other}"))),
        };
        out.push(Resolved { step, kind: a.kind.clone(), user_id, contact_id, name, email });
    }
    out.sort_by_key(|r| r.step);
    Ok(out)
}

/// Asks for approval on the ticket. Refused while another chain is pending.
pub async fn request(st: &AppState, ticket_id: Uuid, list: &[ApproverIn], by: Option<Uuid>, by_name: &str) -> ApiResult<()> {
    let mut tx = st.db.begin().await?;
    sqlx::query("SELECT 1 FROM tickets WHERE id = $1 FOR UPDATE").bind(ticket_id).execute(&mut *tx).await?;
    if state(&mut tx, ticket_id).await? == "pending" {
        return Err(ApiError::Conflict("an approval is already waiting on this ticket: cancel it first".into()));
    }
    let people = resolve(&mut tx, ticket_id, list).await?;
    for p in &people {
        sqlx::query(
            "INSERT INTO ticket_approvals (id, ticket_id, step, approver_kind, user_id, contact_id, approver_name, approver_email, requested_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(Uuid::new_v4())
        .bind(ticket_id)
        .bind(p.step)
        .bind(&p.kind)
        .bind(p.user_id)
        .bind(p.contact_id)
        .bind(&p.name)
        .bind(&p.email)
        .bind(by)
        .execute(&mut *tx)
        .await?;
    }
    let chain = chain_text(&people.iter().map(|p| (p.step, p.name.clone())).collect::<Vec<_>>());
    let author = match by {
        Some(u) => Author::user(u),
        None => Author::system(by_name),
    };
    tickets::add_event(&mut tx, ticket_id, "approval", false, &author, &format!("Approval requested from {chain}."), json!({ "state": "requested" }))
        .await?;
    tx.commit().await?;
    ask_next(st, ticket_id).await?;
    Ok(())
}

/// "Ann, then Bob and Cy": the chain in words.
pub fn chain_text(people: &[(i16, String)]) -> String {
    let mut steps: Vec<(i16, Vec<String>)> = vec![];
    for (s, n) in people {
        match steps.last_mut() {
            Some((ls, names)) if ls == s => names.push(n.clone()),
            _ => steps.push((*s, vec![n.clone()])),
        }
    }
    steps
        .into_iter()
        .map(|(_, names)| match names.as_slice() {
            [one] => one.clone(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
            [] => String::new(),
        })
        .collect::<Vec<_>>()
        .join(", then ")
}

/// Asks the approvers of the first step that still waits and hasn't been asked: a fresh token
/// for each and the request mail.
async fn ask_next(st: &AppState, ticket_id: Uuid) -> anyhow::Result<()> {
    let step: Option<i16> =
        sqlx::query_scalar("SELECT min(step) FROM ticket_approvals WHERE ticket_id = $1 AND state = 'pending'").bind(ticket_id).fetch_one(&st.db).await?;
    let Some(step) = step else { return Ok(()) };
    let rows: Vec<(Uuid, String, String, Option<Uuid>)> = sqlx::query_as(
        "SELECT id, approver_name, approver_email, user_id FROM ticket_approvals
          WHERE ticket_id = $1 AND step = $2 AND state = 'pending' AND asked_at IS NULL",
    )
    .bind(ticket_id)
    .bind(step)
    .fetch_all(&st.db)
    .await?;
    let description: String = sqlx::query_scalar(
        "SELECT coalesce((SELECT body FROM ticket_events WHERE ticket_id = $1 AND kind = 'created' AND public ORDER BY id LIMIT 1), '')",
    )
    .bind(ticket_id)
    .fetch_one(&st.db)
    .await?;
    for (id, name, email, user) in rows {
        let token = crate::auth::random_token();
        sqlx::query("UPDATE ticket_approvals SET asked_at = now(), token_hash = $2, token_expires_at = $3 WHERE id = $1")
            .bind(id)
            .bind(crate::auth::token_hash(&token))
            .bind(Utc::now() + Duration::days(TOKEN_DAYS))
            .execute(&st.db)
            .await?;
        let link = format!("{}/approve/{token}", st.cfg.public_url);
        let summary: String = description.chars().take(2000).collect();
        let mut vars = tpl::Vars::new();
        vars.insert("approver.name".into(), name);
        vars.insert("approval.comment".into(), summary);
        vars.insert("approval.approve_url".into(), format!("{link}?decision=approve"));
        vars.insert("approval.reject_url".into(), format!("{link}?decision=reject"));
        // One message each: every approver has their own links.
        tpl::send_for_ticket(st, ticket_id, "approval_request", &[Recipient::Address(email)], &vars, "approval", None).await?;
        if let Some(u) = user {
            // Their devices too, like an assignment.
            crate::push::ticket_event(st, u, "ticket_assigned", ticket_id, "approval needed").await;
        }
    }
    Ok(())
}

/// What a decision did.
pub struct Decided {
    pub ticket_id: Uuid,
    /// The chain now: pending, approved or rejected.
    pub chain: String,
}

/// Records `approve` (or a rejection) on one approval. `who` is the name shown on the timeline.
pub async fn decide(st: &AppState, approval_id: Uuid, approve: bool, comment: &str, who: &str, by: Option<Uuid>) -> ApiResult<Decided> {
    let comment: String = comment.trim().chars().take(5000).collect();
    let mut tx = st.db.begin().await?;
    #[allow(clippy::type_complexity)]
    let row: Option<(Uuid, i16, String, Option<Uuid>, String, Option<chrono::DateTime<Utc>>)> = sqlx::query_as(
        "SELECT ticket_id, step, state, contact_id, approver_name, asked_at FROM ticket_approvals WHERE id = $1 FOR UPDATE",
    )
    .bind(approval_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((ticket_id, step, cur, contact, approver, asked)) = row else { return Err(ApiError::NotFound("approval")) };
    if cur != "pending" {
        return Err(ApiError::Conflict(format!("this approval was already {cur}")));
    }
    if asked.is_none() {
        return Err(ApiError::Conflict("an earlier step hasn't been approved yet".into()));
    }
    let new = if approve { "approved" } else { "rejected" };
    sqlx::query("UPDATE ticket_approvals SET state = $2, comment = $3, decided_at = now(), decided_by_name = $4, token_hash = NULL WHERE id = $1")
        .bind(approval_id)
        .bind(new)
        .bind(&comment)
        .bind(who)
        .execute(&mut *tx)
        .await?;
    if !approve {
        sqlx::query("UPDATE ticket_approvals SET state = 'cancelled', token_hash = NULL WHERE ticket_id = $1 AND state = 'pending'")
            .bind(ticket_id)
            .execute(&mut *tx)
            .await?;
    }
    let chain = state(&mut tx, ticket_id).await?;
    let on_behalf = if who == approver { String::new() } else { format!(" (for {approver})") };
    let mut body = format!("{who}{on_behalf} {new} step {step}.");
    if !comment.is_empty() {
        body.push_str(&format!("\n\n{comment}"));
    }
    if chain != "pending" {
        body.push_str(if chain == "approved" { "\n\nApproved by everyone asked." } else { "" });
    }
    let author = match (by, contact) {
        (Some(u), _) => Author::user(u),
        (None, Some(c)) => Author { contact_id: Some(c), name: who.to_string(), ..Default::default() },
        _ => Author::system(who),
    };
    tickets::add_event(&mut tx, ticket_id, "approval", false, &author, &body, json!({ "approval_id": approval_id, "state": new, "step": step, "chain": chain }))
        .await?;
    tx.commit().await?;
    if approve && let Err(e) = ask_next(st, ticket_id).await {
        warn!(ticket = %ticket_id, "asking the next approvers: {e:#}");
    }
    if chain != "pending"
        && let Err(e) = tell_result(st, ticket_id, &chain).await
    {
        warn!(ticket = %ticket_id, "mailing the approval result: {e:#}");
    }
    crate::ticket_rules::fire(st, ticket_id, crate::ticket_rules::Trigger::ApprovalDecided).await;
    tickets::announce(st, ticket_id).await;
    Ok(Decided { ticket_id, chain })
}

/// The chain finished: tell whoever asked (else the owner).
async fn tell_result(st: &AppState, ticket_id: Uuid, chain: &str) -> anyhow::Result<()> {
    let to: Option<Uuid> = sqlx::query_scalar(
        "SELECT u.id FROM tickets t JOIN users u ON NOT u.disabled AND u.id = coalesce(
                (SELECT a.requested_by FROM ticket_approvals a WHERE a.ticket_id = t.id AND a.requested_by IS NOT NULL
                  ORDER BY a.requested_at DESC LIMIT 1), t.assignee_id)
          WHERE t.id = $1",
    )
    .bind(ticket_id)
    .fetch_optional(&st.db)
    .await?;
    let Some(to) = to else { return Ok(()) };
    // Who decided last, and what they said.
    let (approver, comment): (String, String) = sqlx::query_as(
        "SELECT coalesce(nullif(decided_by_name, ''), approver_name), comment FROM ticket_approvals
          WHERE ticket_id = $1 AND decided_at IS NOT NULL ORDER BY decided_at DESC LIMIT 1",
    )
    .bind(ticket_id)
    .fetch_optional(&st.db)
    .await?
    .unwrap_or_default();
    let result = if chain == "approved" { "Approved" } else { "Rejected" };
    let mut vars = tpl::Vars::new();
    vars.insert("approver.name".into(), approver);
    vars.insert("approval.result".into(), result.into());
    vars.insert("approval.result_lower".into(), result.to_lowercase());
    vars.insert("approval.comment".into(), comment);
    tpl::send_for_ticket(st, ticket_id, "approval_result", &[Recipient::User(to)], &vars, "approval", None).await?;
    Ok(())
}

/// The approval a one-click token stands for, while it's valid.
pub async fn by_token(db: &sqlx::PgPool, token: &str) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar("SELECT id FROM ticket_approvals WHERE token_hash = $1 AND state = 'pending' AND token_expires_at > now()")
        .bind(crate::auth::token_hash(token.trim()))
        .fetch_optional(db)
        .await
}

/// Cancels the pending chain. Returns whether there was one.
pub async fn cancel(st: &AppState, ticket_id: Uuid, by: Uuid) -> ApiResult<bool> {
    let mut tx = st.db.begin().await?;
    let n = sqlx::query("UPDATE ticket_approvals SET state = 'cancelled', token_hash = NULL WHERE ticket_id = $1 AND state = 'pending'")
        .bind(ticket_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if n > 0 {
        tickets::add_event(&mut tx, ticket_id, "approval", false, &Author::user(by), "Approval request cancelled.", json!({ "state": "cancelled" })).await?;
    }
    tx.commit().await?;
    if n > 0 {
        tickets::announce(st, ticket_id).await;
    }
    Ok(n > 0)
}

/// A new ticket of a type that needs approval: ask the client's primary contact, unless someone
/// already asked. Without one, say so on the timeline.
pub async fn auto_request(st: &AppState, ticket_id: Uuid) -> anyhow::Result<()> {
    let any: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ticket_approvals WHERE ticket_id = $1)").bind(ticket_id).fetch_one(&st.db).await?;
    if any {
        return Ok(());
    }
    let list = [ApproverIn { kind: "primary_contact".into(), user_id: None, contact_id: None, step: None }];
    match request(st, ticket_id, &list, None, "Approval").await {
        Ok(()) => Ok(()),
        Err(ApiError::BadRequest(why)) => {
            let mut conn = st.db.acquire().await?;
            tickets::add_event(
                &mut conn,
                ticket_id,
                "approval",
                false,
                &Author::system("Approval"),
                &format!("This type of ticket needs approval, but nobody could be asked: {why}. Ask for it from the ticket."),
                json!({ "state": "unrequested" }),
            )
            .await?;
            Ok(())
        }
        Err(e) => Err(anyhow::anyhow!("{e:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chains_in_words() {
        let p = |v: &[(i16, &str)]| v.iter().map(|(s, n)| (*s, n.to_string())).collect::<Vec<_>>();
        assert_eq!(chain_text(&p(&[(1, "Ann")])), "Ann");
        assert_eq!(chain_text(&p(&[(1, "Ann"), (2, "Bob")])), "Ann, then Bob");
        assert_eq!(chain_text(&p(&[(1, "Ann"), (2, "Bob"), (2, "Cy"), (2, "Di")])), "Ann, then Bob, Cy and Di");
    }
}
