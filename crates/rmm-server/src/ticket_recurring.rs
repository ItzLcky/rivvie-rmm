//! Recurring tickets (`ticket_schedules`): a ticket opened on a cron schedule, in the same form
//! the script schedules use ([`crate::scheduler::next_run`]), `lead_minutes` before each
//! occurrence, which becomes the ticket's due date. The fields come from the schedule, then its
//! template (subject, body, board, type, priority, checklist); `{{date}}` in the subject or body
//! is the occurrence's date. The owner is the schedule's, else one from its pool. Missed
//! occurrences (the server was down) open one ticket, not one each.

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::state::AppState;
use crate::tickets::{self, Author, NewTicket};

#[derive(sqlx::FromRow)]
struct Sched {
    id: Uuid,
    name: String,
    template_id: Option<Uuid>,
    subject: String,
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
    timezone: String,
    lead_minutes: i32,
    next_run_at: Option<DateTime<Utc>>,
    created_by: Option<Uuid>,
}

/// The first occurrence after `after` whose ticket isn't due to open yet (with the lead time),
/// so a schedule that fell behind catches up with one ticket.
pub fn next_occurrence(cron: &str, tz: &str, lead_minutes: i32, after: DateTime<Utc>, now: DateTime<Utc>) -> Result<DateTime<Utc>, String> {
    let mut t = crate::scheduler::next_run(cron, tz, after)?;
    for _ in 0..10_000 {
        if t - Duration::minutes(lead_minutes as i64) > now {
            return Ok(t);
        }
        t = crate::scheduler::next_run(cron, tz, t)?;
    }
    Ok(t)
}

/// Schedules whose next ticket is due: open it and move on. Returns how many opened.
pub async fn run_due(st: &AppState) -> anyhow::Result<usize> {
    let due: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM ticket_schedules WHERE enabled AND next_run_at IS NOT NULL
            AND next_run_at - make_interval(mins => lead_minutes) <= now() ORDER BY next_run_at LIMIT 50",
    )
    .fetch_all(&st.db)
    .await?;
    let mut n = 0;
    for id in due {
        match open(st, id, true).await {
            Ok(Some(_)) => n += 1,
            Ok(None) => {}
            Err(e) => tracing::warn!(schedule = %id, "recurring ticket: {e:#}"),
        }
    }
    Ok(n)
}

