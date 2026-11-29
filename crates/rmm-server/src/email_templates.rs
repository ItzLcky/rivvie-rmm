//! Email templates and who ticket mail goes to (docs/design/ticketing-revamp.md, T1).
//!
//! Every outbound ticket mail is a template: a subject and a Markdown body with
//! `{{group.field}}` variables (the canned responses' syntax). The built-in wording lives in
//! [`BUILT_IN`]; a row in `email_templates` overrides it and can be reset by deleting the row.
//! Values are Markdown-escaped before they go in, except `message`, `signature` and the
//! like that are Markdown already; the result is rendered to sanitised HTML by
//! [`crate::markdown`] and wrapped in the branded layout ([`layout`]) with a plain-text twin.
//!
//! [`send_for_ticket`] is the one entry point for "send template X about ticket T to these
//! people": status notifications ([`drain_status_mail`]), the rules, the waiting-on-client
//! sweep and approvals use it. Client-facing recipients (the contact, the CC list, plain addresses)
//! share one threaded message; each technician gets their own.

use std::collections::BTreeMap;

use anyhow::Result;
use serde::Serialize;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::state::AppState;

/// Who reads a template: `client` mail is threaded on the ticket and carries its tag; `staff`
/// mail goes to one technician.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reader {
    Client,
    Staff,
}

/// A built-in template.
pub struct BuiltIn {
    pub event: &'static str,
    pub label: &'static str,
    pub reader: Reader,
    pub subject: &'static str,
    pub body: &'static str,
    /// Variables beyond the common ones, for the editor's help.
    pub extra: &'static [&'static str],
}

