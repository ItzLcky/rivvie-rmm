//! The portal's request catalog (T5): forms a client picks from when they open a request, each
//! with its own questions. Editing needs `desk.manage`; any technician may read them. The
//! portal's side (listing and submitting) is in `api::portal_desk`.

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

const MAX_FORMS: i64 = 200;
const MAX_QUESTIONS: usize = 40;
/// Question kinds, and the custom field kinds each may be stored in.
pub(crate) const QUESTION_KINDS: &[&str] = &["text", "long", "number", "date", "select", "checkbox", "file"];

fn field_kind_for(question: &str) -> Option<&'static str> {
    Some(match question {
        "text" | "long" => "text",
        "number" => "number",
        "date" => "date",
        "select" => "select",
        "checkbox" => "bool",
        _ => return None,
    })
}

#[derive(Serialize, sqlx::FromRow)]
pub struct FormOut {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub icon: String,
    pub type_id: Option<Uuid>,
    pub type_name: Option<String>,
    pub category_id: Option<Uuid>,
    pub category_name: Option<String>,
    pub board_id: Option<Uuid>,
    pub board_name: Option<String>,
    pub template_id: Option<Uuid>,
    pub template_name: Option<String>,
    pub client_ids: Vec<Uuid>,
    pub position: i32,
    pub enabled: bool,
    /// `[{id, position, label, help, kind, options, required, field_id, field_label}]`.
    pub questions: Value,
    /// Requests made with it.
    pub used: i64,
    pub updated_at: DateTime<Utc>,
}

/// The questions of form `f`, mapped selects with their field's choices.
pub(crate) const QUESTIONS_JSON: &str = "coalesce((SELECT jsonb_agg(jsonb_build_object(
        'id', q.id, 'position', q.position, 'label', q.label, 'help', q.help, 'kind', q.kind,
        'options', CASE WHEN q.field_id IS NOT NULL AND q.kind = 'select' THEN to_jsonb(cf.options) ELSE to_jsonb(q.options) END,
        'required', q.required, 'field_id', q.field_id, 'field_label', cf.label) ORDER BY q.position, q.id)
      FROM request_form_questions q LEFT JOIN custom_fields cf ON cf.id = q.field_id WHERE q.form_id = f.id), '[]')";

fn select() -> String {
    format!(
        "SELECT f.id, f.name, f.description, f.icon, f.type_id, ty.name AS type_name, f.category_id, cat.name AS category_name,
                f.board_id, b.name AS board_name, f.template_id, tt.name AS template_name, f.client_ids, f.position, f.enabled,
                {QUESTIONS_JSON} AS questions,
                (SELECT count(*) FROM ticket_events e WHERE e.kind = 'created' AND e.data->>'request_form_id' = f.id::text) AS used,
                f.updated_at
           FROM request_forms f LEFT JOIN ticket_types ty ON ty.id = f.type_id LEFT JOIN ticket_categories cat ON cat.id = f.category_id
           LEFT JOIN boards b ON b.id = f.board_id LEFT JOIN ticket_templates tt ON tt.id = f.template_id"
    )
}

pub async fn list_request_forms(State(st): State<Arc<AppState>>, u: User) -> ApiResult<Json<Vec<FormOut>>> {
    u.require(Role::Technician)?;
    Ok(Json(sqlx::query_as(sqlx::AssertSqlSafe(format!("{} ORDER BY f.position, lower(f.name)", select()))).fetch_all(&st.db).await?))
}

async fn fetch_form(st: &AppState, id: Uuid) -> ApiResult<FormOut> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{} WHERE f.id = $1", select())))
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or(ApiError::NotFound("request form"))
}

