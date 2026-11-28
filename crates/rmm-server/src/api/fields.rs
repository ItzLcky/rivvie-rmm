//! Custom fields: admin-defined fields on agents, clients, sites and tickets, and their values
//! (migrations 0029 and 0057, docs/design/fields.md; script output → field is in `crate::fields`).
//!
//! Ticket fields are scoped by board and ticket type, can be required when a ticket is opened or
//! before it is resolved, and can be shown to (and edited by) the client in the portal. Their
//! values are read and written with the ticket (`GET/PUT /tickets/{id}/fields`, and on create).
//!
//! Definitions are admin-only. A definition limited to one client is invisible to people who
//! can't see that client, and applies only to that client's agents and sites. Values follow the
//! entity's own scoping: whoever can see the agent, client or site sees its values, and a
//! technician edits them.

use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::AssertSqlSafe;
use uuid::Uuid;

use crate::auth::{self, Role, User};
use crate::error::{ApiError, ApiResult};
use crate::fields::{KINDS, coerce, valid_name};
use crate::state::AppState;

/// Definitions per entity kind: a sanity limit, not a design one.
const MAX_FIELDS: i64 = 100;
const MAX_OPTIONS: usize = 50;

fn bad(msg: impl Into<String>) -> ApiError {
    ApiError::BadRequest(msg.into())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Entity {
    Agent,
    Client,
    Site,
    Ticket,
}

impl Entity {
    fn parse(s: &str) -> ApiResult<Entity> {
        match s {
            "agent" => Ok(Entity::Agent),
            "client" => Ok(Entity::Client),
            "site" => Ok(Entity::Site),
            "ticket" => Ok(Entity::Ticket),
            _ => Err(bad("entity must be agent, client, site or ticket")),
        }
    }
    fn as_str(self) -> &'static str {
        match self {
            Entity::Agent => "agent",
            Entity::Client => "client",
            Entity::Site => "site",
            Entity::Ticket => "ticket",
        }
    }
    /// The `custom_field_values` column holding this entity's id.
    fn column(self) -> &'static str {
        match self {
            Entity::Agent => "agent_id",
            Entity::Client => "client_id",
            Entity::Site => "site_id",
            Entity::Ticket => "ticket_id",
        }
    }
    /// The entity's client, if it exists and `u` may see it.
    async fn client_of(self, st: &AppState, u: &User, id: Uuid) -> ApiResult<Uuid> {
        match self {
            Entity::Agent => super::access::agent(st, u, id).await,
            Entity::Site => super::access::site(st, u, id).await,
            Entity::Client => super::access::client(u, id).map(|()| id),
            // Ticket values go through `ticket_values` / `set_ticket_values`; a triage ticket has no client.
            Entity::Ticket => super::tickets::visible(st, u, id).await.map(Option::unwrap_or_default),
        }
    }
}

// ---------------------------------------------------------------------------
// Definitions
// ---------------------------------------------------------------------------

#[derive(Serialize, sqlx::FromRow)]
pub struct FieldDef {
    id: Uuid,
    entity: String,
    name: String,
    label: String,
    description: String,
    kind: String,
    options: Vec<String>,
    client_id: Option<Uuid>,
    client_name: Option<String>,
    script_writable: bool,
    position: i32,
    /// Entities with a value for it.
    in_use: i64,
    /// Tickets only: the boards and types it applies to (empty: all).
    board_ids: Vec<Uuid>,
    type_ids: Vec<Uuid>,
    /// Tickets only: never, create or resolve.
    required_on: String,
    portal_visible: bool,
    portal_editable: bool,
}

const DEF_SELECT: &str = "SELECT f.id, f.entity, f.name, f.label, f.description, f.kind, f.options, f.client_id, c.name AS client_name,
       f.script_writable, f.position,
       (SELECT count(*) FROM custom_field_values v WHERE v.field_id = f.id) AS in_use,
       f.board_ids, f.type_ids, f.required_on, f.portal_visible, f.portal_editable
  FROM custom_fields f LEFT JOIN clients c ON c.id = f.client_id";

#[derive(Deserialize)]
pub struct DefQuery {
    entity: Option<String>,
}

