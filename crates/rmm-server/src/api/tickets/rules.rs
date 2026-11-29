//! Ticket rules, board transitions and approval holds: the Service desk settings (desk.manage).
//! The engine is [`crate::ticket_rules`].

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::auth::{self, User};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::ticket_rules::{self, Action, Group, Rule};

#[derive(Serialize, sqlx::FromRow)]
pub struct RuleOut {
    id: Uuid,
    name: String,
    description: String,
    enabled: bool,
    position: i32,
    trigger: String,
    trigger_config: Value,
    conditions: Value,
    actions: Value,
    stop: bool,
    board_ids: Vec<Uuid>,
    created_by_name: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    /// Runs in the last 30 days, and how many failed.
    runs: i64,
    failures: i64,
    last_run_at: Option<DateTime<Utc>>,
}

const RULE_SELECT: &str = "SELECT r.id, r.name, r.description, r.enabled, r.position, r.trigger, r.trigger_config, r.conditions, r.actions, r.stop,
       r.board_ids, u.name AS created_by_name, r.created_at, r.updated_at,
       (SELECT count(*) FROM ticket_rule_runs x WHERE x.rule_id = r.id) AS runs,
       (SELECT count(*) FROM ticket_rule_runs x WHERE x.rule_id = r.id AND NOT x.ok) AS failures,
       (SELECT max(at) FROM ticket_rule_runs x WHERE x.rule_id = r.id) AS last_run_at
  FROM ticket_rules r LEFT JOIN users u ON u.id = r.created_by";

pub async fn list_rules(State(st): State<Arc<AppState>>, u: User) -> ApiResult<Json<Vec<RuleOut>>> {
    u.desk_manage()?;
    Ok(Json(
        sqlx::query_as(sqlx::AssertSqlSafe(format!("{RULE_SELECT} ORDER BY r.trigger, r.position, lower(r.name), r.id")))
            .fetch_all(&st.db)
            .await?,
    ))
}

#[derive(Deserialize)]
pub struct RuleIn {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    enabled: bool,
    trigger: String,
    #[serde(default)]
    trigger_config: Value,
    #[serde(default)]
    conditions: Option<Group>,
    #[serde(default)]
    actions: Vec<Action>,
    #[serde(default)]
    stop: bool,
    #[serde(default)]
    board_ids: Vec<Uuid>,
}

impl RuleIn {
    fn check(&mut self) -> ApiResult<Rule> {
        self.name = self.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if self.name.is_empty() || self.name.chars().count() > 120 {
            return Err(ApiError::Field("name", "a name of 1-120 characters".into()));
        }
        if self.description.chars().count() > 1000 {
            return Err(ApiError::Field("description", "at most 1,000 characters".into()));
        }
        if self.trigger_config.is_null() {
            self.trigger_config = json!({});
        }
        let conditions = self.conditions.clone().unwrap_or_default();
        ticket_rules::validate(&self.trigger, &self.trigger_config, &conditions, &self.actions).map_err(ApiError::BadRequest)?;
        let (time, fields) = ticket_rules::parse_config(&self.trigger, &self.trigger_config).map_err(ApiError::BadRequest)?;
        if self.board_ids.len() > 100 {
            return Err(ApiError::BadRequest("at most 100 boards".into()));
        }
        self.board_ids.sort();
        self.board_ids.dedup();
        Ok(Rule {
            id: Uuid::nil(),
            name: self.name.clone(),
            time,
            fields,
            conditions,
            actions: self.actions.clone(),
            stop: self.stop,
            board_ids: self.board_ids.clone(),
        })
    }
}

async fn fetch_rule(st: &AppState, id: Uuid) -> ApiResult<RuleOut> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{RULE_SELECT} WHERE r.id = $1")))
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or(ApiError::NotFound("rule"))
}

