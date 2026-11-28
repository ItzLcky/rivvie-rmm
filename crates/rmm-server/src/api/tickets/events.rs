//! Replies, notes and attachments.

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
    let body = b.body.trim();
    if body.is_empty() && (b.attachment_ids.is_empty() || b.kind == "resolution") {
        return Err(ApiError::BadRequest("write something first".into()));
    }
    check_text(body, 100_000)?;
    if b.attachment_ids.len() > 20 {
        return Err(ApiError::BadRequest("at most 20 attachments".into()));
    }
    let mut tx = st.db.begin().await?;
    let event_id = tickets::add_event(&mut tx, id, &b.kind, public, &Author::user(u.id), body, json!({})).await?;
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
    // Writing on a ticket keeps you posted on it.
    tickets::add_follower(&mut tx, id, u.id).await?;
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
            let e = tickets::add_event(&mut tx, c, "reply", true, &Author::user(u.id), body, json!({ "from_parent": id, "parent_number": cur.number }))
                .await?;
            crate::sla::replied(&mut tx, c).await?;
            copies.push((c, e));
        }
    }
    if let Some(s) = b.status_id {
        let p = Patch { status_id: Some(s), cascade: b.cascade, ..Default::default() };
        apply(&st, &u, &mut tx, &cur, &p).await?;
    }
    tx.commit().await?;
    let mut emailed = None;
    if public {
        match crate::email::queue_reply(&st, id, event_id, body, &u.name).await {
            Ok(m) => emailed = m,
            Err(e) => tracing::warn!(ticket = %id, "queueing reply email: {e:#}"),
        }
    }
    for (c, e) in &copies {
        if let Err(err) = crate::email::queue_reply(&st, *c, *e, body, &u.name).await {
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
    tickets::announce(&st, id).await;
    Ok(Json(json!({ "id": event_id, "emailed": emailed.is_some(), "children": copies.len() })))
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