/// The built-in wording. Client subjects get the ticket tag (`[T-10423]`) added when a custom
/// one leaves it out, so replies still thread.
pub const BUILT_IN: &[BuiltIn] = &[
    BuiltIn {
        event: "ticket_created",
        label: "Request received (auto-reply)",
        reader: Reader::Client,
        subject: "Re: {{ticket.subject}}",
        body: "Thanks, we've received your request and opened ticket {{ticket.number}}. We'll be in touch soon. To add anything, reply to this email.\n\n{{company.name}}",
        extra: &[],
    },
    BuiltIn {
        event: "reply",
        label: "Reply from a technician",
        reader: Reader::Client,
        subject: "{{ticket.subject}}",
        body: "{{message}}\n\n{{signature}}",
        extra: &["message", "signature"],
    },
    BuiltIn {
        event: "resolved",
        label: "Ticket resolved",
        reader: Reader::Client,
        subject: "Resolved: {{ticket.subject}}",
        body: "We've resolved ticket {{ticket.number}}: {{ticket.subject}}.\n\n{{resolution}}\n\nIf anything is still wrong, reply to this email and we'll pick it up again.\n\n{{company.name}}",
        extra: &["resolution", "message"],
    },
    BuiltIn {
        event: "closed",
        label: "Ticket closed",
        reader: Reader::Client,
        subject: "Closed: {{ticket.subject}}",
        body: "Ticket {{ticket.number}} ({{ticket.subject}}) is now closed. To raise something new, reply to this email or open a request in the portal.\n\n{{company.name}}",
        extra: &["resolution"],
    },
    BuiltIn {
        event: "waiting_reminder",
        label: "Waiting on you (reminder)",
        reader: Reader::Client,
        subject: "Waiting for your reply: {{ticket.subject}}",
        body: "Hello {{contact.first_name}},\n\nWe're waiting for your reply on ticket {{ticket.number}} ({{ticket.subject}}) before we can carry on. Reply to this email when you can.\n\n{{company.name}}",
        extra: &[],
    },
    BuiltIn {
        event: "waiting_closed",
        label: "Closed after no reply",
        reader: Reader::Client,
        subject: "Resolved: {{ticket.subject}}",
        body: "We haven't heard back on ticket {{ticket.number}} ({{ticket.subject}}), so we've resolved it. Reply to this email if you still need help and it opens again.\n\n{{company.name}}",
        extra: &[],
    },
    BuiltIn {
        event: "approval_request",
        label: "Approval requested",
        reader: Reader::Client,
        subject: "Approval needed: {{ticket.subject}}",
        body: "Hello {{approver.name}},\n\nTicket {{ticket.number}} ({{ticket.subject}}) needs your approval.\n\n{{approval.comment}}\n\n[Approve]({{approval.approve_url}}) or [Reject]({{approval.reject_url}})\n\nThe links work once and expire in 14 days.\n\n{{company.name}}",
        extra: &["approver.name", "approval.comment", "approval.approve_url", "approval.reject_url"],
    },
    BuiltIn {
        event: "approval_result",
        label: "Approval decided",
        reader: Reader::Client,
        subject: "{{approval.result}}: {{ticket.subject}}",
        body: "{{approver.name}} {{approval.result_lower}} ticket {{ticket.number}} ({{ticket.subject}}).\n\n{{approval.comment}}\n\n{{company.name}}",
        extra: &["approver.name", "approval.result", "approval.result_lower", "approval.comment"],
    },
    BuiltIn {
        event: "survey",
        label: "Satisfaction survey",
        reader: Reader::Client,
        subject: "How did we do? {{ticket.subject}}",
        body: "We've resolved ticket {{ticket.number}}: {{ticket.subject}}\n\nHow did we do? One click is enough:\n\n- Good: {{survey.good_url}}\n- Bad: {{survey.bad_url}}\n\nThanks,\n{{company.name}}",
        extra: &["survey.good_url", "survey.bad_url"],
    },
    BuiltIn {
        event: "forward",
        label: "Email to a third party",
        reader: Reader::Client,
        subject: "Fwd: {{ticket.subject}}",
        body: "{{message}}\n\n{{signature}}",
        extra: &["message", "signature"],
    },
    BuiltIn {
        event: "assigned",
        label: "Assigned to a technician",
        reader: Reader::Staff,
        subject: "[{{company.name}}] {{ticket.number}} assigned to you: {{ticket.subject}}",
        body: "{{actor.name}} assigned this ticket to you.\n\n{{ticket.number}}: {{ticket.subject}}\n\n{{ticket.url}}",
        extra: &["actor.name"],
    },
    BuiltIn {
        event: "client_message",
        label: "Client replied",
        reader: Reader::Staff,
        subject: "[{{company.name}}] {{ticket.number}} new reply: {{ticket.subject}}",
        body: "{{actor.name}} replied.\n\n{{ticket.number}}: {{ticket.subject}}\n\n{{ticket.url}}",
        extra: &["actor.name"],
    },
    BuiltIn {
        event: "mention",
        label: "Mentioned in a note",
        reader: Reader::Staff,
        subject: "[{{company.name}}] {{ticket.number}} you were mentioned: {{ticket.subject}}",
        body: "{{actor.name}} mentioned you on {{ticket.number}}: {{ticket.subject}}\n\n{{message}}\n\n{{ticket.url}}",
        extra: &["actor.name", "message"],
    },
    BuiltIn {
        event: "follow",
        label: "News on a followed ticket",
        reader: Reader::Staff,
        subject: "[{{company.name}}] {{ticket.number}} new reply: {{ticket.subject}}",
        body: "{{actor.name}} replied on a ticket you follow.\n\n{{ticket.number}}: {{ticket.subject}}\n\n{{ticket.url}}",
        extra: &["actor.name"],
    },
    BuiltIn {
        event: "follow_up",
        label: "Follow-up due",
        reader: Reader::Staff,
        subject: "[{{company.name}}] {{ticket.number}} follow-up due: {{ticket.subject}}",
        body: "The follow-up time you set has come.\n\n{{ticket.number}}: {{ticket.subject}}\n\n{{ticket.url}}",
        extra: &[],
    },
    BuiltIn {
        event: "sla_warning",
        label: "SLA warning or breach",
        reader: Reader::Staff,
        subject: "[{{company.name}}] {{ticket.number}} {{sla.summary}}: {{ticket.subject}}",
        body: "{{sla.details}}\n\n{{ticket.number}}: {{ticket.subject}}\n\n{{ticket.url}}",
        extra: &["sla.summary", "sla.details"],
    },
];

/// Variables that hold Markdown already (or a URL list) and go in as they are.
const RAW: &[&str] = &["message", "signature", "resolution", "sla.details", "approval.comment", "history"];

/// The common variables, for the editor's help.
pub const COMMON_VARS: &[&str] = &[
    "ticket.number", "ticket.subject", "ticket.status", "ticket.priority", "ticket.url", "ticket.portal_url", "contact.name", "contact.first_name",
    "contact.email", "client.name", "technician.name", "technician.first_name", "company.name",
];

pub fn built_in(event: &str) -> Option<&'static BuiltIn> {
    BUILT_IN.iter().find(|b| b.event == event)
}

/// A template in effect: the stored one, else the built-in.
#[derive(Clone, Debug, Serialize, sqlx::FromRow)]
pub struct Template {
    pub event: String,
    pub subject: String,
    pub body_md: String,
    pub enabled: bool,
}