pub async fn list_defs(State(st): State<Arc<AppState>>, u: User, Query(q): Query<DefQuery>) -> ApiResult<Json<Vec<FieldDef>>> {
    let entity = q.entity.as_deref().filter(|e| !e.is_empty()).map(Entity::parse).transpose()?.map(Entity::as_str);
    Ok(Json(
        sqlx::query_as(AssertSqlSafe(format!(
            "{DEF_SELECT} WHERE ($1::text IS NULL OR f.entity = $1) AND ($2::uuid[] IS NULL OR f.client_id IS NULL OR f.client_id = ANY($2))
              ORDER BY f.entity, f.position, lower(f.label)"
        )))
        .bind(entity)
        .bind(u.scope())
        .fetch_all(&st.db)
        .await?,
    ))
}

async fn get_def(st: &AppState, u: &User, id: Uuid) -> ApiResult<FieldDef> {
    sqlx::query_as(AssertSqlSafe(format!("{DEF_SELECT} WHERE f.id = $1 AND ($2::uuid[] IS NULL OR f.client_id IS NULL OR f.client_id = ANY($2))")))
        .bind(id)
        .bind(u.scope())
        .fetch_optional(&st.db)
        .await?
        .ok_or(ApiError::NotFound("custom field"))
}

fn clean_label(label: &str) -> ApiResult<String> {
    let label = label.trim();
    if label.is_empty() || label.chars().count() > 80 || label.chars().any(char::is_control) {
        return Err(bad("a label is 1-80 characters"));
    }
    Ok(label.to_string())
}

fn clean_description(d: &str) -> ApiResult<String> {
    let d = d.trim();
    if d.chars().count() > 500 {
        return Err(bad("a description is at most 500 characters"));
    }
    Ok(d.to_string())
}

fn clean_options(kind: &str, options: &[String]) -> ApiResult<Vec<String>> {
    if kind != "select" {
        if !options.is_empty() {
            return Err(bad("only select fields have options"));
        }
        return Ok(vec![]);
    }
    let mut out: Vec<String> = Vec::new();
    for o in options {
        let o = o.trim();
        if o.is_empty() || o.chars().count() > 80 || o.chars().any(char::is_control) {
            return Err(bad("each option is 1-80 characters"));
        }
        if out.iter().any(|x| x.eq_ignore_ascii_case(o)) {
            return Err(bad(format!("the option {o} is listed twice")));
        }
        out.push(o.to_string());
    }
    if out.is_empty() || out.len() > MAX_OPTIONS {
        return Err(bad(format!("a select field has 1-{MAX_OPTIONS} options")));
    }
    Ok(out)
}

#[derive(Deserialize)]
pub struct NewDef {
    entity: String,
    name: String,
    label: String,
    #[serde(default)]
    description: String,
    kind: String,
    #[serde(default)]
    options: Vec<String>,
    client_id: Option<Uuid>,
    #[serde(default)]
    script_writable: bool,
    #[serde(default)]
    position: i32,
    #[serde(default)]
    board_ids: Vec<Uuid>,
    #[serde(default)]
    type_ids: Vec<Uuid>,
    required_on: Option<String>,
    #[serde(default)]
    portal_visible: bool,
    #[serde(default)]
    portal_editable: bool,
}

/// A ticket field's scope and rules, checked: the boards and types exist, `required_on` is
/// known, and an editable field is also visible. Other entities can't have any of it.
struct TicketScope {
    board_ids: Vec<Uuid>,
    type_ids: Vec<Uuid>,
    required_on: String,
    portal_visible: bool,
    portal_editable: bool,
}