/// Opens the schedule's ticket: for its next occurrence (`scheduled`, moving it on), or now,
/// outside the cadence. Returns the ticket's id and number.
pub async fn open(st: &AppState, id: Uuid, scheduled: bool) -> anyhow::Result<Option<(Uuid, i64)>> {
    let mut tx = st.db.begin().await?;
    let s: Option<Sched> = sqlx::query_as(
        "SELECT id, name, template_id, subject, body, client_id, site_id, contact_id, board_id, type_id, category_id, priority, assignee_id,
                pool_id, team_id, cron, timezone, lead_minutes, next_run_at, created_by
           FROM ticket_schedules WHERE id = $1 FOR UPDATE SKIP LOCKED",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(s) = s else { return Ok(None) };
    let now = Utc::now();
    let occurrence = if scheduled {
        match s.next_run_at {
            Some(t) if t - Duration::minutes(s.lead_minutes as i64) <= now => Some(t),
            _ => return Ok(None),
        }
    } else {
        None
    };
    let (ticket, number, owner) = create_ticket(st, &mut tx, &s, occurrence).await?;
    let next = if scheduled {
        next_occurrence(&s.cron, &s.timezone, s.lead_minutes, occurrence.unwrap_or(now), now).ok()
    } else {
        s.next_run_at
    };
    sqlx::query("UPDATE ticket_schedules SET last_run_at = now(), last_ticket_id = $2, next_run_at = $3 WHERE id = $1")
        .bind(s.id)
        .bind(ticket)
        .bind(next)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    if let Some(a) = owner
        && let Err(e) = crate::email::queue_assigned(st, ticket, a, &format!("The recurring ticket {}", s.name)).await
    {
        tracing::warn!(%ticket, "queueing assignment email: {e:#}");
    }
    crate::ticket_rules::fire(st, ticket, crate::ticket_rules::Trigger::Created).await;
    tickets::notify_created(st, ticket).await;
    tickets::announce(st, ticket).await;
    Ok(Some((ticket, number)))
}

async fn create_ticket(st: &AppState, db: &mut PgConnection, s: &Sched, occurrence: Option<DateTime<Utc>>) -> anyhow::Result<(Uuid, i64, Option<Uuid>)> {
    #[allow(clippy::type_complexity)]
    let template: Option<(String, String, Option<Uuid>, Option<Uuid>, i16, Value)> = match s.template_id {
        Some(t) => sqlx::query_as("SELECT subject, body, board_id, type_id, priority, checklist FROM ticket_templates WHERE id = $1")
            .bind(t)
            .fetch_optional(&mut *db)
            .await?,
        None => None,
    };
    let (t_subject, t_body, t_board, t_type, t_priority, checklist) = template.unwrap_or_default();
    let tz: chrono_tz::Tz = s.timezone.parse().unwrap_or(chrono_tz::Tz::UTC);
    let date = occurrence.unwrap_or_else(Utc::now).with_timezone(&tz).format("%Y-%m-%d").to_string();
    let vars = std::collections::HashMap::from([("date", date)]);
    let pick = |a: &str, b: &str| if a.trim().is_empty() { b.to_string() } else { a.to_string() };
    let subject = crate::api::desk::render(&pick(&s.subject, &t_subject), &vars);
    let subject = subject.split_whitespace().collect::<Vec<_>>().join(" ");
    let subject: String = if subject.is_empty() { s.name.clone() } else { subject }.chars().take(300).collect();
    let body = crate::api::desk::render(&pick(&s.body, &t_body), &vars);
    let board = match s.board_id.or(t_board) {
        Some(b) => b,
        None => sqlx::query_scalar("SELECT id FROM boards ORDER BY archived, position, name LIMIT 1")
            .fetch_optional(&mut *db)
            .await?
            .ok_or_else(|| anyhow::anyhow!("there is no ticket board"))?,
    };
    let category = match s.category_id {
        Some(c) => {
            let ok: bool = sqlx::query_scalar(
                "WITH RECURSIVE path AS (SELECT id, parent_id, board_ids, archived FROM ticket_categories WHERE id = $1
                    UNION ALL SELECT c.id, c.parent_id, c.board_ids, c.archived FROM ticket_categories c JOIN path p ON c.id = p.parent_id)
                 SELECT coalesce(bool_and(NOT archived AND (cardinality(board_ids) = 0 OR $2 = ANY(board_ids))), false) FROM path",
            )
            .bind(c)
            .bind(board)
            .fetch_one(&mut *db)
            .await?;
            ok.then_some(c)
        }
        None => None,
    };
    let mut assignee = s.assignee_id;
    if assignee.is_none()
        && let Some(p) = s.pool_id
    {
        assignee = crate::ticket_pools::pick(st, db, p, Some(s.client_id), Some(board)).await?;
    }
    let created = tickets::create(
        db,
        NewTicket {
            client_id: Some(s.client_id),
            site_id: s.site_id,
            contact_id: s.contact_id,
            board_id: board,
            type_id: s.type_id.or(t_type),
            priority: s.priority.unwrap_or(if t_priority == 0 { 3 } else { t_priority }),
            subject,
            body: body.trim().to_string(),
            body_public: false,
            source: "recurring",
            assignee_id: assignee,
            team_id: s.team_id,
            created_by: s.created_by,
            author: Author::system(&format!("Recurring: {}", s.name)),
            category_id: category,
            due_at: occurrence,
            ..Default::default()
        },
    )
    .await
    .map_err(|e| match e {
        sqlx::Error::RowNotFound => anyhow::anyhow!("the board has no status in the New category"),
        e => e.into(),
    })?;
    for (i, item) in checklist.as_array().into_iter().flatten().enumerate() {
        let Some(text) = item["text"].as_str() else { continue };
        sqlx::query("INSERT INTO ticket_checklist_items (id, ticket_id, position, text, action) VALUES ($1, $2, $3, $4, $5)")
            .bind(Uuid::new_v4())
            .bind(created.id)
            .bind(i as i32)
            .bind(text)
            .bind(item["action"].as_str().filter(|a| !a.is_empty()))
            .execute(&mut *db)
            .await?;
    }
    tickets::add_event(db, created.id, "note", false, &Author::system("Recurring"), &format!("Opened by the recurring ticket {}.", s.name), json!({ "schedule_id": s.id }))
        .await?;
    Ok((created.id, created.number, assignee))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn occurrences_catch_up_once() {
        // Every Monday 09:00 UTC, a day's lead.
        let cron = "0 9 * * 1";
        let now = utc("2026-01-07T12:00:00Z"); // a Wednesday
        // From the last occurrence (two weeks ago) the next one not yet due is next Monday.
        assert_eq!(next_occurrence(cron, "UTC", 1440, utc("2025-12-22T09:00:00Z"), now).unwrap(), utc("2026-01-12T09:00:00Z"));
        // With the lead time, Sunday noon is already inside next Monday's window.
        let sunday = utc("2026-01-11T12:00:00Z");
        assert_eq!(next_occurrence(cron, "UTC", 1440, utc("2026-01-05T09:00:00Z"), sunday).unwrap(), utc("2026-01-19T09:00:00Z"));
        assert!(next_occurrence("bad", "UTC", 0, now, now).is_err());
    }
}