pub async fn load(db: &sqlx::PgPool, event: &str) -> Result<Option<Template>> {
    let row: Option<Template> = sqlx::query_as("SELECT event, subject, body_md, enabled FROM email_templates WHERE event = $1")
        .bind(event)
        .fetch_optional(db)
        .await?;
    Ok(row.or_else(|| built_in(event).map(|b| Template { event: b.event.into(), subject: b.subject.into(), body_md: b.body.into(), enabled: true })))
}

pub type Vars = BTreeMap<String, String>;

/// Fills `{{name}}`: values are Markdown-escaped for a body (`markdown`), or used as they are
/// with line breaks folded for a subject. Unknown names are left out.
pub fn render(template: &str, vars: &Vars, markdown: bool) -> String {
    let mut out = String::with_capacity(template.len() + 64);
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let key = after[..end].trim();
        if let Some(v) = vars.get(key) {
            if !markdown {
                out.push_str(&v.split_whitespace().collect::<Vec<_>>().join(" "));
            } else if RAW.contains(&key) {
                out.push_str(v);
            } else {
                out.push_str(&crate::markdown::escape(v));
            }
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    if markdown {
        // An empty variable on its own line leaves no gap.
        let mut tidy = String::with_capacity(out.len());
        let mut blank = 0;
        for line in out.lines() {
            if line.trim().is_empty() {
                blank += 1;
                if blank > 1 {
                    continue;
                }
            } else {
                blank = 0;
            }
            tidy.push_str(line);
            tidy.push('\n');
        }
        tidy.trim().to_string()
    } else {
        out.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect()
    }
}

/// Plain text as Markdown that renders the same: escaped, with its line breaks kept.
pub fn plain_to_md(text: &str) -> String {
    text.trim()
        .split("\n\n")
        .map(|para| para.lines().map(crate::markdown::escape).collect::<Vec<_>>().join("\\\n"))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn first_name(name: &str) -> String {
    name.split_whitespace().next().unwrap_or_default().to_string()
}

#[derive(sqlx::FromRow)]
struct TicketCtx {
    number: i64,
    subject: String,
    client_id: Option<Uuid>,
    status_name: String,
    portal_label: String,
    priority: i16,
    resolution: String,
    contact_name: Option<String>,
    contact_email: Option<String>,
    client_name: Option<String>,
    owner_name: Option<String>,
}

/// The common variables for a ticket. `technician` is whoever acts (a reply's author), else the owner.
pub async fn ticket_vars(st: &AppState, ticket_id: Uuid, technician: Option<&str>) -> Result<Vars> {
    let c: TicketCtx = sqlx::query_as(
        "SELECT t.number, t.subject, t.client_id, s.name AS status_name, s.portal_label, t.priority, t.resolution,
                coalesce(co.name, nullif(t.requester_name, '')) AS contact_name,
                coalesce(nullif(co.email, ''), nullif(t.requester_email, '')) AS contact_email, cl.name AS client_name, u.name AS owner_name
           FROM tickets t JOIN board_statuses s ON s.id = t.status_id LEFT JOIN contacts co ON co.id = t.contact_id
           LEFT JOIN clients cl ON cl.id = t.client_id LEFT JOIN users u ON u.id = t.assignee_id WHERE t.id = $1",
    )
    .bind(ticket_id)
    .fetch_one(&st.db)
    .await?;
    let base = st.cfg.public_url.trim_end_matches('/');
    let contact = c.contact_name.unwrap_or_default();
    let tech = technician.map(str::to_string).or(c.owner_name).unwrap_or_default();
    let mut v = Vars::new();
    v.insert("ticket.number".into(), format!("T-{}", c.number));
    v.insert("ticket.tag".into(), format!("[T-{}]", c.number));
    v.insert("ticket.subject".into(), c.subject);
    v.insert("ticket.status".into(), if c.portal_label.trim().is_empty() { c.status_name } else { c.portal_label });
    v.insert("ticket.priority".into(), format!("P{}", c.priority));
    v.insert("ticket.url".into(), format!("{base}/tickets/{ticket_id}"));
    v.insert("ticket.portal_url".into(), format!("{base}/portal/tickets/{ticket_id}"));
    v.insert("resolution".into(), c.resolution);
    v.insert("contact.first_name".into(), first_name(&contact));
    v.insert("contact.name".into(), contact);
    v.insert("contact.email".into(), c.contact_email.unwrap_or_default());
    v.insert("client.name".into(), c.client_name.unwrap_or_default());
    v.insert("technician.first_name".into(), first_name(&tech));
    v.insert("technician.name".into(), tech);
    v.insert("company.name".into(), crate::email::brand(st));
    v.insert("client_id".into(), c.client_id.map(|c| c.to_string()).unwrap_or_default());
    Ok(v)
}

/// The technician and company variables alone (for signatures).
pub fn ticket_vars_minimal(st: &AppState, technician: &str) -> Vars {
    [
        ("technician.name", technician.to_string()),
        ("technician.first_name", first_name(technician)),
        ("company.name", crate::email::brand(st)),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect()
}

/// Sample variables for previews without a ticket.
pub fn sample_vars(st: &AppState) -> Vars {
    let base = st.cfg.public_url.trim_end_matches('/');
    [
        ("ticket.number", "T-10423".to_string()),
        ("ticket.tag", "[T-10423]".into()),
        ("ticket.subject", "Printer on floor 2 is offline".into()),
        ("ticket.status", "In progress".into()),
        ("ticket.priority", "P3".into()),
        ("ticket.url", format!("{base}/tickets/00000000-0000-0000-0000-000000000000")),
        ("ticket.portal_url", format!("{base}/portal/tickets/00000000-0000-0000-0000-000000000000")),
        ("contact.name", "Ann Example".into()),
        ("contact.first_name", "Ann".into()),
        ("contact.email", "ann@client.example".into()),
        ("client.name", "Client Example Ltd".into()),
        ("technician.name", "Sam Technician".into()),
        ("technician.first_name", "Sam".into()),
        ("company.name", crate::email::brand(st)),
        ("message", "Could you **restart** the printer and tell us what the display shows?".into()),
        ("signature", "Sam Technician".into()),
        ("resolution", "Replaced the toner and cleared the queue.".into()),
        ("actor.name", "Sam Technician".into()),
        ("sla.summary", "SLA warning".into()),
        ("sla.details", "Resolution: 75% of the time used".into()),
        ("approver.name", "Ann Example".into()),
        ("approval.comment", "".into()),
        ("approval.approve_url", format!("{base}/approve/sample")),
        ("approval.reject_url", format!("{base}/approve/sample?reject=1")),
        ("approval.result", "Approved".into()),
        ("approval.result_lower", "approved".into()),
        ("survey.good_url", format!("{base}/feedback/sample?rating=good")),
        ("survey.bad_url", format!("{base}/feedback/sample?rating=bad")),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect()
}

// ---------------------------------------------------------------------------
// The layout
// ---------------------------------------------------------------------------

/// A message ready for the outbox.
#[derive(Debug, Default, Clone, Serialize)]
pub struct Rendered {
    pub subject: String,
    pub text: String,
    pub html: String,
    /// Whether the layout shows the logo (`cid:brand-logo`).
    #[serde(skip)]
    pub logo: bool,
}

/// One earlier message shown under a reply.
pub struct Earlier {
    pub author: String,
    pub at: chrono::DateTime<chrono::Utc>,
    pub body: String,
    pub markdown: bool,
}

/// What goes around a rendered body.
pub struct Frame<'a> {
    pub client_id: Option<Uuid>,
    pub ticket_id: Option<Uuid>,
    /// Client mail: our reply marker on top and the "Ticket T-…" line at the bottom.
    pub marker: Option<(i64, &'a str)>,
    pub history: &'a [Earlier],
    pub logo: bool,
}

fn hex_color(c: Option<&str>) -> String {
    match c {
        Some(c) if c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit()) => c.to_string(),
        _ => "#2563eb".into(),
    }
}

/// Renders a template body (Markdown) into text and branded HTML.
pub fn layout(st: &AppState, subject: String, body_md: &str, f: &Frame<'_>) -> Rendered {
    let base = st.cfg.public_url.clone();
    let brand = crate::branding::resolve(st, f.client_id);
    let body = crate::markdown::to_html(body_md, f.ticket_id, &base);
    let accent = hex_color(brand.accent.as_deref());
    let footer = brand.email_footer.as_deref().map(str::trim).filter(|s| !s.is_empty());

    let mut text = String::new();
    let mut html = String::from(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"></head>\
         <body style=\"margin:0;padding:0;background:#f4f5f7\">\
         <div style=\"max-width:640px;margin:0 auto;padding:16px;font-family:-apple-system,'Segoe UI',Roboto,Helvetica,Arial,sans-serif;font-size:14px;line-height:1.5;color:#1f2328\">",
    );
    if f.marker.is_some() {
        text.push_str(crate::email::REPLY_MARKER);
        text.push_str("\n\n");
        html.push_str(&format!("<p style=\"color:#8b949e;font-size:11px;margin:0 0 8px\">{}</p>", crate::markdown::esc(crate::email::REPLY_MARKER)));
    }
    html.push_str(&format!("<div style=\"background:#ffffff;border-top:4px solid {accent};border-radius:6px;padding:20px 24px\">"));
    if f.logo {
        html.push_str("<p style=\"margin:0 0 16px\"><img src=\"cid:brand-logo\" alt=\"\" style=\"max-height:40px;max-width:200px\"></p>");
    }
    html.push_str("<div>");
    html.push_str(&body.html);
    html.push_str("</div></div>");
    text.push_str(&crate::markdown::html_to_text(&body.html, false));
    text.push('\n');

    if !f.history.is_empty() {
        html.push_str("<div style=\"margin-top:16px;padding:0 8px;color:#57606a\">");
        for e in f.history {
            let when = e.at.format("%-d %b %Y %H:%M UTC");
            let inner = if e.markdown { crate::markdown::to_html(&e.body, None, &base).html } else { crate::markdown::text_to_html(&e.body) };
            html.push_str(&format!(
                "<p style=\"margin:12px 0 4px;font-size:12px\"><strong>{}</strong> wrote on {when}:</p>\
                 <blockquote style=\"margin:0;padding:0 0 0 12px;border-left:3px solid #d0d7de\">{inner}</blockquote>",
                crate::markdown::esc(&e.author)
            ));
            let plain = if e.markdown { crate::markdown::to_text(&e.body) } else { e.body.trim().to_string() };
            text.push_str(&format!("\nOn {when}, {} wrote:\n", e.author));
            for l in plain.lines() {
                text.push_str("> ");
                text.push_str(l);
                text.push('\n');
            }
        }
        html.push_str("</div>");
    }
    if let Some((n, subj)) = f.marker {
        let line = format!("Ticket T-{n}: {subj}. Reply to this email to add to it.");
        text.push_str(&format!("\n--\n{line}\n"));
        html.push_str(&format!("<p style=\"color:#8b949e;font-size:12px;margin:16px 8px 0\">{}</p>", crate::markdown::esc(&line)));
    }
    if let Some(ft) = footer {
        text.push_str(&format!("\n-- \n{ft}\n"));
        html.push_str(&format!("<p style=\"color:#8b949e;font-size:12px;margin:8px 8px 0;white-space:pre-wrap\">{}</p>", crate::markdown::esc(ft)));
    }
    html.push_str("</div></body></html>");
    Rendered { subject, text, html, logo: f.logo }
}

/// Renders template `t` with `vars` for a ticket's mail: subject (with the ticket tag for
/// client mail), text and HTML.
pub fn compose(st: &AppState, t: &Template, reader: Reader, vars: &Vars, f: &Frame<'_>) -> Rendered {
    let mut subject = render(&t.subject, vars, false);
    if reader == Reader::Client
        && let Some(tag) = vars.get("ticket.tag")
        && !subject.contains(tag.as_str())
    {
        subject = format!("{subject} {tag}");
    }
    let body = render(&t.body_md, vars, true);
    layout(st, subject, &body, f)
}

pub fn reader_of(event: &str) -> Reader {
    built_in(event).map(|b| b.reader).unwrap_or(Reader::Client)
}

// ---------------------------------------------------------------------------
// Recipients
// ---------------------------------------------------------------------------

/// The people a status notification or a rule addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Audience {
    Contact,
    Cc,
    Owner,
    Resources,
    Team,
    Followers,
}

impl Audience {
    pub const ALL: [Audience; 6] = [Audience::Contact, Audience::Cc, Audience::Owner, Audience::Resources, Audience::Team, Audience::Followers];

    pub fn as_str(self) -> &'static str {
        match self {
            Audience::Contact => "contact",
            Audience::Cc => "cc",
            Audience::Owner => "owner",
            Audience::Resources => "resources",
            Audience::Team => "team",
            Audience::Followers => "followers",
        }
    }

    pub fn parse(s: &str) -> Option<Audience> {
        Audience::ALL.into_iter().find(|a| a.as_str() == s)
    }
}

/// Someone to send a ticket's template to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recipient {
    Audience(Audience),
    /// Any address (a vendor, an approver): gets the client message.
    Address(String),
    /// One technician.
    User(Uuid),
}

