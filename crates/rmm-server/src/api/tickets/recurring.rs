//! Recurring tickets: technicians manage them for the clients they see. The sweeper is
//! [`crate::ticket_recurring`].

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
use crate::state::AppState;

#[derive(Serialize, sqlx::FromRow)]
pub struct ScheduleOut {
    id: Uuid,
    name: String,
    enabled: bool,
    template_id: Option<Uuid>,
    template_name: Option<String>,
    subject: String,
    body: String,
    client_id: Uuid,
    client_name: String,
    site_id: Option<Uuid>,
    contact_id: Option<Uuid>,
    contact_name: Option<String>,
    board_id: Option<Uuid>,
    board_name: Option<String>,
    type_id: Option<Uuid>,
    category_id: Option<Uuid>,
    priority: Option<i16>,
    assignee_id: Option<Uuid>,
    assignee_name: Option<String>,
    pool_id: Option<Uuid>,
    pool_name: Option<String>,
    team_id: Option<Uuid>,
    cron: String,
    timezone: String,
    lead_minutes: i32,
    next_run_at: Option<DateTime<Utc>>,
    last_run_at: Option<DateTime<Utc>>,
    last_ticket_id: Option<Uuid>,
    last_ticket_number: Option<i64>,
    from_ticket_id: Option<Uuid>,
    created_by_name: Option<String>,
    updated_at: DateTime<Utc>,
}

const SELECT: &str = "SELECT s.id, s.name, s.enabled, s.template_id, tp.name AS template_name, s.subject, s.body, s.client_id, c.name AS client_name,
       s.site_id, s.contact_id, co.name AS contact_name, s.board_id, b.name AS board_name, s.type_id, s.category_id, s.priority,
       s.assignee_id, ua.name AS assignee_name, s.pool_id, p.name AS pool_name, s.team_id, s.cron, s.timezone, s.lead_minutes,
       s.next_run_at, s.last_run_at, s.last_ticket_id, lt.number AS last_ticket_number, s.from_ticket_id, uc.name AS created_by_name,
       s.updated_at
  FROM ticket_schedules s JOIN clients c ON c.id = s.client_id LEFT JOIN ticket_templates tp ON tp.id = s.template_id
  LEFT JOIN contacts co ON co.id = s.contact_id LEFT JOIN boards b ON b.id = s.board_id LEFT JOIN users ua ON ua.id = s.assignee_id
  LEFT JOIN assignment_pools p ON p.id = s.pool_id LEFT JOIN tickets lt ON lt.id = s.last_ticket_id LEFT JOIN users uc ON uc.id = s.created_by";

pub async fn list_schedules(State(st): State<Arc<AppState>>, u: User) -> ApiResult<Json<Vec<ScheduleOut>>> {
    u.require(Role::Technician)?;
    Ok(Json(
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{SELECT} WHERE ($1::uuid[] IS NULL OR s.client_id = ANY($1)) AND (s.board_id IS NULL OR NOT (s.board_id = ANY($2)))
              ORDER BY s.enabled DESC, s.next_run_at NULLS LAST, lower(s.name)"
        )))
        .bind(u.scope())
        .bind(u.hidden_boards())
        .fetch_all(&st.db)
        .await?,
    ))
}

async fn fetch(st: &AppState, u: &User, id: Uuid) -> ApiResult<ScheduleOut> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE s.id = $1 AND ($2::uuid[] IS NULL OR s.client_id = ANY($2)) AND (s.board_id IS NULL OR NOT (s.board_id = ANY($3)))"
    )))
        .bind(id)
        .bind(u.scope())
        .bind(u.hidden_boards())
        .fetch_optional(&st.db)
        .await?
        .ok_or(ApiError::NotFound("recurring ticket"))
}

