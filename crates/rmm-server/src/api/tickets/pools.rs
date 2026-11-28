//! Assignment pools (desk.manage to change; any technician may read them for pickers) and the
//! signed-in person's "away" mark. The selection is [`crate::ticket_pools`].

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::auth::{self, Role, User};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::ticket_pools::METHODS;

#[derive(Serialize, sqlx::FromRow)]
pub struct PoolOut {
    id: Uuid,
    name: String,
    team_id: Option<Uuid>,
    team_name: Option<String>,
    method: String,
    schedule_id: Option<Uuid>,
    skip_away: bool,
    max_open: Option<i32>,
    /// Boards whose new unassigned tickets it fills.
    board_ids: Vec<Uuid>,
    /// Team members, with their open tickets and whether they're away: `[{id, name, open, away_until}]`.
    members: Value,
    last_user_id: Option<Uuid>,
}

const POOL_SELECT: &str = "SELECT p.id, p.name, p.team_id, tm.name AS team_name, p.method, p.schedule_id, p.skip_away, p.max_open,
       ARRAY(SELECT b.id FROM boards b WHERE b.default_pool_id = p.id ORDER BY b.position, b.name) AS board_ids,
       coalesce((SELECT jsonb_agg(jsonb_build_object('id', u.id, 'name', u.name, 'away_until',
                        CASE WHEN u.away_until > now() THEN u.away_until END,
                        'open', (SELECT count(*) FROM tickets t JOIN board_statuses s ON s.id = t.status_id
                                  WHERE t.assignee_id = u.id AND t.merged_into IS NULL AND s.category NOT IN ('resolved', 'closed')))
                        ORDER BY lower(u.name))
                   FROM team_members m JOIN users u ON u.id = m.user_id
                  WHERE m.team_id = p.team_id AND NOT u.disabled AND u.role IN ('technician', 'admin')), '[]') AS members,
       p.last_user_id
  FROM assignment_pools p LEFT JOIN teams tm ON tm.id = p.team_id";

pub async fn list_pools(State(st): State<Arc<AppState>>, u: User) -> ApiResult<Json<Vec<PoolOut>>> {
    u.require(Role::Technician)?;
    Ok(Json(sqlx::query_as(sqlx::AssertSqlSafe(format!("{POOL_SELECT} ORDER BY lower(p.name)"))).fetch_all(&st.db).await?))
}

#[derive(Deserialize)]
pub struct PoolIn {
    name: String,
    team_id: Option<Uuid>,
    #[serde(default = "round_robin")]
    method: String,
    schedule_id: Option<Uuid>,
    #[serde(default = "yes")]
    skip_away: bool,
    max_open: Option<i32>,
    /// Boards that use it as their default.
    #[serde(default)]
    board_ids: Vec<Uuid>,
}

fn round_robin() -> String {
    "round_robin".into()
}

fn yes() -> bool {
    true
}

impl PoolIn {
    fn check(&mut self) -> ApiResult<()> {
        self.name = self.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if self.name.is_empty() || self.name.chars().count() > 80 {
            return Err(ApiError::Field("name", "a name of 1-80 characters".into()));
        }
        if !METHODS.contains(&self.method.as_str()) {
            return Err(ApiError::Field("method", "round_robin, least_open or on_call".into()));
        }
        if self.method == "on_call" && self.schedule_id.is_none() {
            return Err(ApiError::Field("schedule_id", "choose the on-call schedule".into()));
        }
        if self.max_open.is_some_and(|m| !(1..=10_000).contains(&m)) {
            return Err(ApiError::Field("max_open", "a cap of 1-10,000 open tickets".into()));
        }
        Ok(())
    }
}

async fn fetch_pool(st: &AppState, id: Uuid) -> ApiResult<PoolOut> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{POOL_SELECT} WHERE p.id = $1")))
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or(ApiError::NotFound("assignment pool"))
}