/// A ticket's people, as [`plan`] needs them.
#[derive(Default, Debug)]
pub struct People {
    pub contact: Option<String>,
    pub cc: Vec<String>,
    pub owner: Option<Uuid>,
    pub resources: Vec<Uuid>,
    pub team: Vec<Uuid>,
    pub followers: Vec<Uuid>,
    /// Our own mailbox and sender addresses: never mailed.
    pub own: Vec<String>,
}

/// Where one template goes: the client message's To and Cc, and the technicians.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Plan {
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub staff: Vec<Uuid>,
}

/// Works out the recipients: addresses lowercased and deduplicated (an address in To isn't
/// copied again), our own addresses dropped, technicians once each. With no To, the CC list
/// moves up so the message still has a main recipient.
pub fn plan(p: &People, wanted: &[Recipient]) -> Plan {
    let mut out = Plan::default();
    let norm = |a: &str| a.trim().to_ascii_lowercase();
    let add_staff = |out: &mut Plan, ids: &[Uuid]| {
        for id in ids {
            if !out.staff.contains(id) {
                out.staff.push(*id);
            }
        }
    };
    for r in wanted {
        match r {
            Recipient::Audience(Audience::Contact) => out.to.extend(p.contact.iter().map(|a| norm(a))),
            Recipient::Audience(Audience::Cc) => out.cc.extend(p.cc.iter().map(|a| norm(a))),
            Recipient::Address(a) => out.to.push(norm(a)),
            Recipient::Audience(Audience::Owner) => add_staff(&mut out, &p.owner.into_iter().collect::<Vec<_>>()),
            Recipient::Audience(Audience::Resources) => add_staff(&mut out, &p.resources),
            Recipient::Audience(Audience::Team) => add_staff(&mut out, &p.team),
            Recipient::Audience(Audience::Followers) => add_staff(&mut out, &p.followers),
            Recipient::User(u) => add_staff(&mut out, &[*u]),
        }
    }
    let own: Vec<String> = p.own.iter().map(|a| norm(a)).collect();
    let mut seen: Vec<String> = vec![];
    out.to.retain(|a| {
        let keep = !a.is_empty() && a.contains('@') && !own.contains(a) && !seen.contains(a);
        if keep {
            seen.push(a.clone());
        }
        keep
    });
    out.cc.retain(|a| {
        let keep = !a.is_empty() && a.contains('@') && !own.contains(a) && !seen.contains(a);
        if keep {
            seen.push(a.clone());
        }
        keep
    });
    if out.to.is_empty() && !out.cc.is_empty() {
        out.to = std::mem::take(&mut out.cc);
    }
    out
}

