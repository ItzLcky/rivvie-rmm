//! Plain-text mail for the workflow features (waiting-on-client reminders, approvals, a rule's
//! "send mail" action), queued through the same outbox as every other message
//! (`email_messages`, drained by `email::drain_outbox`).
//!
//! T1 is building per-event email templates and HTML mail in parallel. Each caller passes the
//! template event it stands for (`waiting_reminder`, `waiting_closed`, `approval_request`,
//! `approval_result`, `rule`), so the switch to templates is one call per site: the call sites
//! are marked `// T1: switch to email templates`.

use std::collections::HashMap;

use anyhow::Result;
use uuid::Uuid;

use crate::state::AppState;

/// One message for the outbox.
pub struct Mail<'a> {
    pub ticket_id: Option<Uuid>,
    pub to: Vec<String>,
    pub subject: String,
    pub body: String,
    /// `email_messages.purpose`: reminder, approval or rule.
    pub purpose: &'a str,
    /// The template event this message stands for (see the module docs). Recorded only in the
    /// log for now.
    pub event: &'a str,
    /// Whose people it goes to: their branding's sender name and footer apply.
    pub client_id: Option<Uuid>,
    /// Thread it with the ticket's mail and let replies come back to the ticket.
    pub threaded: bool,
}

fn id_domain(st: &AppState) -> String {
    let from = st.company().smtp_from;
    from.rsplit_once('@')
        .map(|(_, d)| d.trim_end_matches('>').trim().to_string())
        .filter(|d| !d.is_empty())
        .or_else(|| reqwest::Url::parse(&st.cfg.public_url).ok().and_then(|u| u.host_str().map(str::to_string)))
        .unwrap_or_else(|| "rmm.invalid".into())
}

/// Queues `m`. Without a mail server the row is recorded as failed, as the rest of the outbox
/// does; with no recipient it's a no-op.
pub async fn queue(st: &AppState, m: Mail<'_>) -> Result<Option<Uuid>> {
    let to: Vec<String> = m.to.into_iter().map(|a| a.trim().to_string()).filter(|a| a.contains('@')).collect();
    if to.is_empty() {
        return Ok(None);
    }
    let id = Uuid::new_v4();
    let message_id = format!("{}@{}", Uuid::new_v4().simple(), id_domain(st));
    let c = st.company();
    // The ticket's mailbox (or the first one) as Reply-To, and the thread so far.
    let (mailbox, reply_to, in_reply_to, references): (Option<Uuid>, Option<String>, Option<String>, Vec<String>) =
        match m.ticket_id.filter(|_| m.threaded) {
            Some(t) => {
                let mb: Option<(Uuid, String)> = sqlx::query_as(
                    "SELECT m.id, m.address FROM mailboxes m
                      WHERE m.enabled ORDER BY (m.id = (SELECT mailbox_id FROM tickets WHERE id = $1)) DESC NULLS LAST, m.created_at LIMIT 1",
                )
                .bind(t)
                .fetch_optional(&st.db)
                .await?;
                let mut ids: Vec<String> = sqlx::query_scalar(
                    "SELECT message_id FROM (SELECT message_id, created_at FROM email_messages WHERE ticket_id = $1
                                               ORDER BY created_at DESC LIMIT 20) t ORDER BY created_at",
                )
                .bind(t)
                .fetch_all(&st.db)
                .await?;
                ids.dedup();
                (mb.as_ref().map(|x| x.0), mb.map(|x| x.1), ids.last().cloned(), ids)
            }
            None => (None, None, None, vec![]),
        };
    let graph: bool = match mailbox {
        Some(mb) => sqlx::query_scalar("SELECT kind = 'graph' AND graph_send AND enabled FROM mailboxes WHERE id = $1")
            .bind(mb)
            .fetch_optional(&st.db)
            .await?
            .unwrap_or(false),
        None => false,
    };
    let configured = crate::email::smtp_configured(st) || graph;
    let brand = crate::branding::resolve(st, m.client_id);
    let body = match brand.email_footer.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
        Some(f) => format!("{}\n\n-- \n{f}\n", m.body.trim_end()),
        None => m.body,
    };
    sqlx::query(
        "INSERT INTO email_messages (id, direction, ticket_id, message_id, in_reply_to, \"references\", from_addr, to_addrs,
                                     reply_to, subject, body, status, purpose, last_error, mailbox_id, files, from_name)
         VALUES ($1, 'out', $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, '[]', $15)",
    )
    .bind(id)
    .bind(m.ticket_id)
    .bind(&message_id)
    .bind(&in_reply_to)
    .bind(&references)
    .bind(c.smtp_from.trim())
    .bind(&to)
    .bind(&reply_to)
    .bind(m.subject.chars().take(300).collect::<String>())
    .bind(&body)
    .bind(if configured { "pending" } else { "failed" })
    .bind(m.purpose)
    .bind((!configured).then_some("no mail server: set one up under Company settings → Notifications"))
    .bind(mailbox.filter(|_| graph))
    .bind(&brand.email_from_name)
    .execute(&st.db)
    .await?;
    tracing::debug!(event = m.event, %id, "queued workflow mail");
    if configured {
        st.notify_wake.notify_one();
    }
    Ok(Some(id))
}

