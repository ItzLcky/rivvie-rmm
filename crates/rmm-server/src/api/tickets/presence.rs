//! Presence: who else has a ticket open, and who is writing a reply on it, so two technicians
//! don't answer the same client twice. In memory only (nothing in Postgres): the page sends a
//! heartbeat every 15 s and an entry lapses 30 s after its last one. Changes are fanned out as
//! `ticket_presence` hub events, scoped to the ticket's client like every ticket event, so
//! people only hear about tickets they can see.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::visible;
use crate::auth::{Role, User};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// An entry lapses this long after its last heartbeat.
const TTL: Duration = Duration::from_secs(30);

#[derive(Clone, Serialize)]
pub struct Viewer {
    user_id: Uuid,
    name: String,
    /// viewing or replying
    state: &'static str,
    /// When they opened it (or started replying).
    since: DateTime<Utc>,
    #[serde(skip)]
    seen: Instant,
}

/// Ticket → who is on it.
static PRESENCE: LazyLock<Mutex<HashMap<Uuid, Vec<Viewer>>>> = LazyLock::new(Default::default);

/// Drops lapsed entries everywhere; returns whether `ticket`'s list changed.
fn prune(map: &mut HashMap<Uuid, Vec<Viewer>>, ticket: Uuid, now: Instant) -> bool {
    let mut changed = false;
    map.retain(|t, list| {
        let before = list.len();
        list.retain(|v| now.duration_since(v.seen) < TTL);
        if *t == ticket && list.len() != before {
            changed = true;
        }
        !list.is_empty()
    });
    changed
}

/// Records `user`'s heartbeat; returns the ticket's viewers and whether anything changed.
fn beat(map: &mut HashMap<Uuid, Vec<Viewer>>, ticket: Uuid, user: Uuid, name: &str, state: &'static str, now: Instant) -> (Vec<Viewer>, bool) {
    let mut changed = prune(map, ticket, now);
    let list = map.entry(ticket).or_default();
    match list.iter_mut().find(|v| v.user_id == user) {
        Some(v) => {
            if v.state != state {
                v.state = state;
                v.since = Utc::now();
                changed = true;
            }
            v.seen = now;
        }
        None => {
            list.push(Viewer { user_id: user, name: name.to_string(), state, since: Utc::now(), seen: now });
            changed = true;
        }
    }
    list.sort_by_key(|v| v.since);
    (list.clone(), changed)
}

fn leave(map: &mut HashMap<Uuid, Vec<Viewer>>, ticket: Uuid, user: Uuid, now: Instant) -> (Vec<Viewer>, bool) {
    let mut changed = prune(map, ticket, now);
    let Some(list) = map.get_mut(&ticket) else { return (vec![], changed) };
    let before = list.len();
    list.retain(|v| v.user_id != user);
    changed |= list.len() != before;
    let out = list.clone();
    if out.is_empty() {
        map.remove(&ticket);
    }
    (out, changed)
}

async fn publish(st: &AppState, ticket: Uuid, client: Option<Uuid>, viewers: &[Viewer]) {
    let board: Option<Uuid> = sqlx::query_scalar("SELECT board_id FROM tickets WHERE id = $1").bind(ticket).fetch_optional(&st.db).await.ok().flatten();
    st.hub.publish(crate::hub::Event::TicketPresence { id: ticket, client_id: client, board_id: board, viewers: json!(viewers) });
}

#[derive(Deserialize)]
pub struct PresenceIn {
    /// viewing (default) or replying.
    #[serde(default)]
    state: Option<String>,
}

/// `POST /tickets/{id}/presence`: a heartbeat. Returns everyone on the ticket, you included.
pub async fn presence(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<PresenceIn>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    let state = match b.state.as_deref().unwrap_or("viewing") {
        "viewing" => "viewing",
        "replying" => "replying",
        _ => return Err(ApiError::BadRequest("state must be viewing or replying".into())),
    };
    let client = visible(&st, &u, id).await?;
    let (viewers, changed) = beat(&mut PRESENCE.lock().unwrap(), id, u.id, &u.name, state, Instant::now());
    if changed {
        publish(&st, id, client, &viewers).await;
    }
    Ok(Json(json!({ "viewers": viewers })))
}

/// `DELETE /tickets/{id}/presence`: you closed the page.
pub async fn leave_presence(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    let client = visible(&st, &u, id).await?;
    let (viewers, changed) = leave(&mut PRESENCE.lock().unwrap(), id, u.id, Instant::now());
    if changed {
        publish(&st, id, client, &viewers).await;
    }
    Ok(Json(json!({ "viewers": viewers })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heartbeats_lapse_and_change() {
        let mut map = HashMap::new();
        let (t, a, b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let now = Instant::now();
        let (v, changed) = beat(&mut map, t, a, "Alex", "viewing", now);
        assert!(changed && v.len() == 1);
        let (_, changed) = beat(&mut map, t, a, "Alex", "viewing", now + Duration::from_secs(10));
        assert!(!changed, "a plain heartbeat is no news");
        let (v, changed) = beat(&mut map, t, b, "Bo", "replying", now + Duration::from_secs(12));
        assert!(changed && v.len() == 2);
        let (v, changed) = beat(&mut map, t, a, "Alex", "replying", now + Duration::from_secs(20));
        assert!(changed && v.iter().all(|x| x.state == "replying"));
        // Bo stops sending: gone 30 s after the last heartbeat.
        let (v, changed) = beat(&mut map, t, a, "Alex", "replying", now + Duration::from_secs(43));
        assert!(changed && v.len() == 1 && v[0].user_id == a, "Bo lapsed");
        let (v, changed) = leave(&mut map, t, a, now + Duration::from_secs(44));
        assert!(changed && v.is_empty() && map.is_empty());
        let (_, changed) = leave(&mut map, t, a, now + Duration::from_secs(45));
        assert!(!changed);
    }
}