/// Loads a ticket's people. Inactive technicians are left out.
pub async fn people(st: &AppState, ticket_id: Uuid) -> Result<People> {
    let (contact, cc, owner, team, board): (Option<String>, Vec<String>, Option<Uuid>, Option<Uuid>, Uuid) = sqlx::query_as(
        "SELECT coalesce(nullif(co.email, ''), nullif(t.requester_email, '')), t.cc, t.assignee_id, t.team_id, t.board_id
           FROM tickets t LEFT JOIN contacts co ON co.id = t.contact_id WHERE t.id = $1",
    )
    .bind(ticket_id)
    .fetch_one(&st.db)
    .await?;
    // Active staff who may see the ticket's board (a restricted board leaves out the rest).
    let active = format!(
        "SELECT id FROM users WHERE NOT disabled AND id = ANY($1) AND {}",
        crate::api::tickets::board_visible_to("$2", "id")
    );
    let active = active.as_str();
    let resources: Vec<Uuid> = sqlx::query_scalar("SELECT user_id FROM ticket_assignees WHERE ticket_id = $1").bind(ticket_id).fetch_all(&st.db).await?;
    let followers: Vec<Uuid> = sqlx::query_scalar("SELECT user_id FROM ticket_followers WHERE ticket_id = $1").bind(ticket_id).fetch_all(&st.db).await?;
    let team: Vec<Uuid> = match team {
        Some(t) => sqlx::query_scalar("SELECT user_id FROM team_members WHERE team_id = $1").bind(t).fetch_all(&st.db).await.unwrap_or_default(),
        None => vec![],
    };
    let keep = |ids: Vec<Uuid>| async move { sqlx::query_scalar::<_, Uuid>(sqlx::AssertSqlSafe(active)).bind(&ids).bind(board).fetch_all(&st.db).await };
    let mut own: Vec<String> = sqlx::query_scalar("SELECT lower(address) FROM mailboxes").fetch_all(&st.db).await?;
    if let Ok(m) = st.company().smtp_from.parse::<lettre::message::Mailbox>() {
        own.push(m.email.to_string().to_ascii_lowercase());
    }
    let owner = match owner {
        Some(o) => keep(vec![o]).await?.first().copied(),
        None => None,
    };
    Ok(People { contact, cc, owner, resources: keep(resources).await?, team: keep(team).await?, followers: keep(followers).await?, own })
}