pub async fn get_request_form(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<FormOut>> {
    u.require(Role::Technician)?;
    Ok(Json(fetch_form(&st, id).await?))
}

#[derive(Deserialize)]
pub struct QuestionIn {
    label: String,
    #[serde(default)]
    help: String,
    kind: String,
    #[serde(default)]
    options: Vec<String>,
    #[serde(default)]
    required: bool,
    field_id: Option<Uuid>,
}

#[derive(Deserialize)]
pub struct FormIn {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    icon: String,
    type_id: Option<Uuid>,
    category_id: Option<Uuid>,
    board_id: Option<Uuid>,
    template_id: Option<Uuid>,
    #[serde(default)]
    client_ids: Vec<Uuid>,
    #[serde(default = "yes")]
    enabled: bool,
    #[serde(default)]
    questions: Vec<QuestionIn>,
}

fn yes() -> bool {
    true
}

fn bad(m: impl Into<String>) -> ApiError {
    ApiError::BadRequest(m.into())
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A cleaned question: label, help, kind, options, required, field.
type Clean = (String, String, String, Vec<String>, bool, Option<Uuid>);

impl FormIn {
    async fn check(&mut self, db: &sqlx::PgPool) -> ApiResult<Vec<Clean>> {
        self.name = one_line(&self.name);
        if self.name.is_empty() || self.name.chars().count() > 80 {
            return Err(ApiError::Field("name", "a name of 1-80 characters".into()));
        }
        self.description = self.description.trim().to_string();
        if self.description.chars().count() > 500 {
            return Err(ApiError::Field("description", "at most 500 characters".into()));
        }
        self.icon = self.icon.trim().to_string();
        if self.icon.chars().count() > 40 || !self.icon.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(ApiError::Field("icon", "an icon name such as laptop or key-round".into()));
        }
        self.client_ids.sort();
        self.client_ids.dedup();
        if self.client_ids.len() > 500 {
            return Err(bad("limit a form to at most 500 clients"));
        }
        let (clients, type_ok, board_ok, tpl_client): (i64, Option<bool>, Option<bool>, Option<Option<Uuid>>) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM clients WHERE id = ANY($1)),
                    (SELECT NOT archived FROM ticket_types WHERE id = $2),
                    (SELECT NOT archived FROM boards WHERE id = $3),
                    (SELECT client_id FROM ticket_templates WHERE id = $4)",
        )
        .bind(&self.client_ids)
        .bind(self.type_id)
        .bind(self.board_id)
        .bind(self.template_id)
        .fetch_one(db)
        .await?;
        if clients != self.client_ids.len() as i64 {
            return Err(ApiError::NotFound("client"));
        }
        match (self.type_id, type_ok) {
            (Some(_), None) => return Err(ApiError::NotFound("ticket type")),
            (Some(_), Some(false)) => return Err(ApiError::Field("type_id", "that type is archived".into())),
            _ => {}
        }
        match (self.board_id, board_ok) {
            (Some(_), None) => return Err(ApiError::NotFound("board")),
            (Some(_), Some(false)) => return Err(ApiError::Field("board_id", "that board is archived".into())),
            _ => {}
        }
        match (self.template_id, tpl_client) {
            (Some(_), None) => return Err(ApiError::NotFound("ticket template")),
            // A client's own template only on a form for that client alone.
            (Some(_), Some(Some(c))) if self.client_ids != [c] => {
                return Err(ApiError::Field("template_id", "that template is for one client: limit the form to that client".into()));
            }
            _ => {}
        }
        if let Some(cat) = self.category_id {
            let mut conn = db.acquire().await?;
            let board = match self.board_id {
                Some(b) => Some(b),
                None => sqlx::query_scalar("SELECT default_board_id FROM ticket_types WHERE id = $1").bind(self.type_id).fetch_optional(&mut *conn).await?.flatten(),
            };
            let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ticket_categories WHERE id = $1 AND NOT archived)").bind(cat).fetch_one(&mut *conn).await?;
            if !exists {
                return Err(ApiError::NotFound("category"));
            }
            if let Some(b) = board
                && !super::category_allowed(&mut conn, cat, b).await?
            {
                return Err(ApiError::Field("category_id", "that category isn't used on the form's board".into()));
            }
        }
        if self.questions.len() > MAX_QUESTIONS {
            return Err(bad(format!("at most {MAX_QUESTIONS} questions")));
        }
        let fields: Vec<(Uuid, String, String)> =
            sqlx::query_as("SELECT id, kind, label FROM custom_fields WHERE entity = 'ticket'").fetch_all(db).await?;
        let mut out = vec![];
        let mut mapped: Vec<Uuid> = vec![];
        for q in &self.questions {
            let label = one_line(&q.label);
            if label.is_empty() || label.chars().count() > 200 {
                return Err(bad("each question needs a label of 1-200 characters"));
            }
            let help = q.help.trim().to_string();
            if help.chars().count() > 500 {
                return Err(bad(format!("{label}: the help text is limited to 500 characters")));
            }
            let mut kind = q.kind.trim().to_string();
            if !QUESTION_KINDS.contains(&kind.as_str()) {
                return Err(bad(format!("{label}: a question is text, long, number, date, select, checkbox or file")));
            }
            let mut options: Vec<String> = vec![];
            if let Some(fid) = q.field_id {
                let Some((_, fkind, flabel)) = fields.iter().find(|f| f.0 == fid) else {
                    return Err(bad(format!("{label}: answers go into a ticket custom field")));
                };
                if mapped.contains(&fid) {
                    return Err(bad(format!("two questions fill in {flabel}")));
                }
                mapped.push(fid);
                if kind == "file" {
                    return Err(bad(format!("{label}: files are attached to the request, not stored in a field")));
                }
                // The field decides the kind (a text field may be asked on one line or several).
                if field_kind_for(&kind) != Some(fkind.as_str()) {
                    kind = match fkind.as_str() {
                        "number" => "number",
                        "date" => "date",
                        "select" => "select",
                        "bool" => "checkbox",
                        _ => "text",
                    }
                    .to_string();
                }
            } else if kind == "select" {
                for o in &q.options {
                    let o = one_line(o);
                    if !o.is_empty() && !options.contains(&o) {
                        if o.chars().count() > 100 {
                            return Err(bad(format!("{label}: choices are limited to 100 characters")));
                        }
                        options.push(o);
                    }
                }
                if options.is_empty() || options.len() > 50 {
                    return Err(bad(format!("{label}: give 1-50 choices")));
                }
            }
            out.push((label, help, kind, options, q.required, q.field_id));
        }
        Ok(out)
    }
}