pub async fn get_schedule(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<ScheduleOut>> {
    u.require(Role::Technician)?;
    Ok(Json(fetch(&st, &u, id).await?))
}

#[derive(Deserialize)]
pub struct ScheduleIn {
    name: String,
    #[serde(default = "yes")]
    enabled: bool,
    template_id: Option<Uuid>,
    #[serde(default)]
    subject: String,
    #[serde(default)]
    body: String,
    client_id: Uuid,
    site_id: Option<Uuid>,
    contact_id: Option<Uuid>,
    board_id: Option<Uuid>,
    type_id: Option<Uuid>,
    category_id: Option<Uuid>,
    priority: Option<i16>,
    assignee_id: Option<Uuid>,
    pool_id: Option<Uuid>,
    team_id: Option<Uuid>,
    cron: String,
    #[serde(default = "utc")]
    timezone: String,
    #[serde(default)]
    lead_minutes: i32,
    /// "Make recurring" from this ticket.
    from_ticket_id: Option<Uuid>,
}

fn yes() -> bool {
    true
}

fn utc() -> String {
    "UTC".into()
}

impl ScheduleIn {
    async fn check(&mut self, st: &AppState, u: &User) -> ApiResult<DateTime<Utc>> {
        if self.board_id.is_some_and(|b| !u.can_see_board(b)) {
            return Err(ApiError::NotFound("board"));
        }
        self.name = self.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if self.name.is_empty() || self.name.chars().count() > 120 {
            return Err(ApiError::Field("name", "a name of 1-120 characters".into()));
        }
        if self.subject.chars().count() > 300 {
            return Err(ApiError::Field("subject", "at most 300 characters".into()));
        }
        if self.body.chars().count() > 100_000 {
            return Err(ApiError::Field("body", "at most 100,000 characters".into()));
        }
        if self.subject.trim().is_empty() && self.template_id.is_none() {
            return Err(ApiError::Field("subject", "write a subject or choose a template".into()));
        }
        if self.priority.is_some_and(|p| !(1..=4).contains(&p)) {
            return Err(ApiError::Field("priority", "priority must be 1-4".into()));
        }
        if !(0..=43_200).contains(&self.lead_minutes) {
            return Err(ApiError::Field("lead_minutes", "open it up to 30 days early".into()));
        }
        crate::api::access::client(u, self.client_id)?;
        let next = crate::ticket_recurring::next_occurrence(&self.cron, &self.timezone, self.lead_minutes, Utc::now(), Utc::now())
            .map_err(|e| ApiError::Field("cron", e))?;
        let mut db = st.db.acquire().await?;
        let ok: (bool, bool, bool) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM clients WHERE id = $1),
                    $2::uuid IS NULL OR EXISTS (SELECT 1 FROM sites WHERE id = $2 AND client_id = $1),
                    $3::uuid IS NULL OR EXISTS (SELECT 1 FROM contacts WHERE id = $3 AND client_id = $1)",
        )
        .bind(self.client_id)
        .bind(self.site_id)
        .bind(self.contact_id)
        .fetch_one(&mut *db)
        .await?;
        if !ok.0 {
            return Err(ApiError::NotFound("client"));
        }
        if !ok.1 || !ok.2 {
            return Err(ApiError::BadRequest("the site and contact must belong to the client".into()));
        }
        if let Some(a) = self.assignee_id {
            let can: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM users u WHERE u.id = $1 AND NOT u.disabled AND u.role IN ('technician', 'admin')
                                   AND (u.role = 'admin' OR u.all_clients OR EXISTS (SELECT 1 FROM user_clients uc WHERE uc.user_id = u.id AND uc.client_id = $2)))",
            )
            .bind(a)
            .bind(self.client_id)
            .fetch_one(&mut *db)
            .await?;
            if !can {
                return Err(ApiError::Field("assignee_id", "assign to an active technician who can see this client".into()));
            }
        }
        if let Some(t) = self.from_ticket_id {
            visible(st, u, t).await?;
        }
        Ok(next)
    }
}