// ---------------------------------------------------------------------------
// Sending
// ---------------------------------------------------------------------------

/// Sends template `event` about a ticket to `to`, with `extra` variables on top of the
/// ticket's own (`ticket.*`, `contact.*`, `client.*`, `technician.*`, `company.*`). Client
/// recipients share one message threaded on the ticket (the contact and addresses in To, the
/// CC list in Cc); each technician gets their own copy if their notification preferences let
/// email through (`pref` is the preference event, e.g. `ticket_follow`; `None` always sends).
/// A disabled template sends nothing. `purpose` is recorded on `email_messages` (`status`,
/// `reminder`, `approval`, …). Returns the queued message ids.
///
/// The rules and approvals use it: e.g. an approval request is
/// `send_for_ticket(st, t, "approval_request", &[Recipient::Address(a)], &vars, "approval", None)`
/// with `approver.name`, `approval.approve_url` and `approval.reject_url` in `vars`.
pub async fn send_for_ticket(
    st: &AppState,
    ticket_id: Uuid,
    event: &str,
    to: &[Recipient],
    extra: &Vars,
    purpose: &str,
    pref: Option<&str>,
) -> Result<Vec<Uuid>> {
    let Some(t) = load(&st.db, event).await? else { anyhow::bail!("no template {event}") };
    send_template_for_ticket(st, ticket_id, &t, to, extra, purpose, pref).await
}

