//! Bulk edits from the list.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::update::{Patch, after_change, apply, some};
use super::fetch;
use crate::auth::{self, Role, User};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::tickets;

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
    let mut changed = 0;
    let mut notify = vec![];
    // All or nothing: one invalid assignee rejects the whole batch.
    let mut tx = st.db.begin().await?;
    for id in &b.ids {
        let cur = fetch(&st, &u, *id).await?;
        let status_id = match &b.status_category {
            Some(c) => tickets::status_of(&mut tx, cur.board_id, c).await?,
            None => None,
        };
        let p = Patch { status_id, priority: b.priority, assignee_id: b.assignee_id, team_id: b.team_id, ..Default::default() };
        if let Some(a) = apply(&st, &u, &mut tx, &cur, &p).await? {
            notify.push((*id, a));
        }
        changed += 1;
    }
    tx.commit().await?;
    for id in &b.ids {
        let n = notify.iter().find(|(t, _)| t == id).map(|(_, a)| *a);
        after_change(&st, &u, *id, n).await;
    }
    auth::audit(&st.db, Some(u.id), "ticket.bulk_update", None, json!({ "tickets": changed })).await;
    Ok(Json(json!({ "changed": changed })))
}