async fn ticket_scope(db: &sqlx::PgPool, entity: Entity, s: TicketScope) -> ApiResult<TicketScope> {
    if entity != Entity::Ticket {
        if !s.board_ids.is_empty() || !s.type_ids.is_empty() || s.required_on != "never" || s.portal_visible || s.portal_editable {
            return Err(bad("boards, types, required and portal settings are for ticket fields"));
        }
        return Ok(s);
    }
    if !matches!(s.required_on.as_str(), "never" | "create" | "resolve") {
        return Err(bad("required_on must be never, create or resolve"));
    }
    if s.portal_editable && !s.portal_visible {
        return Err(bad("a field the client can edit must be visible to them"));
    }
    let dedup = |v: Vec<Uuid>| {
        let mut out: Vec<Uuid> = vec![];
        for x in v {
            if !out.contains(&x) {
                out.push(x);
            }
        }
        out
    };
    let (board_ids, type_ids) = (dedup(s.board_ids), dedup(s.type_ids));
    if board_ids.len() > 50 || type_ids.len() > 50 {
        return Err(bad("at most 50 boards and 50 types"));
    }
    let (boards, types): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM boards WHERE id = ANY($1)), (SELECT count(*) FROM ticket_types WHERE id = ANY($2))",
    )
    .bind(&board_ids)
    .bind(&type_ids)
    .fetch_one(db)
    .await?;
    if boards as usize != board_ids.len() {
        return Err(ApiError::NotFound("board"));
    }
    if types as usize != type_ids.len() {
        return Err(ApiError::NotFound("ticket type"));
    }
    Ok(TicketScope { board_ids, type_ids, ..s })
}

pub async fn create_def(State(st): State<Arc<AppState>>, u: User, Json(b): Json<NewDef>) -> ApiResult<Json<FieldDef>> {
    u.require(Role::Admin)?;
    let entity = Entity::parse(&b.entity)?;
    let name = b.name.trim().to_string();
    if !valid_name(&name) {
        return Err(bad("a name is lowercase letters, digits and underscores, starting with a letter (at most 40)"));
    }
    if !KINDS.contains(&b.kind.as_str()) {
        return Err(bad(format!("type must be one of {}", KINDS.join(", "))));
    }
    let options = clean_options(&b.kind, &b.options)?;
    if b.client_id.is_some() && entity == Entity::Client {
        return Err(bad("a client field can't be limited to a client"));
    }
    if b.client_id.is_some() && entity == Entity::Ticket {
        return Err(bad("a ticket field can't be limited to a client; limit it to boards or types"));
    }
    let scope = ticket_scope(
        &st.db,
        entity,
        TicketScope {
            board_ids: b.board_ids.clone(),
            type_ids: b.type_ids.clone(),
            required_on: b.required_on.clone().unwrap_or_else(|| "never".into()),
            portal_visible: b.portal_visible,
            portal_editable: b.portal_editable,
        },
    )
    .await?;
    if b.script_writable && entity != Entity::Agent {
        return Err(bad("only agent fields can be set by scripts"));
    }
    if let Some(c) = b.client_id {
        super::access::client(&u, c)?;
        let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM clients WHERE id = $1)").bind(c).fetch_one(&st.db).await?;
        if !exists {
            return Err(ApiError::NotFound("client"));
        }
    }
    let have: i64 = sqlx::query_scalar("SELECT count(*) FROM custom_fields WHERE entity = $1").bind(entity.as_str()).fetch_one(&st.db).await?;
    if have >= MAX_FIELDS {
        return Err(bad(format!("at most {MAX_FIELDS} fields per kind of entity")));
    }
    let label = clean_label(&b.label)?;
    let description = clean_description(&b.description)?;
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO custom_fields (id, entity, name, label, description, kind, options, client_id, script_writable, position, created_by,
                                    board_ids, type_ids, required_on, portal_visible, portal_editable)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
    )
    .bind(id)
    .bind(entity.as_str())
    .bind(&name)
    .bind(&label)
    .bind(&description)
    .bind(&b.kind)
    .bind(&options)
    .bind(b.client_id)
    .bind(b.script_writable)
    .bind(b.position.clamp(-1000, 1000))
    .bind(u.id)
    .bind(&scope.board_ids)
    .bind(&scope.type_ids)
    .bind(&scope.required_on)
    .bind(scope.portal_visible)
    .bind(scope.portal_editable)
    .execute(&st.db)
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(d) if d.is_unique_violation() => ApiError::Conflict(format!("a {} field named {name} already exists", entity.as_str())),
        e => e.into(),
    })?;
    auth::audit(
        &st.db,
        Some(u.id),
        "custom_field.create",
        Some(("custom_field", id)),
        json!({ "entity": entity.as_str(), "name": name, "kind": b.kind, "client_id": b.client_id, "script_writable": b.script_writable,
                "board_ids": scope.board_ids, "type_ids": scope.type_ids, "required_on": scope.required_on,
                "portal_visible": scope.portal_visible, "portal_editable": scope.portal_editable }),
    )
    .await;
    Ok(Json(get_def(&st, &u, id).await?))
}