/// The usual ticket placeholders, for subjects and bodies a person wrote (a rule's mail).
pub async fn ticket_vars(st: &AppState, ticket_id: Uuid) -> Result<HashMap<&'static str, String>> {
    #[allow(clippy::type_complexity)]
    let row: Option<(i64, String, i16, String, Option<String>, Option<String>, Option<String>, String)> = sqlx::query_as(
        "SELECT t.number, t.subject, t.priority, s.name, c.name, coalesce(co.name, nullif(t.requester_name, '')), u.name, b.name
           FROM tickets t JOIN board_statuses s ON s.id = t.status_id JOIN boards b ON b.id = t.board_id
           LEFT JOIN clients c ON c.id = t.client_id LEFT JOIN contacts co ON co.id = t.contact_id LEFT JOIN users u ON u.id = t.assignee_id
          WHERE t.id = $1",
    )
    .bind(ticket_id)
    .fetch_optional(&st.db)
    .await?;
    let mut v = HashMap::new();
    if let Some((number, subject, priority, status, client, contact, owner, board)) = row {
        v.insert("ticket.number", format!("T-{number}"));
        v.insert("ticket.subject", subject);
        v.insert("ticket.priority", format!("P{priority}"));
        v.insert("ticket.status", status);
        v.insert("ticket.board", board);
        v.insert("ticket.url", format!("{}/tickets/{ticket_id}", st.cfg.public_url));
        v.insert("client.name", client.unwrap_or_default());
        let contact = contact.unwrap_or_default();
        v.insert("contact.first_name", contact.split_whitespace().next().unwrap_or_default().to_string());
        v.insert("contact.name", contact);
        v.insert("owner.name", owner.unwrap_or_else(|| "nobody".into()));
    }
    v.insert("company.name", crate::email::brand(st));
    Ok(v)
}

/// Fills `{{group.field}}` placeholders; unknown ones stay as written (as canned responses do).
pub fn render(template: &str, vars: &HashMap<&str, String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find("}}") {
            Some(end) => {
                let key = after[..end].trim();
                match vars.get(key) {
                    Some(v) => out.push_str(v),
                    None => out.push_str(&rest[start..start + 2 + end + 2]),
                }
                rest = &after[end + 2..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// The address the client hears from us at: the contact's, else whoever opened it by email.
pub async fn client_address(st: &AppState, ticket_id: Uuid) -> Result<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(nullif(co.email, ''), nullif(t.requester_email, '')) FROM tickets t LEFT JOIN contacts co ON co.id = t.contact_id
          WHERE t.id = $1",
    )
    .bind(ticket_id)
    .fetch_optional(&st.db)
    .await?
    .flatten())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders() {
        let mut v = HashMap::new();
        v.insert("ticket.number", "T-1".to_string());
        assert_eq!(render("Re {{ ticket.number }} {{x}}", &v), "Re T-1 {{x}}");
        assert_eq!(render("open {{ticket.number", &v), "open {{ticket.number");
    }
}