async fn write_questions(tx: &mut sqlx::PgConnection, form: Uuid, qs: &[Clean]) -> ApiResult<()> {
    sqlx::query("DELETE FROM request_form_questions WHERE form_id = $1").bind(form).execute(&mut *tx).await?;
    for (i, (label, help, kind, options, required, field)) in qs.iter().enumerate() {
        sqlx::query(
            "INSERT INTO request_form_questions (id, form_id, position, label, help, kind, options, required, field_id)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(Uuid::new_v4())
        .bind(form)
        .bind(i as i32)
        .bind(label)
        .bind(help)
        .bind(kind)
        .bind(options)
        .bind(required)
        .bind(field)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

pub async fn create_request_form(State(st): State<Arc<AppState>>, u: User, Json(mut b): Json<FormIn>) -> ApiResult<Json<FormOut>> {
    u.desk_manage()?;
    let qs = b.check(&st.db).await?;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM request_forms").fetch_one(&st.db).await?;
    if n >= MAX_FORMS {
        return Err(bad(format!("at most {MAX_FORMS} request forms")));
    }
    let id = Uuid::new_v4();
    let mut tx = st.db.begin().await?;
    sqlx::query(
        "INSERT INTO request_forms (id, name, description, icon, type_id, category_id, board_id, template_id, client_ids, position, enabled)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, (SELECT coalesce(max(position) + 1, 0) FROM request_forms), $10)",
    )
    .bind(id)
    .bind(&b.name)
    .bind(&b.description)
    .bind(&b.icon)
    .bind(b.type_id)
    .bind(b.category_id)
    .bind(b.board_id)
    .bind(b.template_id)
    .bind(&b.client_ids)
    .bind(b.enabled)
    .execute(&mut *tx)
    .await?;
    write_questions(&mut tx, id, &qs).await?;
    tx.commit().await?;
    auth::audit(&st.db, Some(u.id), "request_form.create", Some(("request_form", id)), json!({ "name": b.name, "questions": qs.len() })).await;
    Ok(Json(fetch_form(&st, id).await?))
}

pub async fn update_request_form(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>, Json(mut b): Json<FormIn>) -> ApiResult<Json<FormOut>> {
    u.desk_manage()?;
    fetch_form(&st, id).await?;
    let qs = b.check(&st.db).await?;
    let mut tx = st.db.begin().await?;
    sqlx::query(
        "UPDATE request_forms SET name = $2, description = $3, icon = $4, type_id = $5, category_id = $6, board_id = $7, template_id = $8,
                client_ids = $9, enabled = $10, updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(&b.name)
    .bind(&b.description)
    .bind(&b.icon)
    .bind(b.type_id)
    .bind(b.category_id)
    .bind(b.board_id)
    .bind(b.template_id)
    .bind(&b.client_ids)
    .bind(b.enabled)
    .execute(&mut *tx)
    .await?;
    write_questions(&mut tx, id, &qs).await?;
    tx.commit().await?;
    auth::audit(&st.db, Some(u.id), "request_form.update", Some(("request_form", id)), json!({ "name": b.name, "enabled": b.enabled, "questions": qs.len() })).await;
    Ok(Json(fetch_form(&st, id).await?))
}

pub async fn remove_request_form(State(st): State<Arc<AppState>>, u: User, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    u.desk_manage()?;
    let f = fetch_form(&st, id).await?;
    sqlx::query("DELETE FROM request_forms WHERE id = $1").bind(id).execute(&st.db).await?;
    auth::audit(&st.db, Some(u.id), "request_form.delete", Some(("request_form", id)), json!({ "name": f.name })).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct FormOrderIn {
    ids: Vec<Uuid>,
}

/// `PUT /request-forms/order`: the catalog's order, every form named once.
pub async fn order_request_forms(State(st): State<Arc<AppState>>, u: User, Json(b): Json<FormOrderIn>) -> ApiResult<Json<Vec<FormOut>>> {
    u.desk_manage()?;
    let all: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM request_forms").fetch_all(&st.db).await?;
    let mut given = b.ids.clone();
    given.sort();
    given.dedup();
    let mut have = all.clone();
    have.sort();
    if given != have || b.ids.len() != all.len() {
        return Err(bad("name every request form once"));
    }
    let mut tx = st.db.begin().await?;
    for (i, id) in b.ids.iter().enumerate() {
        sqlx::query("UPDATE request_forms SET position = $2 WHERE id = $1").bind(id).bind(i as i32).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    auth::audit(&st.db, Some(u.id), "request_form.order", None, json!({ "ids": b.ids })).await;
    list_request_forms(State(st), u).await
}