#[derive(Deserialize)]
pub struct EditDef {
    label: Option<String>,
    description: Option<String>,
    options: Option<Vec<String>>,
    script_writable: Option<bool>,
    position: Option<i32>,
    board_ids: Option<Vec<Uuid>>,
    type_ids: Option<Vec<Uuid>>,
    required_on: Option<String>,
    portal_visible: Option<bool>,
    portal_editable: Option<bool>,
}

/// What can change after creation. The name, type, entity and client are fixed: values are
/// stored by type, and scripts and integrations address the field by name.
pub async fn update_def(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<EditDef>) -> ApiResult<Json<FieldDef>> {
    u.require(Role::Admin)?;
    let cur = get_def(&st, &u, id).await?;
    let label = b.label.as_deref().map(clean_label).transpose()?;
    let description = b.description.as_deref().map(clean_description).transpose()?;
    let options = b.options.as_deref().map(|o| clean_options(&cur.kind, o)).transpose()?;
    if b.script_writable == Some(true) && cur.entity != "agent" {
        return Err(bad("only agent fields can be set by scripts"));
    }
    let scope = ticket_scope(
        &st.db,
        Entity::parse(&cur.entity)?,
        TicketScope {
            board_ids: b.board_ids.clone().unwrap_or(cur.board_ids),
            type_ids: b.type_ids.clone().unwrap_or(cur.type_ids),
            required_on: b.required_on.clone().unwrap_or(cur.required_on),
            portal_visible: b.portal_visible.unwrap_or(cur.portal_visible),
            portal_editable: b.portal_editable.unwrap_or(cur.portal_editable),
        },
    )
    .await?;
    sqlx::query(
        "UPDATE custom_fields SET label = coalesce($2, label), description = coalesce($3, description), options = coalesce($4, options),
                script_writable = coalesce($5, script_writable), position = coalesce($6, position),
                board_ids = $7, type_ids = $8, required_on = $9, portal_visible = $10, portal_editable = $11 WHERE id = $1",
    )
    .bind(id)
    .bind(&label)
    .bind(&description)
    .bind(&options)
    .bind(b.script_writable)
    .bind(b.position.map(|p| p.clamp(-1000, 1000)))
    .bind(&scope.board_ids)
    .bind(&scope.type_ids)
    .bind(&scope.required_on)
    .bind(scope.portal_visible)
    .bind(scope.portal_editable)
    .execute(&st.db)
    .await?;
    auth::audit(
        &st.db,
        Some(u.id),
        "custom_field.update",
        Some(("custom_field", id)),
        json!({ "name": cur.name, "label": label, "options": options, "script_writable": b.script_writable,
                "board_ids": b.board_ids, "type_ids": b.type_ids, "required_on": b.required_on,
                "portal_visible": b.portal_visible, "portal_editable": b.portal_editable }),
    )
    .await;
    Ok(Json(get_def(&st, &u, id).await?))
}