async fn save(st: &AppState, u: &User, id: Uuid, b: &ScheduleIn, next: DateTime<Utc>, create: bool) -> ApiResult<()> {
    let sql = if create {
        "INSERT INTO ticket_schedules (id, name, enabled, template_id, subject, body, client_id, site_id, contact_id, board_id, type_id, category_id,
                                       priority, assignee_id, pool_id, team_id, cron, timezone, lead_minutes, next_run_at, from_ticket_id, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $21, $22)"
    } else {
        "UPDATE ticket_schedules SET name = $2, enabled = $3, template_id = $4, subject = $5, body = $6, client_id = $7, site_id = $8,
                contact_id = $9, board_id = $10, type_id = $11, category_id = $12, priority = $13, assignee_id = $14, pool_id = $15,
                team_id = $16, cron = $17, timezone = $18, lead_minutes = $19, next_run_at = $20, updated_at = now()
          WHERE id = $1 AND ($21::uuid[] IS NULL OR client_id = ANY($21))"
    };
    let q = sqlx::query(sql)
        .bind(id)
        .bind(&b.name)
        .bind(b.enabled)
        .bind(b.template_id)
        .bind(b.subject.trim())
        .bind(b.body.trim())
        .bind(b.client_id)
        .bind(b.site_id)
        .bind(b.contact_id)
        .bind(b.board_id)
        .bind(b.type_id)
        .bind(b.category_id)
        .bind(b.priority)
        .bind(b.assignee_id)
        .bind(b.pool_id)
        .bind(b.team_id)
        .bind(b.cron.trim())
        .bind(b.timezone.trim())
        .bind(b.lead_minutes)
        .bind(next);
    let q = if create { q.bind(b.from_ticket_id).bind(u.id) } else { q.bind(u.scope()) };
    let n = q
        .execute(&st.db)
        .await
        .map_err(|e| match e {
            sqlx::Error::Database(d) if d.is_foreign_key_violation() => ApiError::BadRequest("unknown template, board, type, category, pool or team".into()),
            e => e.into(),
        })?
        .rows_affected();
    if n == 0 {
        return Err(ApiError::NotFound("recurring ticket"));
    }
    Ok(())
}

pub async fn create_schedule(State(st): State<Arc<AppState>>, u: User, Json(mut b): Json<ScheduleIn>) -> ApiResult<Json<ScheduleOut>> {
    u.require(Role::Technician)?;
    let next = b.check(&st, &u).await?;
    let id = Uuid::new_v4();
    save(&st, &u, id, &b, next, true).await?;
    auth::audit(&st.db, Some(u.id), "ticket_schedule.create", Some(("ticket_schedule", id)), json!({ "name": b.name, "cron": b.cron })).await;
    Ok(Json(fetch(&st, &u, id).await?))
}

pub async fn update_schedule(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(mut b): Json<ScheduleIn>) -> ApiResult<Json<ScheduleOut>> {
    u.require(Role::Technician)?;
    fetch(&st, &u, id).await?;
    let next = b.check(&st, &u).await?;
    save(&st, &u, id, &b, next, false).await?;
    auth::audit(&st.db, Some(u.id), "ticket_schedule.update", Some(("ticket_schedule", id)), json!({ "name": b.name, "cron": b.cron, "enabled": b.enabled }))
        .await;
    Ok(Json(fetch(&st, &u, id).await?))
}

pub async fn remove_schedule(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    let s = fetch(&st, &u, id).await?;
    sqlx::query("DELETE FROM ticket_schedules WHERE id = $1").bind(id).execute(&st.db).await?;
    auth::audit(&st.db, Some(u.id), "ticket_schedule.delete", Some(("ticket_schedule", id)), json!({ "name": s.name })).await;
    Ok(Json(json!({ "ok": true })))
}

/// `POST /ticket-schedules/{id}/run`: opens its ticket now (the schedule keeps its next time).
pub async fn run_schedule(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    let s = fetch(&st, &u, id).await?;
    let (ticket, number) = crate::ticket_recurring::open(&st, id, false).await?.ok_or_else(|| ApiError::Conflict("it's opening a ticket right now".into()))?;
    auth::audit(&st.db, Some(u.id), "ticket_schedule.run", Some(("ticket_schedule", id)), json!({ "name": s.name, "number": number })).await;
    Ok(Json(json!({ "id": ticket, "number": number })))
}