/// [`send_for_ticket`] with a template in hand: a stored one, or wording a person wrote (a
/// rule's own mail, event `rule`).
pub async fn send_template_for_ticket(
    st: &AppState,
    ticket_id: Uuid,
    t: &Template,
    to: &[Recipient],
    extra: &Vars,
    purpose: &str,
    pref: Option<&str>,
) -> Result<Vec<Uuid>> {
    if !t.enabled {
        return Ok(vec![]);
    }
    let people = people(st, ticket_id).await?;
    let p = plan(&people, to);
    let mut vars = ticket_vars(st, ticket_id, extra.get("technician.name").map(String::as_str)).await?;
    vars.extend(extra.iter().map(|(k, v)| (k.clone(), v.clone())));
    let mut ids = vec![];
    if !p.to.is_empty() {
        let m = crate::email::ClientMail { to: p.to, cc: p.cc, bcc: vec![], event_id: None, purpose, answer: None, history: false };
        if let Some(id) = crate::email::queue_client_template(st, ticket_id, t, &vars, m).await? {
            ids.push(id);
        }
    }
    for user in p.staff {
        if let Some(id) = crate::email::queue_staff_template(st, ticket_id, user, t, &vars, purpose, pref).await? {
            ids.push(id);
        }
    }
    Ok(ids)
}

// ---------------------------------------------------------------------------
// Status notifications
// ---------------------------------------------------------------------------

/// Called by `tickets::set_status` in the changing transaction: if entering the status mails
/// anyone, remember to (the outbox worker sends it after the commit).
pub async fn status_entered(db: &mut PgConnection, ticket_id: Uuid, status_id: Uuid) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO ticket_status_mail (ticket_id, status_id)
         SELECT $1, $2 WHERE EXISTS (SELECT 1 FROM board_status_notifications WHERE status_id = $2)",
    )
    .bind(ticket_id)
    .bind(status_id)
    .execute(&mut *db)
    .await?;
    Ok(())
}

/// The client-facing audiences of status mail still owed on a ticket are covered already
/// (a reply went out in the same step).
pub async fn status_mail_covered(db: &mut PgConnection, ticket_id: Uuid) -> sqlx::Result<()> {
    sqlx::query("UPDATE ticket_status_mail SET skip = ARRAY['contact', 'cc'] WHERE ticket_id = $1").bind(ticket_id).execute(&mut *db).await?;
    Ok(())
}

