//! Opening a ticket from the dashboard.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::{AssertSqlSafe, PgConnection};
use uuid::Uuid;

use super::{
    FROM, TicketRow, VISIBLE, check_assignee, check_billing, check_category, check_client_links, check_contract, check_estimate, check_level, check_parent,
    check_resources, check_text, clean_cc, clean_subject, fetch,
};
use crate::auth::{Role, User};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::tickets::{self, Author, NewTicket};

// ---------------------------------------------------------------------------
// Create
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct NewTicketIn {
    subject: String,
    #[serde(default)]
    description: String,
    client_id: Option<Uuid>,
    site_id: Option<Uuid>,
    contact_id: Option<Uuid>,
    /// Default: the type's default board, else the first board.
    board_id: Option<Uuid>,
    type_id: Option<Uuid>,
    /// Default: from impact × urgency, else the category's, else the type's, else P3.
    priority: Option<i16>,
    impact: Option<i16>,
    urgency: Option<i16>,
    assignee_id: Option<Uuid>,
    /// Default: the category's team, else the board's.
    team_id: Option<Uuid>,
    #[serde(default)]
    agent_ids: Vec<Uuid>,
    category_id: Option<Uuid>,
    parent_id: Option<Uuid>,
    due_at: Option<DateTime<Utc>>,
    follow_up_at: Option<DateTime<Utc>>,
    estimated_minutes: Option<i32>,
    contract_id: Option<Uuid>,
    billing: Option<String>,
    #[serde(default)]
    cc: Vec<String>,
    /// Technicians working it besides the assignee.
    #[serde(default)]
    resource_ids: Vec<Uuid>,
    /// Custom field name → value. Fields required on create must be given.
    #[serde(default)]
    custom_fields: Map<String, Value>,
    /// dashboard (default) or phone (a logged call).
    source: Option<String>,
    /// A ticket template whose checklist the ticket starts with (the type's, usually).
    template_id: Option<Uuid>,
}

/// Priority of a new ticket: as given, else from impact × urgency, else the category's default,
/// else the type's, else P3.
pub(super) fn initial_priority(given: Option<i16>, impact: Option<i16>, urgency: Option<i16>, category: Option<i16>, kind: Option<i16>) -> i16 {
    match (given, impact, urgency) {
        (Some(p), _, _) => p,
        (None, Some(i), Some(ur)) => tickets::matrix_priority(i, ur),
        _ => category.or(kind).unwrap_or(3),
    }
}

/// The first board the user may see.
async fn default_board(db: &mut PgConnection, u: &User) -> ApiResult<Uuid> {
    sqlx::query_scalar("SELECT id FROM boards WHERE NOT (id = ANY($1)) ORDER BY archived, position, name LIMIT 1")
        .bind(u.hidden_boards())
        .fetch_optional(&mut *db)
        .await?
        .ok_or_else(|| ApiError::BadRequest("create a board first (Company settings → Service desk)".into()))
}