pub async fn create_rule(State(st): State<Arc<AppState>>, u: User, Json(mut b): Json<RuleIn>) -> ApiResult<Json<RuleOut>> {
    u.desk_manage()?;
    let rule = b.check()?;
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO ticket_rules (id, name, description, enabled, position, trigger, trigger_config, conditions, actions, stop, board_ids, created_by)
         VALUES ($1, $2, $3, $4, (SELECT coalesce(max(position) + 1, 0) FROM ticket_rules WHERE trigger = $5), $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(id)
    .bind(&b.name)
    .bind(b.description.trim())
    .bind(b.enabled)
    .bind(&b.trigger)
    .bind(&b.trigger_config)
    .bind(json!(rule.conditions))
    .bind(json!(rule.actions))
    .bind(b.stop)
    .bind(&b.board_ids)
    .bind(u.id)
    .execute(&st.db)
    .await?;
    auth::audit(&st.db, Some(u.id), "ticket_rule.create", Some(("ticket_rule", id)), json!({ "name": b.name, "trigger": b.trigger, "enabled": b.enabled })).await;
    Ok(Json(fetch_rule(&st, id).await?))
}

pub async fn update_rule(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(mut b): Json<RuleIn>) -> ApiResult<Json<RuleOut>> {
    u.desk_manage()?;
    let rule = b.check()?;
    let n = sqlx::query(
        "UPDATE ticket_rules SET name = $2, description = $3, enabled = $4, trigger = $5, trigger_config = $6, conditions = $7, actions = $8,
                stop = $9, board_ids = $10, updated_at = now(),
                position = CASE WHEN trigger = $5 THEN position ELSE (SELECT coalesce(max(position) + 1, 0) FROM ticket_rules WHERE trigger = $5) END
          WHERE id = $1",
    )
    .bind(id)
    .bind(&b.name)
    .bind(b.description.trim())
    .bind(b.enabled)
    .bind(&b.trigger)
    .bind(&b.trigger_config)
    .bind(json!(rule.conditions))
    .bind(json!(rule.actions))
    .bind(b.stop)
    .bind(&b.board_ids)
    .execute(&st.db)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(ApiError::NotFound("rule"));
    }
    // A changed clock starts afresh.
    sqlx::query("DELETE FROM ticket_rule_fired WHERE rule_id = $1 AND $2 <> 'time'").bind(id).bind(&b.trigger).execute(&st.db).await?;
    auth::audit(&st.db, Some(u.id), "ticket_rule.update", Some(("ticket_rule", id)), json!({ "name": b.name, "trigger": b.trigger, "enabled": b.enabled })).await;
    Ok(Json(fetch_rule(&st, id).await?))
}

