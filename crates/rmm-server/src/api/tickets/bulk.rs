//! Bulk edits from the list. All or nothing: one ticket that can't take the change (an
//! assignee who can't see its client, a status that needs a resolution) rejects the batch.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::tags::{change_tags, check_tags};
use super::update::{Patch, after_change, apply, some};
use super::{check_resources, check_text, fetch};
use crate::auth::{self, Role, User};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::tickets::{self, Author};

#[derive(Deserialize)]
pub struct Bulk {
    ids: Vec<Uuid>,
    /// Move each ticket to the first status of this category on its board.
    status_category: Option<String>,
    priority: Option<i16>,
    #[serde(default, deserialize_with = "some")]
    assignee_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "some")]
    team_id: Option<Option<Uuid>>,
    // Ticket views (T2).
    /// Move to this board, keeping each status's category.
    board_id: Option<Uuid>,
    #[serde(default, deserialize_with = "some")]
    category_id: Option<Option<Uuid>>,
    /// Snooze until then (null wakes them).
    #[serde(default, deserialize_with = "some")]
    follow_up_at: Option<Option<DateTime<Utc>>>,
    /// Make them children of this ticket (null: no longer children).
    #[serde(default, deserialize_with = "some")]
    parent_id: Option<Option<Uuid>>,
    #[serde(default)]
    add_tags: Vec<Uuid>,
    #[serde(default)]
    remove_tags: Vec<Uuid>,
    #[serde(default)]
    add_resources: Vec<Uuid>,
    #[serde(default)]
    remove_resources: Vec<Uuid>,
    /// Set this resolution on each (public, emailed like one written on the ticket), before the
    /// status change, so a status that needs one accepts it.
    resolution: Option<String>,
    /// A public reply to each ticket's contact.
    reply: Option<String>,
}

pub async fn bulk(State(st): State<Arc<AppState>>, u: User, Json(b): Json<Bulk>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    if b.ids.is_empty() || b.ids.len() > 500 {
        return Err(ApiError::BadRequest("pick 1-500 tickets".into()));
    }
    if let Some(c) = &b.status_category
        && !tickets::CATEGORIES.contains(&c.as_str())
    {
        return Err(ApiError::BadRequest(format!("unknown status category {c}")));
    }
    let text = |v: &Option<String>| v.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let (resolution, reply) = (text(&b.resolution), text(&b.reply));
    for t in [&resolution, &reply].into_iter().flatten() {
        check_text(t, 100_000)?;
    }
    if b.add_tags.iter().any(|t| b.remove_tags.contains(t)) || b.add_resources.iter().any(|t| b.remove_resources.contains(t)) {
        return Err(ApiError::BadRequest("the same tag or person can't be both added and removed".into()));
    }
    if let Some(Some(p)) = b.parent_id
        && b.ids.contains(&p)
    {
        return Err(ApiError::BadRequest("the parent can't be one of the selected tickets".into()));
    }
    let mut changed = 0;
    let mut notify = vec![];
    // (ticket, event, text, a reply rather than a resolution)
    let mut emails: Vec<(Uuid, i64, String, bool)> = vec![];
    let mut assigned: Vec<(Uuid, Uuid)> = vec![];
    // Each ticket's updated_at before the change, for the rules.
    let mut before: Vec<(Uuid, chrono::DateTime<chrono::Utc>)> = vec![];
    let author = Author::user(u.id);
    let mut tx = st.db.begin().await?;
    let add_tags = check_tags(&mut tx, &b.add_tags).await?;
    let remove_tags = check_tags(&mut tx, &b.remove_tags).await?;
    for id in &b.ids {
        let cur = fetch(&st, &u, *id).await?;
        sqlx::query("SELECT 1 FROM tickets WHERE id = $1 FOR UPDATE").bind(id).execute(&mut *tx).await?;
        before.push((*id, cur.updated_at));
        if let Some(r) = &resolution {
            let e = tickets::add_event(&mut tx, *id, "resolution", true, &author, r, json!({ "format": "md" })).await?;
            sqlx::query("UPDATE tickets SET resolution = $2 WHERE id = $1").bind(id).bind(r).execute(&mut *tx).await?;
            crate::sla::replied(&mut tx, *id).await?;
            emails.push((*id, e, r.clone(), false));
        }
        // On a new board, the category of status it's in now (or the one asked for).
        let board = b.board_id.filter(|bd| *bd != cur.board_id);
        let category = b.status_category.as_deref().unwrap_or(&cur.status_category);
        let status_id = match (board, &b.status_category) {
            (Some(bd), _) => tickets::status_of(&mut tx, bd, category).await?.or(tickets::status_of(&mut tx, bd, "open").await?),
            (None, Some(c)) => tickets::status_of(&mut tx, cur.board_id, c).await?,
            (None, None) => None,
        };
        let p = Patch {
            status_id,
            board_id: board,
            priority: b.priority,
            assignee_id: b.assignee_id,
            team_id: b.team_id,
            category_id: b.category_id,
            follow_up_at: b.follow_up_at,
            parent_id: b.parent_id,
            ..Default::default()
        };
        if let Some(a) = apply(&st, &u, &mut tx, &cur, &p).await? {
            notify.push((*id, a));
        }
        if !add_tags.is_empty() || !remove_tags.is_empty() {
            change_tags(&mut tx, &u, *id, &add_tags, &remove_tags, false).await?;
        }
        if !b.add_resources.is_empty() || !b.remove_resources.is_empty() {
            assigned.extend(resources(&mut tx, &u, *id, &b.add_resources, &b.remove_resources).await?.into_iter().map(|a| (*id, a)));
        }
        if let Some(r) = &reply {
            // Markdown, as the composer writes it.
            let e = tickets::add_event(&mut tx, *id, "reply", true, &author, r, json!({ "format": "md" })).await?;
            crate::sla::replied(&mut tx, *id).await?;
            tickets::add_follower(&mut tx, *id, u.id).await?;
            emails.push((*id, e, r.clone(), true));
        }
        if resolution.is_some() || reply.is_some() {
            // The contact hears from this step already: no separate status mail for them.
            crate::email_templates::status_mail_covered(&mut tx, *id).await?;
        }
        changed += 1;
    }
    tx.commit().await?;
    for (id, event, body, is_reply) in &emails {
        // As the composer sends them: the reply (or resolved) template, Markdown, the ticket's CC
        // list and the technician's signature.
        let r = crate::email::Reply {
            ticket_id: *id,
            event_id: *event,
            body,
            markdown: true,
            author_id: Some(u.id),
            author: &u.name,
            cc: true,
            bcc: vec![],
            template: if *is_reply { "reply" } else { "resolved" },
        };
        if let Err(e) = crate::email::send_reply(&st, r).await {
            tracing::warn!(ticket = %id, "queueing reply email: {e:#}");
        }
    }
    for (id, a) in assigned.iter().filter(|(_, a)| *a != u.id) {
        if let Err(e) = crate::email::queue_assigned(&st, *id, *a, &u.name).await {
            tracing::warn!("queueing assignment email: {e:#}");
        }
    }
    for id in &b.ids {
        let n = notify.iter().find(|(t, _)| t == id).map(|(_, a)| *a);
        after_change(&st, &u, *id, n).await;
    }
    // The rules, per ticket, as a single edit or reply would run them.
    for (id, since) in before {
        let trigger = if reply.is_some() { crate::ticket_rules::Trigger::Replied { public: true, since } } else { crate::ticket_rules::Trigger::Updated(since) };
        crate::ticket_rules::fire(&st, id, trigger).await;
    }
    if let Some(Some(p)) = b.parent_id {
        tickets::announce(&st, p).await;
    }
    auth::audit(&st.db, Some(u.id), "ticket.bulk_update", None, json!({ "tickets": changed })).await;
    Ok(Json(json!({ "changed": changed })))
}