/// Sends the status notifications owed. Returns how many status changes it handled.
pub async fn drain_status_mail(st: &AppState) -> Result<usize> {
    let due: Vec<(Uuid, Uuid, Vec<String>)> = sqlx::query_as(
        "DELETE FROM ticket_status_mail WHERE id IN (SELECT id FROM ticket_status_mail ORDER BY id LIMIT 50 FOR UPDATE SKIP LOCKED)
         RETURNING ticket_id, status_id, skip",
    )
    .fetch_all(&st.db)
    .await?;
    for (ticket, status, skip) in &due {
        // Moved on again before we got to it: say nothing about a status it's no longer in.
        let current: Option<Uuid> = sqlx::query_scalar("SELECT status_id FROM tickets WHERE id = $1").bind(ticket).fetch_optional(&st.db).await?;
        if current != Some(*status) {
            continue;
        }
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT audience, template_event FROM board_status_notifications WHERE status_id = $1 ORDER BY template_event, audience")
                .bind(status)
                .fetch_all(&st.db)
                .await?;
        let mut by_template: BTreeMap<String, Vec<Recipient>> = BTreeMap::new();
        for (aud, tpl) in rows {
            if skip.contains(&aud) {
                continue;
            }
            if let Some(a) = Audience::parse(&aud) {
                by_template.entry(tpl).or_default().push(Recipient::Audience(a));
            }
        }
        for (tpl, to) in by_template {
            if let Err(e) = send_for_ticket(st, *ticket, &tpl, &to, &Vars::new(), "status", Some("ticket_follow")).await {
                tracing::warn!(%ticket, template = %tpl, "status notification: {e:#}");
            }
        }
    }
    Ok(due.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars() -> Vars {
        [
            ("ticket.number", "T-10001"),
            ("ticket.tag", "[T-10001]"),
            ("ticket.subject", "Printer [urgent](javascript:x)"),
            ("contact.first_name", "Ann *Bold*"),
            ("message", "Please **restart** it."),
            ("company.name", "Acme"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
    }

    #[test]
    fn renders_and_escapes() {
        let v = vars();
        let body = render("Hi {{contact.first_name}},\n\n{{message}}\n\n{{nope}}\n\n{{ company.name }}", &v, true);
        assert!(body.contains("Ann \\*Bold\\*"), "{body}");
        assert!(body.contains("Please **restart** it."), "message stays Markdown: {body}");
        assert!(!body.contains("nope"), "unknown variables are left out: {body}");
        assert!(!body.contains("\n\n\n"), "{body}");
        let html = crate::markdown::to_html(&render("{{ticket.subject}}", &v, true), None, "").html;
        assert!(!html.contains("<a"), "a subject can't become a link: {html}");
        // Subjects are plain.
        assert_eq!(render("Re: {{ticket.subject}}\n{{contact.first_name}}", &v, false), "Re: Printer [urgent](javascript:x) Ann *Bold*");
    }

    #[test]
    fn every_builtin_is_complete() {
        for b in BUILT_IN {
            assert!(!b.subject.is_empty() && !b.body.is_empty(), "{}", b.event);
        }
        // The migration's CHECK lists the same events.
        let sql = include_str!("../migrations/0054_ticket_comms.sql");
        for b in BUILT_IN {
            assert!(sql.contains(&format!("'{}'", b.event)), "{} in 0054", b.event);
        }
    }

    #[test]
    fn plain_text_keeps_its_lines() {
        let md = plain_to_md("Line one\nline *two*\n\nNew paragraph");
        let html = crate::markdown::to_html(&md, None, "").html;
        assert!(html.contains("Line one<br") && html.contains("line *two*") && html.contains("<p>New paragraph</p>"), "{html}");
    }

    #[test]
    fn plans_recipients() {
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let p = People {
            contact: Some("Ann@Client.example".into()),
            cc: vec!["carol@client.example".into(), "ann@client.example".into(), "help@msp.example".into()],
            owner: Some(a),
            resources: vec![a, b],
            team: vec![],
            followers: vec![b],
            own: vec!["help@msp.example".into()],
        };
        let all = [
            Recipient::Audience(Audience::Contact),
            Recipient::Audience(Audience::Cc),
            Recipient::Audience(Audience::Owner),
            Recipient::Audience(Audience::Resources),
            Recipient::Audience(Audience::Followers),
            Recipient::Address("vendor@parts.example".into()),
        ];
        let got = plan(&p, &all);
        assert_eq!(got.to, vec!["ann@client.example", "vendor@parts.example"]);
        assert_eq!(got.cc, vec!["carol@client.example"], "the contact isn't copied twice, our mailbox never");
        assert_eq!(got.staff, vec![a, b]);
        // CC only, without a contact: the copies become the recipients.
        let got = plan(&People { cc: vec!["carol@client.example".into()], ..Default::default() }, &[Recipient::Audience(Audience::Contact), Recipient::Audience(Audience::Cc)]);
        assert_eq!((got.to, got.cc), (vec!["carol@client.example".to_string()], vec![]));
        // Nobody: nothing.
        assert_eq!(plan(&People::default(), &[Recipient::Audience(Audience::Contact)]), Plan::default());
    }
}