pub async fn remove_rule(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    u.desk_manage()?;
    let name: Option<String> = sqlx::query_scalar("DELETE FROM ticket_rules WHERE id = $1 RETURNING name").bind(id).fetch_optional(&st.db).await?;
    let name = name.ok_or(ApiError::NotFound("rule"))?;
    auth::audit(&st.db, Some(u.id), "ticket_rule.delete", Some(("ticket_rule", id)), json!({ "name": name })).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct OrderIn {
    /// The rules of one trigger, first to last.
    ids: Vec<Uuid>,
}

pub async fn order_rules(State(st): State<Arc<AppState>>, u: User, Json(b): Json<OrderIn>) -> ApiResult<Json<Value>> {
    u.desk_manage()?;
    if b.ids.len() > 1000 {
        return Err(ApiError::BadRequest("too many rules".into()));
    }
    let mut tx = st.db.begin().await?;
    for (i, id) in b.ids.iter().enumerate() {
        sqlx::query("UPDATE ticket_rules SET position = $2 WHERE id = $1").bind(id).bind(i as i32).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    auth::audit(&st.db, Some(u.id), "ticket_rule.order", None, json!({ "ids": b.ids })).await;
    Ok(Json(json!({ "ok": true })))
}

/// `POST /ticket-rules/dry-run`: which of the last 200 tickets the rule (as being edited) would
/// match now.
pub async fn dry_run_rule(State(st): State<Arc<AppState>>, u: User, Json(mut b): Json<RuleIn>) -> ApiResult<Json<Value>> {
    u.desk_manage()?;
    let rule = b.check()?;
    let matched = ticket_rules::dry_run(&st, &rule, &u).await.map_err(ApiError::Internal)?;
    Ok(Json(json!({ "checked": 200, "matched": matched })))
}

#[derive(Serialize, sqlx::FromRow)]
pub struct RunOut {
    id: i64,
    ticket_id: Option<Uuid>,
    ticket_number: Option<i64>,
    trigger: String,
    at: DateTime<Utc>,
    ok: bool,
    did: Vec<String>,
    error: Option<String>,
}

/// The rule's last 100 runs.
pub async fn rule_runs(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<RunOut>>> {
    u.desk_manage()?;
    Ok(Json(
        sqlx::query_as(
            "SELECT r.id, r.ticket_id, t.number AS ticket_number, r.trigger, r.at, r.ok, r.did, r.error
               FROM ticket_rule_runs r LEFT JOIN tickets t ON t.id = r.ticket_id
              WHERE r.rule_id = $1 AND (r.ticket_id IS NULL OR (($2::uuid[] IS NULL OR t.client_id = ANY($2)) AND NOT (t.board_id = ANY($3))))
              ORDER BY r.at DESC, r.id DESC LIMIT 100",
        )
        .bind(id)
        .bind(u.scope())
        .bind(u.hidden_boards())
        .fetch_all(&st.db)
        .await?,
    ))
}

/// What the editor offers: triggers, time kinds, fields and their operators, change fields.
pub async fn rule_options(u: User) -> ApiResult<Json<Value>> {
    u.desk_manage()?;
    let fields: Vec<Value> = ticket_rules::FIELDS.iter().map(|(f, ops)| json!({ "field": f, "ops": ops })).collect();
    Ok(Json(json!({
        "triggers": ticket_rules::TRIGGERS, "time_kinds": ticket_rules::TIME_KINDS, "fields": fields,
        "change_fields": ticket_rules::CHANGE_FIELDS,
    })))
}

// ---------------------------------------------------------------------------
// Transitions and approval holds
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct BoardQuery {
    board_id: Option<Uuid>,
}

/// `GET /board-transitions`: every board's allowed moves and approval holds (or one board's).
pub async fn list_transitions(State(st): State<Arc<AppState>>, u: User, Query(q): Query<BoardQuery>) -> ApiResult<Json<Value>> {
    u.require(auth::Role::Technician)?;
    let rows: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as(
        "SELECT board_id, from_status_id, to_status_id FROM board_transitions WHERE $1::uuid IS NULL OR board_id = $1 ORDER BY 1, 2, 3",
    )
    .bind(q.board_id)
    .fetch_all(&st.db)
    .await?;
    let holds: Vec<Uuid> = sqlx::query_scalar(
        "SELECT h.status_id FROM status_approval_holds h JOIN board_statuses s ON s.id = h.status_id WHERE $1::uuid IS NULL OR s.board_id = $1",
    )
    .bind(q.board_id)
    .fetch_all(&st.db)
    .await?;
    let list: Vec<Value> = rows.iter().map(|(b, f, t)| json!({ "board_id": b, "from_status_id": f, "to_status_id": t })).collect();
    Ok(Json(json!({ "transitions": list, "approval_holds": holds })))
}

#[derive(Deserialize)]
pub struct Move {
    from_status_id: Uuid,
    to_status_id: Uuid,
}

#[derive(Deserialize)]
pub struct TransitionsIn {
    /// The whole list for the board; empty allows any move.
    #[serde(default)]
    transitions: Vec<Move>,
    /// Statuses a ticket can't leave while it waits for approval.
    #[serde(default)]
    approval_holds: Vec<Uuid>,
}

/// `PUT /boards/{id}/transitions`: replaces the board's moves and holds.
pub async fn put_transitions(State(st): State<Arc<AppState>>, u: User, Path(board): Path<Uuid>, Json(b): Json<TransitionsIn>) -> ApiResult<Json<Value>> {
    u.desk_manage()?;
    let statuses: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM board_statuses WHERE board_id = $1").bind(board).fetch_all(&st.db).await?;
    if statuses.is_empty() {
        return Err(ApiError::NotFound("board"));
    }
    for m in &b.transitions {
        if !statuses.contains(&m.from_status_id) || !statuses.contains(&m.to_status_id) {
            return Err(ApiError::BadRequest("every status must be on the board".into()));
        }
        if m.from_status_id == m.to_status_id {
            return Err(ApiError::BadRequest("a move goes to another status".into()));
        }
    }
    if b.approval_holds.iter().any(|h| !statuses.contains(h)) {
        return Err(ApiError::BadRequest("every status must be on the board".into()));
    }
    let mut tx = st.db.begin().await?;
    sqlx::query("DELETE FROM board_transitions WHERE board_id = $1").bind(board).execute(&mut *tx).await?;
    for m in &b.transitions {
        sqlx::query("INSERT INTO board_transitions (board_id, from_status_id, to_status_id) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
            .bind(board)
            .bind(m.from_status_id)
            .bind(m.to_status_id)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("DELETE FROM status_approval_holds WHERE status_id = ANY($1)").bind(&statuses).execute(&mut *tx).await?;
    for h in &b.approval_holds {
        sqlx::query("INSERT INTO status_approval_holds (status_id) VALUES ($1) ON CONFLICT DO NOTHING").bind(h).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    auth::audit(
        &st.db,
        Some(u.id),
        "board.transitions",
        Some(("board", board)),
        json!({ "transitions": b.transitions.len(), "approval_holds": b.approval_holds.len() }),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}