pub async fn create(State(st): State<Arc<AppState>>, u: User, Json(b): Json<NewTicketIn>) -> ApiResult<Json<TicketRow>> {
    u.require(Role::Technician)?;
    let subject = clean_subject(&b.subject)?;
    check_text(&b.description, 100_000)?;
    check_level(b.priority, "priority", 4)?;
    check_level(b.impact, "impact", 3)?;
    check_level(b.urgency, "urgency", 3)?;
    check_estimate(b.estimated_minutes)?;
    if let Some(bl) = &b.billing {
        check_billing(bl)?;
    }
    let cc = clean_cc(&b.cc)?;
    match b.client_id {
        Some(c) => crate::api::access::client(&u, c)?,
        // Triage tickets are for people who see every client.
        None if u.scope().is_some() => return Err(ApiError::BadRequest("choose a client".into())),
        None => {}
    }
    if b.agent_ids.len() > 50 {
        return Err(ApiError::BadRequest("link at most 50 agents".into()));
    }
    let source = match b.source.as_deref().unwrap_or("dashboard") {
        "dashboard" => "dashboard",
        "phone" => "phone",
        _ => return Err(ApiError::BadRequest("source must be dashboard or phone".into())),
    };
    let mut tx = st.db.begin().await?;
    if let Some(c) = b.client_id {
        let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM clients WHERE id = $1)").bind(c).fetch_one(&mut *tx).await?;
        if !exists {
            return Err(ApiError::NotFound("client"));
        }
    }
    check_client_links(&mut tx, b.client_id, b.site_id, b.contact_id).await?;
    if let Some(a) = b.assignee_id {
        check_assignee(&mut tx, a, b.client_id, None).await?;
    }
    let resources = check_resources(&mut tx, &b.resource_ids, b.client_id, None).await?;
    for agent in &b.agent_ids {
        let c = crate::api::access::agent(&st, &u, *agent).await?;
        if Some(c) != b.client_id {
            return Err(ApiError::BadRequest("linked agents must belong to the ticket's client".into()));
        }
    }
    // The type's defaults apply to what the caller left out.
    let type_defaults: Option<(Option<Uuid>, Option<i16>)> = match b.type_id {
        Some(t) => Some(
            sqlx::query_as("SELECT default_board_id, default_priority FROM ticket_types WHERE id = $1")
                .bind(t)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(ApiError::NotFound("ticket type"))?,
        ),
        None => None,
    };
    let (type_board, type_priority) = type_defaults.unwrap_or((None, None));
    // A type's default board the user may not see is passed over; a board they asked for isn't.
    let type_board = type_board.filter(|b| u.can_see_board(*b));
    let board = match b.board_id.or(type_board) {
        Some(id) => {
            let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM boards WHERE id = $1)").bind(id).fetch_one(&mut *tx).await?;
            if !exists || !u.can_see_board(id) {
                return Err(ApiError::NotFound("board"));
            }
            id
        }
        None => default_board(&mut tx, &u).await?,
    };
    // On a restricted board, the owner and resources must be people who may see it.
    for a in b.assignee_id.iter().chain(resources.iter()) {
        check_assignee(&mut tx, *a, b.client_id, Some(board)).await?;
    }
    let (cat_priority, cat_team) = match b.category_id {
        Some(c) => {
            check_category(&mut tx, c, board).await?;
            sqlx::query_as::<_, (Option<i16>, Option<Uuid>)>("SELECT default_priority, default_team_id FROM ticket_categories WHERE id = $1")
                .bind(c)
                .fetch_one(&mut *tx)
                .await?
        }
        None => (None, None),
    };
    if let Some(p) = b.parent_id {
        check_parent(&mut tx, &u, None, p, b.client_id).await?;
    }
    if let Some(c) = b.contract_id {
        check_contract(&mut tx, c, b.client_id).await?;
    }
    let priority = initial_priority(b.priority, b.impact, b.urgency, cat_priority, type_priority);
    let created = tickets::create(
        &mut tx,
        NewTicket {
            client_id: b.client_id,
            site_id: b.site_id,
            contact_id: b.contact_id,
            board_id: board,
            type_id: b.type_id,
            priority,
            impact: b.impact,
            urgency: b.urgency,
            subject,
            body: b.description.trim().to_string(),
            body_public: true,
            source,
            assignee_id: b.assignee_id,
            team_id: b.team_id.or(cat_team),
            created_by: Some(u.id),
            author: Author::user(u.id),
            agent_ids: b.agent_ids.clone(),
            category_id: b.category_id,
            parent_id: b.parent_id,
            due_at: b.due_at,
            follow_up_at: b.follow_up_at,
            estimated_minutes: b.estimated_minutes,
            contract_id: b.contract_id,
            billing: b.billing.clone(),
            cc,
            resource_ids: resources.into_iter().filter(|r| Some(*r) != b.assignee_id).collect(),
            ..Default::default()
        },
    )
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(d) if d.is_foreign_key_violation() => ApiError::BadRequest("unknown ticket type or team".into()),
        sqlx::Error::RowNotFound => ApiError::BadRequest("the board has no status in the New category".into()),
        e => e.into(),
    })?;
    // Ticket workspace (T4): custom fields (required ones checked), the template's checklist.
    crate::api::fields::store_ticket_values(&mut tx, &u, created.id, board, b.type_id, &b.custom_fields).await?;
    crate::api::fields::create_gate(&mut tx, created.id).await?;
    if let Some(tpl) = b.template_id {
        apply_checklist(&mut tx, created.id, tpl, b.client_id).await?;
    }
    tx.commit().await?;
    crate::auth::audit(&st.db, Some(u.id), "ticket.create", Some(("ticket", created.id)), json!({ "number": created.number })).await;
    if let Some(a) = b.assignee_id.filter(|a| *a != u.id)
        && let Err(e) = crate::email::queue_assigned(&st, created.id, a, &u.name).await
    {
        tracing::warn!("queueing assignment email: {e:#}");
    }
    if let Some(p) = b.parent_id {
        tickets::announce(&st, p).await;
    }
    crate::ticket_rules::fire(&st, created.id, crate::ticket_rules::Trigger::Created).await;
    tickets::notify_created(&st, created.id).await;
    tickets::announce(&st, created.id).await;
    Ok(Json(fetch(&st, &u, created.id).await?))
}