/// Deleting a field deletes its values too.
pub async fn delete_def(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    u.require(Role::Admin)?;
    let cur = get_def(&st, &u, id).await?;
    let used = crate::automation::named_by(&st.db, "field_id", id).await?;
    if !used.is_empty() {
        return Err(ApiError::Conflict(format!("automations start on this field ({}); change or remove them first", used.join(", "))));
    }
    sqlx::query("DELETE FROM custom_fields WHERE id = $1").bind(id).execute(&st.db).await?;
    auth::audit(&st.db, Some(u.id), "custom_field.delete", Some(("custom_field", id)), json!({ "name": cur.name, "entity": cur.entity, "values": cur.in_use })).await;
    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------

#[derive(Serialize, sqlx::FromRow)]
pub struct FieldValue {
    field_id: Uuid,
    name: String,
    label: String,
    description: String,
    kind: String,
    options: Vec<String>,
    script_writable: bool,
    client_id: Option<Uuid>,
    value: Option<Value>,
    /// user, api or script.
    source: Option<String>,
    updated_at: Option<DateTime<Utc>>,
    updated_by_name: Option<String>,
}

/// The fields that apply to the entity (global ones and those limited to its client), with its
/// value of each.
async fn load_values(st: &AppState, entity: Entity, id: Uuid, client: Uuid) -> ApiResult<Vec<FieldValue>> {
    Ok(sqlx::query_as(AssertSqlSafe(format!(
        "SELECT f.id AS field_id, f.name, f.label, f.description, f.kind, f.options, f.script_writable, f.client_id,
                v.value, v.source, v.updated_at, u.name AS updated_by_name
           FROM custom_fields f
           LEFT JOIN custom_field_values v ON v.field_id = f.id AND v.{col} = $1
           LEFT JOIN users u ON u.id = v.updated_by
          WHERE f.entity = $2 AND (f.client_id IS NULL OR f.client_id = $3)
          ORDER BY f.position, lower(f.label)",
        col = entity.column()
    )))
    .bind(id)
    .bind(entity.as_str())
    .bind(client)
    .fetch_all(&st.db)
    .await?)
}

async fn values_of(st: &AppState, u: &User, entity: Entity, id: Uuid) -> ApiResult<Json<Vec<FieldValue>>> {
    let client = entity.client_of(st, u, id).await?;
    Ok(Json(load_values(st, entity, id, client).await?))
}

pub async fn agent_values(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<FieldValue>>> {
    values_of(&st, &u, Entity::Agent, id).await
}
pub async fn client_values(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<FieldValue>>> {
    values_of(&st, &u, Entity::Client, id).await
}
pub async fn site_values(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<FieldValue>>> {
    values_of(&st, &u, Entity::Site, id).await
}

#[derive(Deserialize)]
pub struct SetValues {
    /// Field name → value; `null` (or an empty string) clears. Fields not named are left alone.
    values: Map<String, Value>,
}

async fn set_values(st: &AppState, u: &User, entity: Entity, id: Uuid, b: SetValues) -> ApiResult<Json<Vec<FieldValue>>> {
    u.require(Role::Technician)?;
    let client = entity.client_of(st, u, id).await?;
    if b.values.is_empty() || b.values.len() > MAX_FIELDS as usize {
        return Err(bad("values must name 1-100 fields"));
    }
    let current = load_values(st, entity, id, client).await?;
    let by_name: HashMap<&str, &FieldValue> = current.iter().map(|f| (f.name.as_str(), f)).collect();
    // Check every value before storing any.
    let mut changes: Vec<(&FieldValue, Option<Value>)> = Vec::new();
    for (name, input) in &b.values {
        let f = by_name.get(name.as_str()).ok_or_else(|| bad(format!("this {} has no field named {name}", entity.as_str())))?;
        let new = coerce(&f.kind, &f.options, input).map_err(|e| bad(format!("{name}: {e}")))?;
        if new != f.value {
            changes.push((f, new));
        }
    }
    if changes.is_empty() {
        return Ok(Json(current));
    }
    let source = if u.api_key.is_some() { "api" } else { "user" };
    let col = entity.column();
    let upsert = format!(
        "INSERT INTO custom_field_values (field_id, {col}, value, source, updated_by, job_id, updated_at) VALUES ($1, $2, $3, $4, $5, NULL, now())
         ON CONFLICT ({col}, field_id) WHERE {col} IS NOT NULL
         DO UPDATE SET value = $3, source = $4, updated_by = $5, job_id = NULL, updated_at = now()"
    );
    let delete = format!("DELETE FROM custom_field_values WHERE field_id = $1 AND {col} = $2");
    let mut tx = st.db.begin().await?;
    let mut audit = Map::new();
    for (f, new) in &changes {
        match new {
            Some(v) => {
                sqlx::query(AssertSqlSafe(upsert.clone())).bind(f.field_id).bind(id).bind(v).bind(source).bind(u.id).execute(&mut *tx).await?;
            }
            None => {
                sqlx::query(AssertSqlSafe(delete.clone())).bind(f.field_id).bind(id).execute(&mut *tx).await?;
            }
        }
        audit.insert(f.name.clone(), json!({ "from": f.value, "to": new }));
    }
    tx.commit().await?;
    auth::audit(&st.db, Some(u.id), &format!("{}.fields", entity.as_str()), Some((entity.as_str(), id)), Value::Object(audit)).await;
    if entity == Entity::Agent {
        for (f, new) in changes {
            let change = crate::automation::FieldChange {
                field_id: f.field_id,
                name: f.name.clone(),
                kind: f.kind.clone(),
                options: f.options.clone(),
                from: f.value.clone(),
                to: new,
            };
            crate::automation::field_changed(st, id, change, source, None).await;
        }
    }
    Ok(Json(load_values(st, entity, id, client).await?))
}

pub async fn set_agent_values(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<SetValues>) -> ApiResult<Json<Vec<FieldValue>>> {
    set_values(&st, &u, Entity::Agent, id, b).await
}
pub async fn set_client_values(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<SetValues>) -> ApiResult<Json<Vec<FieldValue>>> {
    set_values(&st, &u, Entity::Client, id, b).await
}
pub async fn set_site_values(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<SetValues>) -> ApiResult<Json<Vec<FieldValue>>> {
    set_values(&st, &u, Entity::Site, id, b).await
}

// ---------------------------------------------------------------------------
// Ticket fields
// ---------------------------------------------------------------------------

/// Ticket field definitions, for `/tickets/meta` (the list's columns and filters, rules, the
/// portal and the new-ticket form read them from there).
pub async fn ticket_defs(db: &sqlx::PgPool) -> sqlx::Result<Vec<FieldDef>> {
    sqlx::query_as(AssertSqlSafe(format!("{DEF_SELECT} WHERE f.entity = 'ticket' ORDER BY f.position, lower(f.label)"))).fetch_all(db).await
}

/// A ticket field with the ticket's value.
#[derive(Serialize, sqlx::FromRow)]
pub struct TicketFieldValue {
    field_id: Uuid,
    name: String,
    label: String,
    description: String,
    kind: String,
    options: Vec<String>,
    required_on: String,
    portal_visible: bool,
    portal_editable: bool,
    /// False when the ticket's board or type is outside the field's scope (it moved since the
    /// value was set): shown so the value isn't lost from sight, but not required.
    applies: bool,
    value: Option<Value>,
    updated_at: Option<DateTime<Utc>>,
    updated_by_name: Option<String>,
}

/// `$2` board, `$3` type: whether field `f` applies to a ticket on them.
const TICKET_APPLIES: &str =
    "((cardinality(f.board_ids) = 0 OR $2 = ANY(f.board_ids)) AND (cardinality(f.type_ids) = 0 OR coalesce($3 = ANY(f.type_ids), false)))";

/// The fields that apply to a ticket on `board` with `kind`, and any others it has a value for.
pub(crate) async fn ticket_values(db: &mut sqlx::PgConnection, ticket: Uuid, board: Uuid, kind: Option<Uuid>) -> sqlx::Result<Vec<TicketFieldValue>> {
    sqlx::query_as(AssertSqlSafe(format!(
        "SELECT f.id AS field_id, f.name, f.label, f.description, f.kind, f.options, f.required_on, f.portal_visible, f.portal_editable,
                {TICKET_APPLIES} AS applies, v.value, v.updated_at, u.name AS updated_by_name
           FROM custom_fields f
           LEFT JOIN custom_field_values v ON v.field_id = f.id AND v.ticket_id = $1
           LEFT JOIN users u ON u.id = v.updated_by
          WHERE f.entity = 'ticket' AND ({TICKET_APPLIES} OR v.value IS NOT NULL)
          ORDER BY f.position, lower(f.label)"
    )))
    .bind(ticket)
    .bind(board)
    .bind(kind)
    .fetch_all(&mut *db)
    .await
}

/// One stored change: (label, name, from, to).
pub(crate) type FieldChange = (String, String, Option<Value>, Option<Value>);

/// Checks every value against the ticket's fields, then stores them. Only fields that apply
/// can be set; one that no longer applies can still be cleared. Nothing is stored when one
/// value is wrong.
pub(crate) async fn store_ticket_values(
    db: &mut sqlx::PgConnection,
    u: &User,
    ticket: Uuid,
    board: Uuid,
    kind: Option<Uuid>,
    values: &Map<String, Value>,
) -> ApiResult<Vec<FieldChange>> {
    if values.len() > MAX_FIELDS as usize {
        return Err(bad("values name at most 100 fields"));
    }
    let current = ticket_values(db, ticket, board, kind).await?;
    let by_name: HashMap<&str, &TicketFieldValue> = current.iter().map(|f| (f.name.as_str(), f)).collect();
    let mut changes: Vec<(&TicketFieldValue, Option<Value>)> = Vec::new();
    for (name, input) in values {
        let f = by_name.get(name.as_str()).ok_or_else(|| bad(format!("this ticket has no field named {name}")))?;
        let new = coerce(&f.kind, &f.options, input).map_err(|e| bad(format!("{}: {e}", f.label)))?;
        if new.is_some() && !f.applies {
            return Err(bad(format!("{} doesn't apply to this ticket's board or type", f.label)));
        }
        if new != f.value {
            changes.push((f, new));
        }
    }
    let source = if u.api_key.is_some() { "api" } else { "user" };
    let mut out = vec![];
    for (f, new) in changes {
        match &new {
            Some(v) => {
                sqlx::query(
                    "INSERT INTO custom_field_values (field_id, ticket_id, value, source, updated_by, updated_at) VALUES ($1, $2, $3, $4, $5, now())
                     ON CONFLICT (ticket_id, field_id) WHERE ticket_id IS NOT NULL
                     DO UPDATE SET value = $3, source = $4, updated_by = $5, updated_at = now()",
                )
                .bind(f.field_id)
                .bind(ticket)
                .bind(v)
                .bind(source)
                .bind(u.id)
                .execute(&mut *db)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM custom_field_values WHERE field_id = $1 AND ticket_id = $2").bind(f.field_id).bind(ticket).execute(&mut *db).await?;
            }
        }
        out.push((f.label.clone(), f.name.clone(), f.value.clone(), new));
    }
    Ok(out)
}

/// Labels of the fields the ticket still needs before `stage` (create, or resolve: which also
/// counts the fields required on create).
pub(crate) async fn missing_required(db: &mut sqlx::PgConnection, ticket: Uuid, stage: &str) -> sqlx::Result<Vec<String>> {
    let (board, kind): (Uuid, Option<Uuid>) =
        sqlx::query_as("SELECT board_id, type_id FROM tickets WHERE id = $1").bind(ticket).fetch_one(&mut *db).await?;
    let stages: &[&str] = if stage == "create" { &["create"] } else { &["create", "resolve"] };
    Ok(ticket_values(db, ticket, board, kind)
        .await?
        .into_iter()
        .filter(|f| f.applies && f.value.is_none() && stages.contains(&f.required_on.as_str()))
        .map(|f| f.label)
        .collect())
}

/// "PO number and Asset tag".
fn and_list(labels: &[String]) -> String {
    match labels {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Moving into a resolved or closed status needs the required fields filled in (a 400 naming
/// them, with `field: custom_fields`).
pub(crate) async fn resolve_gate(db: &mut sqlx::PgConnection, ticket: Uuid, status: Uuid) -> ApiResult<()> {
    let category: Option<String> = sqlx::query_scalar("SELECT category FROM board_statuses WHERE id = $1").bind(status).fetch_optional(&mut *db).await?;
    if !category.is_some_and(|c| crate::tickets::DONE.contains(&c.as_str())) {
        return Ok(());
    }
    let missing = missing_required(db, ticket, "resolve").await?;
    if missing.is_empty() {
        return Ok(());
    }
    Err(ApiError::Field("custom_fields", format!("fill in {} before resolving the ticket", and_list(&missing))))
}

/// A ticket just opened has the fields required on create (a 400 naming them).
pub(crate) async fn create_gate(db: &mut sqlx::PgConnection, ticket: Uuid) -> ApiResult<()> {
    let missing = missing_required(db, ticket, "create").await?;
    if missing.is_empty() {
        return Ok(());
    }
    Err(ApiError::Field("custom_fields", format!("fill in {}", and_list(&missing))))
}

/// `GET /tickets/{id}/fields`.
pub async fn get_ticket_values(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<TicketFieldValue>>> {
    super::tickets::visible(&st, &u, id).await?;
    let mut db = st.db.acquire().await?;
    let (board, kind): (Uuid, Option<Uuid>) = sqlx::query_as("SELECT board_id, type_id FROM tickets WHERE id = $1").bind(id).fetch_one(&mut *db).await?;
    Ok(Json(ticket_values(&mut db, id, board, kind).await?))
}

/// `PUT /tickets/{id}/fields`: field name → value (`null` or `""` clears); fields not named are
/// left alone. Each change is on the timeline.
pub async fn set_ticket_values(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(b): Json<SetValues>) -> ApiResult<Json<Vec<TicketFieldValue>>> {
    u.require(Role::Technician)?;
    super::tickets::visible(&st, &u, id).await?;
    if b.values.is_empty() {
        return Err(bad("values must name 1-100 fields"));
    }
    let mut tx = st.db.begin().await?;
    sqlx::query("SELECT 1 FROM tickets WHERE id = $1 FOR UPDATE").bind(id).execute(&mut *tx).await?;
    let (board, kind): (Uuid, Option<Uuid>) = sqlx::query_as("SELECT board_id, type_id FROM tickets WHERE id = $1").bind(id).fetch_one(&mut *tx).await?;
    let changes = store_ticket_values(&mut tx, &u, id, board, kind, &b.values).await?;
    let author = crate::tickets::Author::user(u.id);
    for (label, name, from, to) in &changes {
        crate::tickets::add_event(&mut tx, id, "change", false, &author, "", json!({ "field": label, "custom_field": name, "from": from, "to": to }))
            .await?;
    }
    let out = ticket_values(&mut tx, id, board, kind).await?;
    tx.commit().await?;
    if !changes.is_empty() {
        crate::tickets::announce(&st, id).await;
    }
    Ok(Json(out))
}

// ---------------------------------------------------------------------------
// The agents list filter
// ---------------------------------------------------------------------------

/// A filter on one agent field, ready to bind: `field` is the field's id, and the value is
/// matched exactly (`exact`, JSON) or, for text fields, as a case-insensitive substring
/// (`contains`). Neither: any agent that has a value for it.
pub struct Filter {
    pub field: Option<Uuid>,
    pub exact: Option<Value>,
    pub contains: Option<String>,
}

pub async fn filter(st: &AppState, u: &User, field: Option<Uuid>, value: Option<&str>) -> ApiResult<Filter> {
    let Some(field) = field else { return Ok(Filter { field: None, exact: None, contains: None }) };
    let def = get_def(st, u, field).await?;
    if def.entity != "agent" {
        return Err(bad("agents can only be filtered on agent fields"));
    }
    let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(Filter { field: Some(field), exact: None, contains: None });
    };
    if def.kind == "text" {
        return Ok(Filter { field: Some(field), exact: None, contains: Some(value.to_string()) });
    }
    let exact = coerce(&def.kind, &def.options, &Value::String(value.to_string())).map_err(|e| bad(format!("{}: {e}", def.name)))?;
    Ok(Filter { field: Some(field), exact, contains: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_belong_to_selects() {
        assert!(clean_options("text", &["a".into()]).is_err());
        assert_eq!(clean_options("text", &[]).unwrap(), Vec::<String>::new());
        assert!(clean_options("select", &[]).is_err());
        assert_eq!(clean_options("select", &[" Gold ".into(), "Silver".into()]).unwrap(), vec!["Gold", "Silver"]);
        assert!(clean_options("select", &["Gold".into(), "gold".into()]).is_err());
        assert!(clean_options("select", &["".into()]).is_err());
        assert!(clean_options("select", &(0..51).map(|i| format!("o{i}")).collect::<Vec<_>>()).is_err());
    }

    #[test]
    fn listing_labels() {
        assert_eq!(and_list(&[]), "");
        assert_eq!(and_list(&["PO".into()]), "PO");
        assert_eq!(and_list(&["PO".into(), "Asset".into(), "Room".into()]), "PO, Asset and Room");
    }

    #[test]
    fn labels() {
        assert_eq!(clean_label(" Warranty end ").unwrap(), "Warranty end");
        assert!(clean_label("").is_err());
        assert!(clean_label(&"x".repeat(81)).is_err());
        assert!(clean_description(&"x".repeat(501)).is_err());
    }

    #[test]
    fn entities() {
        assert!(Entity::parse("agent").is_ok() && Entity::parse("site").is_ok() && Entity::parse("client").is_ok());
        assert!(Entity::parse("ticket").is_ok());
        assert!(Entity::parse("contact").is_err());
    }
}