/// Adds and removes resources; returns the ones added.
async fn resources(db: &mut sqlx::PgConnection, u: &User, id: Uuid, add: &[Uuid], remove: &[Uuid]) -> ApiResult<Vec<Uuid>> {
    let (owner, client): (Option<Uuid>, Option<Uuid>) =
        sqlx::query_as("SELECT assignee_id, client_id FROM tickets WHERE id = $1").bind(id).fetch_one(&mut *db).await?;
    let had: Vec<Uuid> = sqlx::query_scalar("SELECT user_id FROM ticket_assignees WHERE ticket_id = $1").bind(id).fetch_all(&mut *db).await?;
    let mut want: Vec<Uuid> = had.iter().filter(|x| !remove.contains(x)).copied().collect();
    want.extend(add.iter().filter(|x| !had.contains(x) && Some(**x) != owner));
    let board = super::board_of(db, id).await?;
    let want = check_resources(db, &want, client, Some(board)).await?;
    let added: Vec<Uuid> = want.iter().filter(|x| !had.contains(x)).copied().collect();
    let removed: Vec<Uuid> = had.iter().filter(|x| !want.contains(x)).copied().collect();
    if added.is_empty() && removed.is_empty() {
        return Ok(vec![]);
    }
    let from = names(db, &had).await?;
    sqlx::query("DELETE FROM ticket_assignees WHERE ticket_id = $1 AND user_id = ANY($2)").bind(id).bind(&removed).execute(&mut *db).await?;
    sqlx::query("INSERT INTO ticket_assignees (ticket_id, user_id, added_by) SELECT $1, unnest($2::uuid[]), $3 ON CONFLICT DO NOTHING")
        .bind(id)
        .bind(&added)
        .bind(u.id)
        .execute(&mut *db)
        .await?;
    let to = names(db, &want).await?;
    tickets::add_event(db, id, "change", false, &Author::user(u.id), "", json!({ "field": "resources", "from": from, "to": to })).await?;
    Ok(added)
}

async fn names(db: &mut sqlx::PgConnection, ids: &[Uuid]) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar("SELECT name FROM users WHERE id = ANY($1) ORDER BY lower(name)").bind(ids).fetch_all(&mut *db).await
}