/// Copies a ticket template's checklist onto a new ticket. The template must be shared or the
/// ticket's client's.
pub(crate) async fn apply_checklist(db: &mut PgConnection, ticket: Uuid, template: Uuid, client: Option<Uuid>) -> ApiResult<()> {
    let row: Option<(Option<Uuid>, sqlx::types::Json<Vec<Value>>)> =
        sqlx::query_as("SELECT client_id, checklist FROM ticket_templates WHERE id = $1").bind(template).fetch_optional(&mut *db).await?;
    let Some((tclient, items)) = row else { return Err(ApiError::NotFound("ticket template")) };
    if tclient.is_some() && tclient != client {
        return Err(ApiError::BadRequest("that template is for another client".into()));
    }
    for (i, item) in items.0.iter().enumerate() {
        let Some(text) = item["text"].as_str().filter(|t| !t.trim().is_empty()) else { continue };
        sqlx::query("INSERT INTO ticket_checklist_items (id, ticket_id, position, text, action) VALUES ($1, $2, $3, $4, $5)")
            .bind(Uuid::new_v4())
            .bind(ticket)
            .bind(i as i32)
            .bind(text)
            .bind(item["action"].as_str())
            .execute(&mut *db)
            .await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Possible duplicates
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct DuplicatesQuery {
    client_id: Option<Uuid>,
    contact_id: Option<Uuid>,
    subject: Option<String>,
}

/// `GET /tickets/duplicates`: open tickets from the last 7 days that the one being written may
/// repeat: the same contact's, or the client's with a similar subject. At most five, the same
/// contact's first.
pub async fn duplicates(State(st): State<Arc<AppState>>, u: User, Query(q): Query<DuplicatesQuery>) -> ApiResult<Json<Value>> {
    u.require(Role::Technician)?;
    let subject = q.subject.as_deref().map(str::trim).filter(|s| s.chars().count() >= 4).map(|s| s.chars().take(300).collect::<String>());
    if q.contact_id.is_none() && subject.is_none() {
        return Ok(Json(json!([])));
    }
    let rows: Value = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT coalesce(jsonb_agg(x ORDER BY x.same_contact DESC, x.score DESC, x.created_at DESC), '[]') FROM (
             SELECT t.id, t.number, t.subject, bs.name AS status_name, bs.category AS status_category, co.name AS contact_name,
                    t.created_at, coalesce(t.contact_id = $3, false) AS same_contact,
                    coalesce(similarity(lower(t.subject), lower($4)), 0) AS score
               {FROM}
              WHERE {VISIBLE} AND {hidden} AND t.merged_into IS NULL AND bs.category NOT IN ('resolved', 'closed') AND t.created_at > now() - interval '7 days'
                AND ($2::uuid IS NULL OR t.client_id = $2)
                AND (coalesce(t.contact_id = $3, false) OR ($4::text IS NOT NULL AND similarity(lower(t.subject), lower($4)) >= 0.35))
              ORDER BY same_contact DESC, score DESC LIMIT 5) x",
        hidden = super::board_ok("t", 5)
    )))
    .bind(u.scope())
    .bind(q.client_id)
    .bind(q.contact_id)
    .bind(&subject)
    .bind(u.hidden_boards())
    .fetch_one(&st.db)
    .await?;
    Ok(Json(rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priority_defaults() {
        assert_eq!(initial_priority(Some(2), Some(1), Some(1), Some(4), Some(4)), 2, "as given");
        assert_eq!(initial_priority(None, Some(1), Some(1), Some(4), Some(4)), 1, "impact × urgency");
        assert_eq!(initial_priority(None, Some(1), None, Some(4), Some(2)), 4, "the category's");
        assert_eq!(initial_priority(None, None, None, None, Some(2)), 2, "the type's");
        assert_eq!(initial_priority(None, None, None, None, None), 3);
    }
}