async fn save_pool(st: &AppState, id: Uuid, b: &PoolIn, create: bool) -> ApiResult<()> {
    let mut tx = st.db.begin().await?;
    let sql = if create {
        "INSERT INTO assignment_pools (id, name, team_id, method, schedule_id, skip_away, max_open) VALUES ($1, $2, $3, $4, $5, $6, $7)"
    } else {
        "UPDATE assignment_pools SET name = $2, team_id = $3, method = $4, schedule_id = $5, skip_away = $6, max_open = $7, updated_at = now()
          WHERE id = $1"
    };
    let res = sqlx::query(sql)
        .bind(id)
        .bind(&b.name)
        .bind(b.team_id)
        .bind(&b.method)
        .bind(b.schedule_id.filter(|_| b.method == "on_call"))
        .bind(b.skip_away)
        .bind(b.max_open)
        .execute(&mut *tx)
        .await
        .map_err(|e| match e {
            sqlx::Error::Database(d) if d.is_unique_violation() => ApiError::Field("name", "there's already a pool with that name".into()),
            sqlx::Error::Database(d) if d.is_foreign_key_violation() => ApiError::BadRequest("unknown team or schedule".into()),
            e => e.into(),
        })?;
    if res.rows_affected() == 0 {
        return Err(ApiError::NotFound("assignment pool"));
    }
    sqlx::query("UPDATE boards SET default_pool_id = NULL WHERE default_pool_id = $1 AND NOT id = ANY($2)").bind(id).bind(&b.board_ids).execute(&mut *tx).await?;
    sqlx::query("UPDATE boards SET default_pool_id = $1 WHERE id = ANY($2)").bind(id).bind(&b.board_ids).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn create_pool(State(st): State<Arc<AppState>>, u: User, Json(mut b): Json<PoolIn>) -> ApiResult<Json<PoolOut>> {
    u.desk_manage()?;
    b.check()?;
    let id = Uuid::new_v4();
    save_pool(&st, id, &b, true).await?;
    auth::audit(&st.db, Some(u.id), "assignment_pool.create", Some(("assignment_pool", id)), json!({ "name": b.name, "method": b.method })).await;
    Ok(Json(fetch_pool(&st, id).await?))
}

pub async fn update_pool(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(mut b): Json<PoolIn>) -> ApiResult<Json<PoolOut>> {
    u.desk_manage()?;
    b.check()?;
    save_pool(&st, id, &b, false).await?;
    auth::audit(&st.db, Some(u.id), "assignment_pool.update", Some(("assignment_pool", id)), json!({ "name": b.name, "method": b.method })).await;
    Ok(Json(fetch_pool(&st, id).await?))
}

pub async fn remove_pool(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    u.desk_manage()?;
    let name: Option<String> = sqlx::query_scalar("DELETE FROM assignment_pools WHERE id = $1 RETURNING name").bind(id).fetch_optional(&st.db).await?;
    let name = name.ok_or(ApiError::NotFound("assignment pool"))?;
    auth::audit(&st.db, Some(u.id), "assignment_pool.delete", Some(("assignment_pool", id)), json!({ "name": name })).await;
    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Away
// ---------------------------------------------------------------------------

pub async fn get_away(State(st): State<Arc<AppState>>, u: User) -> ApiResult<Json<Value>> {
    let until: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT CASE WHEN away_until > now() THEN away_until END FROM users WHERE id = $1").bind(u.id).fetch_one(&st.db).await?;
    Ok(Json(json!({ "away_until": until })))
}

#[derive(Deserialize)]
pub struct AwayIn {
    /// Away until then; null: back.
    away_until: Option<DateTime<Utc>>,
}

/// `PUT /account/away`: pools skip you until then.
pub async fn put_away(State(st): State<Arc<AppState>>, u: User, Json(b): Json<AwayIn>) -> ApiResult<Json<Value>> {
    if let Some(t) = b.away_until
        && (t <= Utc::now() || t > Utc::now() + chrono::Duration::days(366))
    {
        return Err(ApiError::Field("away_until", "a time within the next year".into()));
    }
    sqlx::query("UPDATE users SET away_until = $2 WHERE id = $1").bind(u.id).bind(b.away_until).execute(&st.db).await?;
    auth::audit(&st.db, Some(u.id), "account.away", Some(("user", u.id)), json!({ "away_until": b.away_until })).await;
    Ok(Json(json!({ "away_until": b.away_until })))
}
