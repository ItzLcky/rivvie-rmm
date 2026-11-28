//! Ticket rules: a trigger, conditions over the ticket, and actions (docs/design/ticketing-revamp.md, T3).
//!
//! The write paths call [`fire`] after they commit (a new ticket, a person's changes, a reply,
//! a client's message, an approval decision); inbound mail calls [`parse_email`] before the
//! message is filed (to drop it or file it to triage) and [`email_filed`] after. The sweeper
//! ([`run`]) evaluates the time triggers every minute and does the board's waiting-on-client
//! reminders, resolved → closed, recurring tickets and the run log's pruning.
//!
//! Safety: a rule's actions write through the ticket functions directly, never through the
//! paths that fire rules, and [`fire`] does nothing inside a rule run (depth 1), so rules can't
//! trigger rules. Every action is recorded on the timeline as a `rule` event naming the rule,
//! and every run (or failure) in `ticket_rule_runs`. Regular expressions are limited in size
//! and only ever see the first 64 KiB of a text; the engine (`regex-lite`) runs in linear time,
//! so neither can take long. Webhook actions queue a delivery to an existing subscription,
//! which the webhook sender delivers with its own checks.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration as StdDuration;

use anyhow::{Context, bail};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, PgConnection};
use tracing::warn;
use uuid::Uuid;

use crate::auth::{Role, User};
use crate::error::{ApiError, ApiResult};
use crate::sla::Calendar;
use crate::state::AppState;
use crate::ticket_mail::{self, Mail};
use crate::tickets::{self, Author, NewTicket};

pub const TRIGGERS: &[&str] = &["created", "updated", "client_replied", "staff_replied", "email_received", "time", "approval_decided"];
pub const TIME_KINDS: &[&str] = &["in_status", "no_staff_reply", "no_client_reply", "due_in", "sla_percent", "unassigned"];
/// Fields an `updated` rule can wait for: the `field` of the `change` events.
pub const CHANGE_FIELDS: &[&str] = &[
    "subject", "client", "site", "contact", "board", "status", "priority", "type", "assignee", "team", "category", "parent", "due",
    "follow_up", "estimate", "contract", "billing", "cc",
];
/// Texts longer than this are cut before matching.
const MAX_TEXT: usize = 64 * 1024;
const MAX_PATTERN: usize = 300;
const MAX_CONDITIONS: usize = 50;
const MAX_ACTIONS: usize = 20;

tokio::task_local! {
    /// Set while a rule runs: [`fire`] does nothing then.
    static IN_RULE: ();
}

// ---------------------------------------------------------------------------
// Triggers
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub enum Trigger {
    /// A new ticket (any source). Also applies the board's default pool and asks for approval
    /// when the type needs it.
    Created,
    /// A person changed fields: the changes are the `change` events after this instant (the
    /// ticket's `updated_at` before the change).
    Updated(DateTime<Utc>),
    /// A technician wrote on the ticket: a public reply runs `staff_replied`, and any fields
    /// changed in the same step run `updated`.
    Replied { public: bool, since: DateTime<Utc> },
    /// The client wrote (by email or in the portal).
    ClientReplied,
    /// Someone approved or rejected.
    ApprovalDecided,
}

/// Runs the rules for `trigger` on the ticket. Call after the change committed; errors are
/// logged (a rule never fails the request that set it off).
pub async fn fire(st: &AppState, ticket_id: Uuid, trigger: Trigger) {
    if IN_RULE.try_with(|_| ()).is_ok() {
        return;
    }
    if let Err(e) = IN_RULE.scope((), fire_inner(st, ticket_id, trigger)).await {
        warn!(ticket = %ticket_id, ?trigger, "ticket rules: {e:#}");
    }
}

async fn fire_inner(st: &AppState, id: Uuid, trigger: Trigger) -> anyhow::Result<()> {
    let mut changed = false;
    match trigger {
        Trigger::Created => {
            changed |= on_created(st, id).await?;
            changed |= run_trigger(st, id, "created", &[]).await?;
        }
        Trigger::Updated(since) => {
            let fields = changed_fields(st, id, since).await?;
            if !fields.is_empty() {
                changed |= run_trigger(st, id, "updated", &fields).await?;
            }
        }
        Trigger::Replied { public, since } => {
            if public {
                changed |= run_trigger(st, id, "staff_replied", &[]).await?;
            }
            let fields = changed_fields(st, id, since).await?;
            if !fields.is_empty() {
                changed |= run_trigger(st, id, "updated", &fields).await?;
            }
        }
        Trigger::ClientReplied => changed |= run_trigger(st, id, "client_replied", &[]).await?,
        Trigger::ApprovalDecided => changed |= run_trigger(st, id, "approval_decided", &[]).await?,
    }
    if changed {
        tickets::announce(st, id).await;
    }
    Ok(())
}

/// The fields people changed since `since`.
async fn changed_fields(st: &AppState, id: Uuid, since: DateTime<Utc>) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar(
        "SELECT DISTINCT data ->> 'field' FROM ticket_events
          WHERE ticket_id = $1 AND kind = 'change' AND created_at > $2 AND author_id IS NOT NULL AND data ? 'field'",
    )
    .bind(id)
    .bind(since)
    .fetch_all(&st.db)
    .await
}

/// A new ticket: an owner from the board's default pool, and the approval its type asks for.
async fn on_created(st: &AppState, id: Uuid) -> anyhow::Result<bool> {
    #[allow(clippy::type_complexity)]
    let row: Option<(Option<Uuid>, Option<Uuid>, Option<Uuid>, bool)> = sqlx::query_as(
        "SELECT b.default_pool_id, t.assignee_id, t.client_id, coalesce(ty.requires_approval, false)
           FROM tickets t JOIN boards b ON b.id = t.board_id LEFT JOIN ticket_types ty ON ty.id = t.type_id WHERE t.id = $1",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?;
    let Some((pool, assignee, client, needs_approval)) = row else { return Ok(false) };
    let mut changed = false;
    if let (Some(pool), None) = (pool, assignee) {
        changed |= assign_from_pool(st, id, pool, client).await?.is_some();
    }
    if needs_approval {
        crate::ticket_approvals::auto_request(st, id).await?;
        changed = true;
    }
    Ok(changed)
}

/// Gives an unassigned ticket an owner from `pool` (its own transaction); records it and tells
/// them. Returns who, if anyone could take it.
pub async fn assign_from_pool(st: &AppState, id: Uuid, pool: Uuid, client: Option<Uuid>) -> anyhow::Result<Option<Uuid>> {
    let mut tx = st.db.begin().await?;
    let locked: Option<Option<Uuid>> =
        sqlx::query_scalar("SELECT assignee_id FROM tickets WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?;
    if !matches!(locked, Some(None)) {
        return Ok(None);
    }
    let Some(user) = crate::ticket_pools::pick(st, &mut tx, pool, client).await? else { return Ok(None) };
    let (name, pool_name): (String, String) = sqlx::query_as("SELECT (SELECT name FROM users WHERE id = $1), (SELECT name FROM assignment_pools WHERE id = $2)")
        .bind(user)
        .bind(pool)
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query("UPDATE tickets SET assignee_id = $2 WHERE id = $1").bind(id).bind(user).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM ticket_assignees WHERE ticket_id = $1 AND user_id = $2").bind(id).bind(user).execute(&mut *tx).await?;
    tickets::add_event(
        &mut tx,
        id,
        "change",
        false,
        &Author::system(&format!("Pool: {pool_name}")),
        "",
        json!({ "field": "assignee", "from": null, "to": name, "pool_id": pool }),
    )
    .await?;
    tx.commit().await?;
    if let Err(e) = crate::email::queue_assigned(st, id, user, &format!("The {pool_name} pool")).await {
        warn!(ticket = %id, "queueing assignment email: {e:#}");
    }
    Ok(Some(user))
}

// ---------------------------------------------------------------------------
// Rules as stored
// ---------------------------------------------------------------------------

/// A group of conditions: all or any of its items.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Group {
    #[serde(rename = "match", default = "all")]
    pub mode: String,
    pub items: Vec<Item>,
}

impl Default for Group {
    fn default() -> Self {
        Group { mode: all(), items: vec![] }
    }
}

fn all() -> String {
    "all".into()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum Item {
    Cond(Cond),
    Group(Group),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Cond {
    pub field: String,
    pub op: String,
    #[serde(default)]
    pub value: Value,
    /// For `custom`: the field's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// A time trigger: how long the clock has run before the rule fires.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct TimeCfg {
    pub kind: String,
    /// For every kind but `sla_percent`. For `due_in`: this long before the due date.
    #[serde(default)]
    pub minutes: i64,
    /// For `sla_percent`: this share of the time to resolve used.
    #[serde(default)]
    pub percent: i64,
    /// Count business hours only (the calendar below, else the ticket's SLA calendar).
    #[serde(default)]
    pub business: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calendar_id: Option<Uuid>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    SetBoard { board_id: Uuid },
    SetStatus { status_id: Uuid },
    SetType { #[serde(default)] type_id: Option<Uuid> },
    SetCategory { #[serde(default)] category_id: Option<Uuid> },
    /// A priority, or a step from the current one (-1: one level more urgent).
    SetPriority { #[serde(default)] priority: Option<i16>, #[serde(default)] step: Option<i16> },
    SetOwner { #[serde(default)] user_id: Option<Uuid> },
    SetTeam { #[serde(default)] team_id: Option<Uuid> },
    /// Due this many hours from now (business hours on the ticket's SLA calendar).
    SetDue { hours: i32, #[serde(default)] business: bool },
    AddTags { tag_ids: Vec<Uuid> },
    /// A ticket custom field, by name.
    SetField { name: String, value: Value },
    AssignPool { pool_id: Uuid },
    AddResources { user_ids: Vec<Uuid> },
    AddFollowers { user_ids: Vec<Uuid> },
    AddNote { body: String },
    /// To `contact`, `owner`, `team` or `address`.
    SendMail { to: String, #[serde(default)] address: String, subject: String, body: String },
    NotifyChannel { channel_id: Uuid, #[serde(default)] message: String },
    PageOncall { policy_id: Uuid },
    /// Adds the template's checklist.
    ApplyTemplate { template_id: Uuid },
    CreateChild { subject: String, #[serde(default)] body: String },
    /// Links the client's agents whose host name is in the subject.
    LinkAgents,
    Webhook { subscription_id: Uuid },
    /// email_received only: don't file the message.
    Drop,
    /// email_received only: file it without a client.
    Triage,
}

impl Action {
    fn kind(&self) -> &'static str {
        match self {
            Action::SetBoard { .. } => "set_board",
            Action::SetStatus { .. } => "set_status",
            Action::SetType { .. } => "set_type",
            Action::SetCategory { .. } => "set_category",
            Action::SetPriority { .. } => "set_priority",
            Action::SetOwner { .. } => "set_owner",
            Action::SetTeam { .. } => "set_team",
            Action::SetDue { .. } => "set_due",
            Action::AddTags { .. } => "add_tags",
            Action::SetField { .. } => "set_field",
            Action::AssignPool { .. } => "assign_pool",
            Action::AddResources { .. } => "add_resources",
            Action::AddFollowers { .. } => "add_followers",
            Action::AddNote { .. } => "add_note",
            Action::SendMail { .. } => "send_mail",
            Action::NotifyChannel { .. } => "notify_channel",
            Action::PageOncall { .. } => "page_oncall",
            Action::ApplyTemplate { .. } => "apply_template",
            Action::CreateChild { .. } => "create_child",
            Action::LinkAgents => "link_agents",
            Action::Webhook { .. } => "webhook",
            Action::Drop => "drop",
            Action::Triage => "triage",
        }
    }
}

/// A rule ready to run.
#[derive(Clone, Debug)]
pub struct Rule {
    pub id: Uuid,
    pub name: String,
    pub time: Option<TimeCfg>,
    /// `updated`: the fields it waits for (empty: any).
    pub fields: Vec<String>,
    pub conditions: Group,
    pub actions: Vec<Action>,
    pub stop: bool,
    pub board_ids: Vec<Uuid>,
}

impl Rule {
    fn on_board(&self, board: Option<Uuid>) -> bool {
        self.board_ids.is_empty() || board.is_some_and(|b| self.board_ids.contains(&b))
    }
}

#[derive(sqlx::FromRow)]
struct RuleRow {
    id: Uuid,
    name: String,
    trigger: String,
    trigger_config: Value,
    conditions: Value,
    actions: Value,
    stop: bool,
    board_ids: Vec<Uuid>,
}

impl RuleRow {
    fn parse(self) -> Result<Rule, String> {
        let (time, fields) = parse_config(&self.trigger, &self.trigger_config)?;
        Ok(Rule {
            id: self.id,
            name: self.name,
            time,
            fields,
            conditions: serde_json::from_value(self.conditions).map_err(|e| format!("conditions: {e}"))?,
            actions: serde_json::from_value(self.actions).map_err(|e| format!("actions: {e}"))?,
            stop: self.stop,
            board_ids: self.board_ids,
        })
    }
}

/// The trigger's settings: a time trigger's clock, or the fields an `updated` rule waits for.
pub fn parse_config(trigger: &str, cfg: &Value) -> Result<(Option<TimeCfg>, Vec<String>), String> {
    match trigger {
        "time" => {
            let t: TimeCfg = serde_json::from_value(cfg.clone()).map_err(|e| format!("time trigger: {e}"))?;
            Ok((Some(t), vec![]))
        }
        "updated" => {
            let fields: Vec<String> = match cfg.get("fields") {
                None | Some(Value::Null) => vec![],
                Some(v) => serde_json::from_value(v.clone()).map_err(|_| "fields must be a list of field names".to_string())?,
            };
            Ok((None, fields))
        }
        _ => Ok((None, vec![])),
    }
}

/// Enabled rules of one trigger, in order. Rules that no longer parse are skipped (and logged).
pub async fn load_rules(db: &sqlx::PgPool, trigger: &str) -> sqlx::Result<Vec<Rule>> {
    let rows: Vec<RuleRow> = sqlx::query_as(
        "SELECT id, name, trigger, trigger_config, conditions, actions, stop, board_ids FROM ticket_rules
          WHERE enabled AND trigger = $1 ORDER BY position, lower(name), id",
    )
    .bind(trigger)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            let id = r.id;
            r.parse().map_err(|e| warn!(rule = %id, "skipping a rule that doesn't parse: {e}")).ok()
        })
        .collect())
}

// ---------------------------------------------------------------------------
// Validation (the settings API)
// ---------------------------------------------------------------------------

const ID_OPS: &[&str] = &["is", "is_not", "in", "not_in", "set", "not_set"];
const STR_OPS: &[&str] = &["is", "is_not", "in", "not_in"];
const NUM_OPS: &[&str] = &["is", "is_not", "in", "not_in", "gte", "lte"];
const BOOL_OPS: &[&str] = &["is"];
const TEXT_OPS: &[&str] = &["contains", "not_contains", "is", "starts_with", "ends_with", "matches", "regex", "set", "not_set"];
const TAG_OPS: &[&str] = &["has", "not_has"];
const CUSTOM_OPS: &[&str] = &["is", "is_not", "contains", "gte", "lte", "set", "not_set"];
const HOURS_OPS: &[&str] = &["in", "out"];

/// Fields a condition can test, with their operators.
pub const FIELDS: &[(&str, &[&str])] = &[
    ("board", ID_OPS),
    ("status", ID_OPS),
    ("status_category", STR_OPS),
    ("type", ID_OPS),
    ("category", ID_OPS),
    ("priority", NUM_OPS),
    ("source", STR_OPS),
    ("client", ID_OPS),
    ("site", ID_OPS),
    ("contact", ID_OPS),
    ("contact_vip", BOOL_OPS),
    ("owner", ID_OPS),
    ("team", ID_OPS),
    ("mailbox", ID_OPS),
    ("subject", TEXT_OPS),
    ("body", TEXT_OPS),
    ("sender", TEXT_OPS),
    ("recipient", TEXT_OPS),
    ("tag", TAG_OPS),
    ("custom", CUSTOM_OPS),
    ("business_hours", HOURS_OPS),
    ("approval", STR_OPS),
];

pub fn compile_regex(p: &str) -> Result<regex_lite::Regex, String> {
    if p.chars().count() > MAX_PATTERN {
        return Err(format!("a pattern is at most {MAX_PATTERN} characters"));
    }
    regex_lite::RegexBuilder::new(p).size_limit(1 << 20).nest_limit(50).build().map_err(|e| format!("bad pattern {p}: {e}"))
}

fn ids_of(v: &Value) -> Option<Vec<Uuid>> {
    match v {
        Value::String(s) => s.parse().ok().map(|u| vec![u]),
        Value::Array(a) => a.iter().map(|x| x.as_str().and_then(|s| s.parse().ok())).collect(),
        _ => None,
    }
}

fn check_cond(c: &Cond) -> Result<(), String> {
    let Some((_, ops)) = FIELDS.iter().find(|(f, _)| *f == c.field) else { return Err(format!("unknown condition field {}", c.field)) };
    if !ops.contains(&c.op.as_str()) {
        return Err(format!("{} can't be tested with {}", c.field, c.op));
    }
    let bad = || Err(format!("the value for {} {} doesn't fit", c.field, c.op));
    match (c.field.as_str(), c.op.as_str()) {
        (_, "set" | "not_set") => {}
        ("business_hours", _) => {
            if !(c.value.is_null() || c.value.as_str().is_some_and(|s| s.parse::<Uuid>().is_ok())) {
                return bad();
            }
        }
        ("status_category" | "source" | "approval", _) => {
            let ok = match &c.value {
                Value::String(_) => true,
                Value::Array(a) => !a.is_empty() && a.iter().all(Value::is_string),
                _ => false,
            };
            if !ok {
                return bad();
            }
        }
        ("priority", _) => {
            let ok = match &c.value {
                Value::Number(n) => n.as_i64().is_some_and(|p| (1..=4).contains(&p)),
                Value::Array(a) => !a.is_empty() && a.iter().all(|x| x.as_i64().is_some_and(|p| (1..=4).contains(&p))),
                _ => false,
            };
            if !ok {
                return Err("priority must be 1-4".into());
            }
        }
        ("contact_vip", _) => {
            if !c.value.is_boolean() {
                return bad();
            }
        }
        ("subject" | "body" | "sender" | "recipient", op) => {
            let Some(s) = c.value.as_str() else { return bad() };
            if s.is_empty() || s.chars().count() > 500 {
                return Err("a text to match is 1-500 characters".into());
            }
            if op == "regex" {
                compile_regex(s)?;
            }
        }
        ("custom", op) => {
            if c.name.as_deref().is_none_or(|n| n.is_empty()) {
                return Err("name the custom field".into());
            }
            if matches!(op, "gte" | "lte") && c.value.as_f64().is_none() && c.value.as_str().and_then(|s| s.parse::<f64>().ok()).is_none() {
                return Err("compare a custom field with a number".into());
            }
        }
        _ => {
            if ids_of(&c.value).is_none_or(|v| v.is_empty()) {
                return bad();
            }
        }
    }
    Ok(())
}

fn check_group(g: &Group, depth: usize, count: &mut usize) -> Result<(), String> {
    if !matches!(g.mode.as_str(), "all" | "any") {
        return Err("a group matches all or any".into());
    }
    if depth > 3 {
        return Err("groups nest three levels at most".into());
    }
    for i in &g.items {
        *count += 1;
        if *count > MAX_CONDITIONS {
            return Err(format!("at most {MAX_CONDITIONS} conditions"));
        }
        match i {
            Item::Cond(c) => check_cond(c)?,
            Item::Group(g) => check_group(g, depth + 1, count)?,
        }
    }
    Ok(())
}

/// Checks a rule's parts before it's saved.
pub fn validate(trigger: &str, cfg: &Value, conditions: &Group, actions: &[Action]) -> Result<(), String> {
    if !TRIGGERS.contains(&trigger) {
        return Err(format!("unknown trigger {trigger}"));
    }
    let (time, fields) = parse_config(trigger, cfg)?;
    if let Some(t) = &time {
        if !TIME_KINDS.contains(&t.kind.as_str()) {
            return Err(format!("unknown time trigger {}", t.kind));
        }
        if t.kind == "sla_percent" {
            if !(1..=100).contains(&t.percent) {
                return Err("the SLA share is 1-100 %".into());
            }
        } else if !(if t.kind == "due_in" { 0..=525_600 } else { 1..=525_600 }).contains(&t.minutes) {
            return Err("the time is 1 minute to a year".into());
        }
    }
    if let Some(f) = fields.iter().find(|f| !CHANGE_FIELDS.contains(&f.as_str())) {
        return Err(format!("unknown field {f}"));
    }
    check_group(conditions, 1, &mut 0)?;
    if actions.is_empty() {
        return Err("add an action".into());
    }
    if actions.len() > MAX_ACTIONS {
        return Err(format!("at most {MAX_ACTIONS} actions"));
    }
    for a in actions {
        match a {
            Action::Drop | Action::Triage if trigger != "email_received" => {
                return Err("dropping mail and filing it to triage only work on incoming mail".into());
            }
            Action::SetPriority { priority, step } => {
                if priority.is_some_and(|p| !(1..=4).contains(&p)) || step.is_some_and(|s| !(-3..=3).contains(&s)) || priority.is_none() == step.is_none() {
                    return Err("set a priority 1-4, or a step up or down".into());
                }
            }
            Action::SetDue { hours, .. } if !(0..=8760).contains(hours) => return Err("due within a year".into()),
            Action::AddNote { body } if body.trim().is_empty() || body.chars().count() > 10_000 => {
                return Err("a note is 1-10,000 characters".into());
            }
            Action::SendMail { to, address, subject, body } => {
                if !matches!(to.as_str(), "contact" | "owner" | "team" | "address") {
                    return Err("mail goes to the contact, the owner, the team or an address".into());
                }
                if to == "address" && tickets::clean_cc(std::slice::from_ref(address)).map(|v| v.len()) != Ok(1) {
                    return Err("enter the address to mail".into());
                }
                if subject.trim().is_empty() || subject.chars().count() > 300 || body.trim().is_empty() || body.chars().count() > 20_000 {
                    return Err("mail needs a subject (up to 300 characters) and a body".into());
                }
            }
            Action::CreateChild { subject, body } if subject.trim().is_empty() || subject.chars().count() > 300 || body.chars().count() > 20_000 => {
                return Err("a child ticket needs a subject of up to 300 characters".into());
            }
            Action::AddTags { tag_ids } | Action::AddResources { user_ids: tag_ids } | Action::AddFollowers { user_ids: tag_ids }
                if tag_ids.is_empty() || tag_ids.len() > 20 =>
            {
                return Err("pick 1-20".into());
            }
            Action::SetField { name, .. } if name.trim().is_empty() => return Err("name the custom field".into()),
            Action::NotifyChannel { message, .. } if message.chars().count() > 500 => return Err("a message is up to 500 characters".into()),
            _ => {}
        }
    }
    if trigger == "email_received" && actions.iter().any(|a| matches!(a, Action::Drop)) && actions.len() > 1 {
        return Err("a rule that drops mail can't do anything else".into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Conditions
// ---------------------------------------------------------------------------

/// What conditions are tested against.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub board_id: Option<Uuid>,
    pub status_id: Option<Uuid>,
    pub status_category: String,
    pub type_id: Option<Uuid>,
    /// The category and its parents.
    pub category_ids: Vec<Uuid>,
    pub priority: i16,
    pub source: String,
    pub client_id: Option<Uuid>,
    pub site_id: Option<Uuid>,
    pub contact_id: Option<Uuid>,
    pub contact_vip: bool,
    pub assignee_id: Option<Uuid>,
    pub team_id: Option<Uuid>,
    pub mailbox_id: Option<Uuid>,
    pub subject: String,
    pub body: String,
    pub sender: String,
    pub recipients: Vec<String>,
    pub tags: Vec<Uuid>,
    /// Ticket custom fields by name.
    pub fields: HashMap<String, Value>,
    /// none, pending, approved or rejected.
    pub approval: String,
    pub sla_policy_id: Option<Uuid>,
    /// Whether each calendar a rule asks about is open now (`None`: the ticket's SLA calendar).
    pub open: HashMap<Option<Uuid>, bool>,
}

#[derive(sqlx::FromRow)]
struct FactsRow {
    board_id: Uuid,
    status_id: Uuid,
    status_category: String,
    type_id: Option<Uuid>,
    category_ids: Vec<Uuid>,
    priority: i16,
    source: String,
    client_id: Option<Uuid>,
    site_id: Option<Uuid>,
    contact_id: Option<Uuid>,
    contact_vip: bool,
    assignee_id: Option<Uuid>,
    team_id: Option<Uuid>,
    mailbox_id: Option<Uuid>,
    subject: String,
    body: String,
    sender: String,
    recipients: Vec<String>,
    tags: Vec<Uuid>,
    fields: Value,
    approval: String,
    sla_policy_id: Option<Uuid>,
}

const FACTS_SQL: &str = "SELECT t.board_id, t.status_id, s.category AS status_category, t.type_id,
       ARRAY(WITH RECURSIVE p AS (SELECT id, parent_id FROM ticket_categories WHERE id = t.category_id
                                  UNION ALL SELECT c.id, c.parent_id FROM ticket_categories c JOIN p ON c.id = p.parent_id)
             SELECT id FROM p) AS category_ids,
       t.priority, t.source, t.client_id, t.site_id, t.contact_id, coalesce(co.vip, false) AS contact_vip, t.assignee_id, t.team_id,
       t.mailbox_id, t.subject,
       coalesce((SELECT e.body FROM ticket_events e WHERE e.ticket_id = t.id AND e.kind IN ('created', 'message') ORDER BY e.id DESC LIMIT 1), '') AS body,
       lower(coalesce(nullif(co.email, ''), nullif(t.requester_email, ''), '')) AS sender,
       coalesce((SELECT m.to_addrs FROM email_messages m WHERE m.ticket_id = t.id AND m.direction = 'in' ORDER BY m.created_at LIMIT 1), '{}')
         || coalesce(ARRAY(SELECT lower(address) FROM mailboxes WHERE id = t.mailbox_id), '{}') AS recipients,
       ARRAY(SELECT tag_id FROM ticket_tags WHERE ticket_id = t.id) AS tags,
       coalesce((SELECT jsonb_object_agg(f.name, v.value) FROM custom_field_values v JOIN custom_fields f ON f.id = v.field_id
                  WHERE v.ticket_id = t.id), '{}') AS fields,
       (SELECT CASE WHEN bool_or(a.state = 'rejected') THEN 'rejected' WHEN bool_or(a.state = 'pending') THEN 'pending'
                    WHEN bool_or(a.state = 'approved') THEN 'approved' ELSE 'none' END
          FROM ticket_approvals a WHERE a.ticket_id = t.id AND a.state <> 'cancelled') AS approval,
       t.sla_policy_id
  FROM tickets t JOIN board_statuses s ON s.id = t.status_id LEFT JOIN contacts co ON co.id = t.contact_id";

/// The ticket's facts, or `None` when it's gone.
pub async fn facts(db: &mut PgConnection, id: Uuid) -> sqlx::Result<Option<Facts>> {
    let row: Option<FactsRow> = sqlx::query_as(AssertSqlSafe(format!("{FACTS_SQL} WHERE t.id = $1"))).bind(id).fetch_optional(&mut *db).await?;
    Ok(row.map(|r| Facts {
        board_id: Some(r.board_id),
        status_id: Some(r.status_id),
        status_category: r.status_category,
        type_id: r.type_id,
        category_ids: r.category_ids,
        priority: r.priority,
        source: r.source,
        client_id: r.client_id,
        site_id: r.site_id,
        contact_id: r.contact_id,
        contact_vip: r.contact_vip,
        assignee_id: r.assignee_id,
        team_id: r.team_id,
        mailbox_id: r.mailbox_id,
        subject: r.subject,
        body: r.body,
        sender: r.sender,
        recipients: r.recipients.into_iter().map(|a| a.to_ascii_lowercase()).collect(),
        tags: r.tags,
        fields: r.fields.as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default(),
        approval: r.approval,
        sla_policy_id: r.sla_policy_id,
        open: HashMap::new(),
    }))
}

/// Whether the conditions hold. An empty group holds.
pub fn matches(g: &Group, f: &Facts) -> bool {
    let mut results = g.items.iter().map(|i| match i {
        Item::Cond(c) => cond(c, f),
        Item::Group(g) => matches(g, f),
    });
    if g.mode == "any" && !g.items.is_empty() { results.any(|x| x) } else { results.all(|x| x) }
}

fn id_test(op: &str, v: &Value, have: &[Uuid]) -> bool {
    let want = ids_of(v).unwrap_or_default();
    let hit = have.iter().any(|h| want.contains(h));
    match op {
        "set" => !have.is_empty(),
        "not_set" => have.is_empty(),
        "is" | "in" => hit,
        "is_not" | "not_in" => !hit,
        _ => false,
    }
}

fn str_test(op: &str, v: &Value, have: &str) -> bool {
    let hit = match v {
        Value::String(s) => s == have,
        Value::Array(a) => a.iter().any(|x| x.as_str() == Some(have)),
        _ => false,
    };
    if matches!(op, "is_not" | "not_in") { !hit } else { hit }
}

fn num_test(op: &str, v: &Value, have: i64) -> bool {
    let list: Vec<i64> = match v {
        Value::Array(a) => a.iter().filter_map(Value::as_i64).collect(),
        other => other.as_i64().into_iter().collect(),
    };
    match op {
        "is" | "in" => list.contains(&have),
        "is_not" | "not_in" => !list.contains(&have),
        "gte" => list.first().is_some_and(|x| have >= *x),
        "lte" => list.first().is_some_and(|x| have <= *x),
        _ => false,
    }
}

fn cut(s: &str) -> &str {
    if s.len() <= MAX_TEXT {
        return s;
    }
    let mut end = MAX_TEXT;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// `*` any run of characters, `?` one; the whole text, ignoring case.
pub fn glob(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

fn text_test(op: &str, v: &Value, have: &str) -> bool {
    let have = cut(have);
    let want = v.as_str().unwrap_or_default();
    let (h, w) = (have.to_lowercase(), want.to_lowercase());
    match op {
        "set" => !have.trim().is_empty(),
        "not_set" => have.trim().is_empty(),
        "contains" => h.contains(&w),
        "not_contains" => !h.contains(&w),
        "is" => h.trim() == w.trim(),
        "starts_with" => h.starts_with(&w),
        "ends_with" => h.ends_with(&w),
        "matches" => glob(want, have),
        "regex" => compile_regex(want).is_ok_and(|r| r.is_match(have)),
        _ => false,
    }
}

fn custom_test(op: &str, v: &Value, have: Option<&Value>) -> bool {
    let as_text = |x: &Value| match x {
        Value::String(s) => s.trim().to_lowercase(),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    let as_num = |x: &Value| x.as_f64().or_else(|| x.as_str().and_then(|s| s.trim().parse().ok()));
    let empty = have.is_none_or(|h| h.is_null() || as_text(h).is_empty());
    match op {
        "set" => !empty,
        "not_set" => empty,
        "is" => have.is_some_and(|h| as_text(h) == as_text(v)),
        "is_not" => have.is_none_or(|h| as_text(h) != as_text(v)),
        "contains" => have.is_some_and(|h| as_text(h).contains(&as_text(v))),
        "gte" => matches!((have.and_then(as_num), as_num(v)), (Some(h), Some(w)) if h >= w),
        "lte" => matches!((have.and_then(as_num), as_num(v)), (Some(h), Some(w)) if h <= w),
        _ => false,
    }
}

fn cond(c: &Cond, f: &Facts) -> bool {
    let one = |x: Option<Uuid>| x.into_iter().collect::<Vec<_>>();
    match c.field.as_str() {
        "board" => id_test(&c.op, &c.value, &one(f.board_id)),
        "status" => id_test(&c.op, &c.value, &one(f.status_id)),
        "status_category" => str_test(&c.op, &c.value, &f.status_category),
        "type" => id_test(&c.op, &c.value, &one(f.type_id)),
        "category" => id_test(&c.op, &c.value, &f.category_ids),
        "priority" => num_test(&c.op, &c.value, f.priority as i64),
        "source" => str_test(&c.op, &c.value, &f.source),
        "client" => id_test(&c.op, &c.value, &one(f.client_id)),
        "site" => id_test(&c.op, &c.value, &one(f.site_id)),
        "contact" => id_test(&c.op, &c.value, &one(f.contact_id)),
        "contact_vip" => c.value.as_bool() == Some(f.contact_vip),
        "owner" => id_test(&c.op, &c.value, &one(f.assignee_id)),
        "team" => id_test(&c.op, &c.value, &one(f.team_id)),
        "mailbox" => id_test(&c.op, &c.value, &one(f.mailbox_id)),
        "subject" => text_test(&c.op, &c.value, &f.subject),
        "body" => text_test(&c.op, &c.value, &f.body),
        "sender" => text_test(&c.op, &c.value, &f.sender),
        "recipient" => match c.op.as_str() {
            "not_contains" => f.recipients.iter().all(|r| text_test("not_contains", &c.value, r)),
            "not_set" => f.recipients.is_empty(),
            op => f.recipients.iter().any(|r| text_test(op, &c.value, r)),
        },
        "tag" => {
            let hit = ids_of(&c.value).unwrap_or_default().iter().any(|t| f.tags.contains(t));
            if c.op == "not_has" { !hit } else { hit }
        }
        "custom" => custom_test(&c.op, &c.value, c.name.as_deref().and_then(|n| f.fields.get(n))),
        "business_hours" => {
            let cal = c.value.as_str().and_then(|s| s.parse::<Uuid>().ok());
            let open = f.open.get(&cal).copied().unwrap_or(true);
            if c.op == "out" { !open } else { open }
        }
        "approval" => str_test(&c.op, &c.value, &f.approval),
        _ => false,
    }
}

/// Calendars the conditions ask about.
fn calendars_in(g: &Group, out: &mut Vec<Option<Uuid>>) {
    for i in &g.items {
        match i {
            Item::Cond(c) if c.field == "business_hours" => {
                let cal = c.value.as_str().and_then(|s| s.parse().ok());
                if !out.contains(&cal) {
                    out.push(cal);
                }
            }
            Item::Group(g) => calendars_in(g, out),
            _ => {}
        }
    }
}

/// A business calendar by id, or `None` when it's gone.
pub async fn calendar(db: &mut PgConnection, id: Uuid) -> sqlx::Result<Option<Calendar>> {
    let row: Option<(String, Value)> =
        sqlx::query_as("SELECT timezone, hours FROM business_calendars WHERE id = $1").bind(id).fetch_optional(&mut *db).await?;
    let Some((tz, hours)) = row else { return Ok(None) };
    let holidays: Vec<NaiveDate> = sqlx::query_scalar("SELECT day FROM holidays WHERE calendar_id = $1").bind(id).fetch_all(&mut *db).await?;
    let Ok(hours) = Calendar::parse_hours(&hours) else { return Ok(None) };
    Ok(Some(Calendar::new(tz.parse().unwrap_or(Tz::UTC), hours, holidays.into_iter().collect())))
}

/// The calendar to count business time on: the one named, else the ticket's SLA policy's, else
/// around the clock.
async fn calendar_for(db: &mut PgConnection, id: Option<Uuid>, policy: Option<Uuid>) -> sqlx::Result<Calendar> {
    if let Some(id) = id
        && let Some(c) = calendar(db, id).await?
    {
        return Ok(c);
    }
    match policy {
        Some(p) => crate::sla::calendar_of(db, p).await,
        None => Ok(Calendar::always()),
    }
}

/// Fills in the business-hours answers the rule's conditions need.
async fn prepare(db: &mut PgConnection, g: &Group, f: &mut Facts, now: DateTime<Utc>) -> sqlx::Result<()> {
    let mut cals = vec![];
    calendars_in(g, &mut cals);
    for c in cals {
        if f.open.contains_key(&c) {
            continue;
        }
        let cal = calendar_for(db, c, f.sla_policy_id).await?;
        f.open.insert(c, cal.open_until(now).is_some());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Running rules
// ---------------------------------------------------------------------------

/// Runs one trigger's rules on a ticket. Returns whether any ran.
async fn run_trigger(st: &AppState, id: Uuid, trigger: &str, fields: &[String]) -> anyhow::Result<bool> {
    let rules = load_rules(&st.db, trigger).await?;
    if rules.is_empty() {
        return Ok(false);
    }
    let mut conn = st.db.acquire().await?;
    let Some(mut f) = facts(&mut conn, id).await? else { return Ok(false) };
    let mut ran = false;
    for rule in &rules {
        if !rule.on_board(f.board_id) {
            continue;
        }
        if trigger == "updated" && !rule.fields.is_empty() && !rule.fields.iter().any(|x| fields.contains(x)) {
            continue;
        }
        prepare(&mut conn, &rule.conditions, &mut f, Utc::now()).await?;
        if !matches(&rule.conditions, &f) {
            continue;
        }
        drop(conn);
        if execute(st, rule, id, trigger).await.is_ok() {
            ran = true;
        }
        conn = st.db.acquire().await?;
        match facts(&mut conn, id).await? {
            Some(n) => f = n,
            None => break,
        }
        if rule.stop {
            break;
        }
    }
    Ok(ran)
}

/// Work that waits for the rule's transaction to commit.
enum Effect {
    Mail { to: String, address: String, subject: String, body: String },
    Page(Uuid),
    Assigned(Uuid),
    Announce(Uuid),
}

async fn record_run(st: &AppState, rule: Uuid, ticket: Option<Uuid>, trigger: &str, ok: bool, did: &[String], error: Option<&str>) {
    let res = sqlx::query("INSERT INTO ticket_rule_runs (rule_id, ticket_id, trigger, ok, did, error) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(rule)
        .bind(ticket)
        .bind(trigger)
        .bind(ok)
        .bind(did)
        .bind(error.map(|e| e.chars().take(1000).collect::<String>()))
        .execute(&st.db)
        .await;
    if let Err(e) = res {
        warn!(%rule, "recording a rule run: {e}");
    }
}

/// Runs the rule's actions on the ticket in one transaction: all or nothing. Records the run.
/// Nothing it does can run rules (the guard is set for the whole run).
async fn execute(st: &AppState, rule: &Rule, id: Uuid, trigger: &str) -> anyhow::Result<Vec<String>> {
    IN_RULE.scope((), execute_guarded(st, rule, id, trigger)).await
}

async fn execute_guarded(st: &AppState, rule: &Rule, id: Uuid, trigger: &str) -> anyhow::Result<Vec<String>> {
    let mut effects = vec![];
    let res: anyhow::Result<Vec<String>> = async {
        let mut tx = st.db.begin().await?;
        sqlx::query("SELECT 1 FROM tickets WHERE id = $1 FOR UPDATE").bind(id).execute(&mut *tx).await?;
        let did = apply_actions(st, &mut tx, rule, id, trigger, &mut effects).await?;
        tx.commit().await?;
        Ok(did)
    }
    .await;
    match res {
        Ok(did) => {
            record_run(st, rule.id, Some(id), trigger, true, &did, None).await;
            after_commit(st, id, &rule.name, effects).await;
            Ok(did)
        }
        Err(e) => {
            let msg = format!("{e:#}");
            warn!(rule = %rule.name, ticket = %id, "rule failed: {msg}");
            record_run(st, rule.id, Some(id), trigger, false, &[], Some(&msg)).await;
            Err(e)
        }
    }
}

async fn after_commit(st: &AppState, id: Uuid, rule: &str, effects: Vec<Effect>) {
    for e in effects {
        let res: anyhow::Result<()> = async {
            match e {
                Effect::Mail { to, address, subject, body } => {
                    // Mail to the client is part of the ticket's thread; replies come back to it.
                    let threaded = to == "contact";
                    let to: Vec<String> = match to.as_str() {
                        "contact" => ticket_mail::client_address(st, id).await?.into_iter().collect(),
                        "owner" => sqlx::query_scalar(
                            "SELECT u.email FROM tickets t JOIN users u ON u.id = t.assignee_id WHERE t.id = $1 AND NOT u.disabled",
                        )
                        .bind(id)
                        .fetch_all(&st.db)
                        .await?,
                        "team" => sqlx::query_scalar(
                            "SELECT u.email FROM tickets t JOIN team_members m ON m.team_id = t.team_id JOIN users u ON u.id = m.user_id
                              WHERE t.id = $1 AND NOT u.disabled ORDER BY lower(u.email)",
                        )
                        .bind(id)
                        .fetch_all(&st.db)
                        .await?,
                        _ => vec![address],
                    };
                    let vars = ticket_mail::ticket_vars(st, id).await?;
                    let client: Option<Uuid> =
                        sqlx::query_scalar("SELECT client_id FROM tickets WHERE id = $1").bind(id).fetch_optional(&st.db).await?.flatten();
                    // T1: switch to email templates (a rule's "send template" action).
                    ticket_mail::queue(
                        st,
                        Mail {
                            ticket_id: Some(id),
                            to,
                            subject: ticket_mail::render(&subject, &vars),
                            body: ticket_mail::render(&body, &vars),
                            purpose: "rule",
                            event: "rule",
                            client_id: client,
                            threaded,
                        },
                    )
                    .await?;
                }
                Effect::Page(policy) => crate::oncall::trigger_ticket(st, id, policy, None).await?,
                Effect::Assigned(user) => crate::email::queue_assigned(st, id, user, &format!("Rule {rule}")).await?,
                Effect::Announce(t) => {
                    tickets::notify_created(st, t).await;
                    tickets::announce(st, t).await;
                }
            }
            Ok(())
        }
        .await;
        if let Err(e) = res {
            warn!(ticket = %id, rule, "after a rule ran: {e:#}");
        }
    }
    st.notify_wake.notify_one();
}

#[derive(sqlx::FromRow)]
struct Cur {
    number: i64,
    board_id: Uuid,
    status_category: String,
    client_id: Option<Uuid>,
    site_id: Option<Uuid>,
    contact_id: Option<Uuid>,
    assignee_id: Option<Uuid>,
    type_id: Option<Uuid>,
    category_id: Option<Uuid>,
    team_id: Option<Uuid>,
    parent_id: Option<Uuid>,
    priority: i16,
    subject: String,
    sla_policy_id: Option<Uuid>,
}

async fn current(db: &mut PgConnection, id: Uuid) -> sqlx::Result<Cur> {
    sqlx::query_as(
        "SELECT t.number, t.board_id, s.category AS status_category, t.client_id, t.site_id, t.contact_id, t.assignee_id, t.type_id,
                t.category_id, t.team_id, t.parent_id, t.priority, t.subject, t.sla_policy_id
           FROM tickets t JOIN board_statuses s ON s.id = t.status_id WHERE t.id = $1",
    )
    .bind(id)
    .fetch_one(&mut *db)
    .await
}

async fn name(db: &mut PgConnection, table: &str, id: Option<Uuid>) -> sqlx::Result<Option<String>> {
    let Some(id) = id else { return Ok(None) };
    sqlx::query_scalar(AssertSqlSafe(format!("SELECT name FROM {table} WHERE id = $1"))).bind(id).fetch_optional(&mut *db).await
}

/// The owner is an active technician or admin who can see the client.
async fn can_own(db: &mut PgConnection, user: Uuid, client: Option<Uuid>) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users u WHERE u.id = $1 AND NOT u.disabled AND u.role IN ('technician', 'admin')
                           AND (u.role = 'admin' OR u.all_clients OR ($2::uuid IS NOT NULL AND EXISTS
                                (SELECT 1 FROM user_clients uc WHERE uc.user_id = u.id AND uc.client_id = $2))))",
    )
    .bind(user)
    .bind(client)
    .fetch_one(&mut *db)
    .await
}

async fn category_ok(db: &mut PgConnection, category: Uuid, board: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "WITH RECURSIVE path AS (
             SELECT id, parent_id, board_ids, archived FROM ticket_categories WHERE id = $1
             UNION ALL SELECT c.id, c.parent_id, c.board_ids, c.archived FROM ticket_categories c JOIN path p ON c.id = p.parent_id)
         SELECT coalesce(bool_and(NOT archived AND (cardinality(board_ids) = 0 OR $2 = ANY(board_ids))), false) FROM path",
    )
    .bind(category)
    .bind(board)
    .fetch_one(&mut *db)
    .await
}

/// Words of `subject` that are host names of `agents` (case-insensitive, whole words).
pub fn hosts_named(subject: &str, agents: &[(Uuid, String)]) -> Vec<Uuid> {
    let words: Vec<String> = subject
        .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_' || c == '.'))
        .map(|w| w.trim_matches('.').to_lowercase())
        .filter(|w| !w.is_empty())
        .collect();
    agents
        .iter()
        .filter(|(_, h)| {
            let h = h.to_lowercase();
            let short = h.split('.').next().unwrap_or_default().to_string();
            words.iter().any(|w| *w == h || (!short.is_empty() && *w == short))
        })
        .map(|(id, _)| *id)
        .collect()
}

async fn apply_actions(st: &AppState, db: &mut PgConnection, rule: &Rule, id: Uuid, trigger: &str, effects: &mut Vec<Effect>) -> anyhow::Result<Vec<String>> {
    let author = Author::system(&format!("Rule: {}", rule.name));
    let mut did = vec![];
    for action in &rule.actions {
        let cur = current(db, id).await?;
        let desc: Option<String> = match action {
            Action::SetBoard { board_id } => {
                let Some(board) = name(db, "boards", Some(*board_id)).await? else { bail!("the board no longer exists") };
                if *board_id == cur.board_id {
                    None
                } else {
                    let status = match tickets::status_of(db, *board_id, &cur.status_category).await? {
                        Some(s) => s,
                        None => tickets::status_of(db, *board_id, "open").await?.context("that board has no statuses")?,
                    };
                    sqlx::query("UPDATE tickets SET board_id = $2 WHERE id = $1").bind(id).bind(board_id).execute(&mut *db).await?;
                    tickets::set_status(db, id, status, &author).await?;
                    if let Some(c) = cur.category_id
                        && !category_ok(db, c, *board_id).await?
                    {
                        sqlx::query("UPDATE tickets SET category_id = NULL WHERE id = $1").bind(id).execute(&mut *db).await?;
                    }
                    Some(format!("Moved to the {board} board"))
                }
            }
            Action::SetStatus { status_id } => {
                let status: Option<String> = sqlx::query_scalar("SELECT name FROM board_statuses WHERE id = $1 AND board_id = $2")
                    .bind(status_id)
                    .bind(cur.board_id)
                    .fetch_optional(&mut *db)
                    .await?;
                let Some(status) = status else { bail!("that status isn't on the ticket's board") };
                tickets::set_status(db, id, *status_id, &author).await?.then(|| format!("Set the status to {status}"))
            }
            Action::SetType { type_id } => {
                if *type_id == cur.type_id {
                    None
                } else {
                    let n = name(db, "ticket_types", *type_id).await?;
                    if type_id.is_some() && n.is_none() {
                        bail!("the ticket type no longer exists");
                    }
                    sqlx::query("UPDATE tickets SET type_id = $2 WHERE id = $1").bind(id).bind(type_id).execute(&mut *db).await?;
                    Some(match n {
                        Some(n) => format!("Set the type to {n}"),
                        None => "Cleared the type".into(),
                    })
                }
            }
            Action::SetCategory { category_id } => {
                if *category_id == cur.category_id {
                    None
                } else {
                    if let Some(c) = category_id
                        && !category_ok(db, *c, cur.board_id).await?
                    {
                        bail!("that category isn't used on the ticket's board");
                    }
                    sqlx::query("UPDATE tickets SET category_id = $2 WHERE id = $1").bind(id).bind(category_id).execute(&mut *db).await?;
                    Some(match name(db, "ticket_categories", *category_id).await? {
                        Some(n) => format!("Set the category to {n}"),
                        None => "Cleared the category".into(),
                    })
                }
            }
            Action::SetPriority { priority, step } => {
                let p = priority.unwrap_or_else(|| cur.priority + step.unwrap_or(0)).clamp(1, 4);
                if p == cur.priority {
                    None
                } else {
                    sqlx::query("UPDATE tickets SET priority = $2 WHERE id = $1").bind(id).bind(p).execute(&mut *db).await?;
                    crate::sla::refresh(db, id).await?;
                    Some(format!("Set the priority to P{p} (was P{})", cur.priority))
                }
            }
            Action::SetOwner { user_id } => {
                if *user_id == cur.assignee_id {
                    None
                } else {
                    if let Some(u) = user_id
                        && !can_own(db, *u, cur.client_id).await?
                    {
                        bail!("the owner must be an active technician who can see this client");
                    }
                    set_owner(db, id, *user_id).await?;
                    if let Some(u) = user_id {
                        effects.push(Effect::Assigned(*u));
                    }
                    Some(match name(db, "users", *user_id).await? {
                        Some(n) => format!("Assigned to {n}"),
                        None => "Unassigned".into(),
                    })
                }
            }
            Action::SetTeam { team_id } => {
                if *team_id == cur.team_id {
                    None
                } else {
                    let n = name(db, "teams", *team_id).await?;
                    if team_id.is_some() && n.is_none() {
                        bail!("the team no longer exists");
                    }
                    sqlx::query("UPDATE tickets SET team_id = $2 WHERE id = $1").bind(id).bind(team_id).execute(&mut *db).await?;
                    Some(match n {
                        Some(n) => format!("Set the team to {n}"),
                        None => "Cleared the team".into(),
                    })
                }
            }
            Action::SetDue { hours, business } => {
                let now = Utc::now();
                let due = if *business {
                    calendar_for(db, None, cur.sla_policy_id).await?.add(now, *hours as i64 * 3600)
                } else {
                    now + Duration::hours(*hours as i64)
                };
                sqlx::query("UPDATE tickets SET due_at = $2 WHERE id = $1").bind(id).bind(due).execute(&mut *db).await?;
                Some(format!("Set the due date to {}", due.format("%Y-%m-%d %H:%M UTC")))
            }
            Action::AddTags { tag_ids } => {
                let added: Vec<String> = sqlx::query_scalar(
                    "WITH ins AS (INSERT INTO ticket_tags (ticket_id, tag_id) SELECT $1, id FROM tags WHERE id = ANY($2)
                                  ON CONFLICT DO NOTHING RETURNING tag_id)
                     SELECT t.name FROM ins JOIN tags t ON t.id = ins.tag_id ORDER BY lower(t.name)",
                )
                .bind(id)
                .bind(tag_ids)
                .fetch_all(&mut *db)
                .await?;
                (!added.is_empty()).then(|| format!("Tagged {}", added.join(", ")))
            }
            Action::SetField { name: field, value } => {
                let fid: Option<Uuid> = sqlx::query_scalar(
                    "SELECT id FROM custom_fields WHERE entity = 'ticket' AND name = $1 AND (client_id IS NULL OR client_id = $2)
                      ORDER BY client_id NULLS LAST LIMIT 1",
                )
                .bind(field)
                .bind(cur.client_id)
                .fetch_optional(&mut *db)
                .await?;
                let Some(fid) = fid else { bail!("there is no ticket field named {field}") };
                sqlx::query(
                    "INSERT INTO custom_field_values (field_id, ticket_id, value, source) VALUES ($1, $2, $3, 'api')
                     ON CONFLICT (ticket_id, field_id) WHERE ticket_id IS NOT NULL DO UPDATE SET value = EXCLUDED.value, source = 'api', updated_at = now()",
                )
                .bind(fid)
                .bind(id)
                .bind(value)
                .execute(&mut *db)
                .await?;
                Some(format!("Set {field} to {}", value.as_str().map(str::to_string).unwrap_or_else(|| value.to_string())))
            }
            Action::AssignPool { pool_id } => {
                let pool = name(db, "assignment_pools", Some(*pool_id)).await?.context("the assignment pool no longer exists")?;
                match crate::ticket_pools::pick(st, db, *pool_id, cur.client_id).await? {
                    Some(u) if Some(u) == cur.assignee_id => None,
                    Some(u) => {
                        set_owner(db, id, Some(u)).await?;
                        effects.push(Effect::Assigned(u));
                        Some(format!("Assigned to {} from the {pool} pool", name(db, "users", Some(u)).await?.unwrap_or_default()))
                    }
                    None => Some(format!("Nobody in the {pool} pool could take it")),
                }
            }
            Action::AddResources { user_ids } => {
                let mut added = vec![];
                for u in user_ids {
                    if Some(*u) == cur.assignee_id || !can_own(db, *u, cur.client_id).await? {
                        continue;
                    }
                    let n = sqlx::query("INSERT INTO ticket_assignees (ticket_id, user_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
                        .bind(id)
                        .bind(u)
                        .execute(&mut *db)
                        .await?
                        .rows_affected();
                    if n > 0 {
                        added.extend(name(db, "users", Some(*u)).await?);
                    }
                }
                (!added.is_empty()).then(|| format!("Added {} to the ticket", added.join(", ")))
            }
            Action::AddFollowers { user_ids } => {
                let added: Vec<String> = sqlx::query_scalar(
                    "WITH ins AS (INSERT INTO ticket_followers (ticket_id, user_id)
                                  SELECT $1, u.id FROM users u WHERE u.id = ANY($2) AND NOT u.disabled AND u.role IN ('technician', 'admin')
                                  ON CONFLICT DO NOTHING RETURNING user_id)
                     SELECT u.name FROM ins JOIN users u ON u.id = ins.user_id ORDER BY lower(u.name)",
                )
                .bind(id)
                .bind(user_ids)
                .fetch_all(&mut *db)
                .await?;
                (!added.is_empty()).then(|| format!("{} now follow{} it", added.join(", "), if added.len() == 1 { "s" } else { "" }))
            }
            Action::AddNote { body } => {
                tickets::add_event(db, id, "note", false, &author, body.trim(), json!({ "rule_id": rule.id })).await?;
                Some("Added a note".into())
            }
            Action::SendMail { to, address, subject, body } => {
                effects.push(Effect::Mail { to: to.clone(), address: address.clone(), subject: subject.clone(), body: body.clone() });
                Some(match to.as_str() {
                    "contact" => "Emailed the contact".to_string(),
                    "owner" => "Emailed the owner".to_string(),
                    "team" => "Emailed the team".to_string(),
                    _ => format!("Emailed {address}"),
                })
            }
            Action::NotifyChannel { channel_id, message } => {
                let headline = if message.trim().is_empty() { format!("{}: T-{} {}", rule.name, cur.number, cur.subject) } else { message.trim().to_string() };
                let channel: Option<String> = sqlx::query_scalar(
                    "INSERT INTO notifications (channel_id, ticket_id, event, data)
                     SELECT c.id, $2, 'reminder', $3 FROM notification_channels c WHERE c.id = $1 AND c.enabled RETURNING (SELECT name FROM notification_channels WHERE id = $1)",
                )
                .bind(channel_id)
                .bind(id)
                .bind(json!({ "headline": headline, "rule": rule.name }))
                .fetch_optional(&mut *db)
                .await?;
                let Some(channel) = channel else { bail!("the notification channel is gone or turned off") };
                Some(format!("Notified {channel}"))
            }
            Action::PageOncall { policy_id } => {
                let policy = name(db, "escalation_policies", Some(*policy_id)).await?.context("the escalation policy no longer exists")?;
                effects.push(Effect::Page(*policy_id));
                Some(format!("Paged {policy}"))
            }
            Action::ApplyTemplate { template_id } => {
                let row: Option<(String, Value)> =
                    sqlx::query_as("SELECT name, checklist FROM ticket_templates WHERE id = $1").bind(template_id).fetch_optional(&mut *db).await?;
                let Some((tname, items)) = row else { bail!("the ticket template no longer exists") };
                let start: i32 = sqlx::query_scalar("SELECT coalesce(max(position) + 1, 0) FROM ticket_checklist_items WHERE ticket_id = $1")
                    .bind(id)
                    .fetch_one(&mut *db)
                    .await?;
                let mut n = 0;
                for item in items.as_array().into_iter().flatten() {
                    let Some(text) = item["text"].as_str() else { continue };
                    sqlx::query("INSERT INTO ticket_checklist_items (id, ticket_id, position, text, action) VALUES ($1, $2, $3, $4, $5)")
                        .bind(Uuid::new_v4())
                        .bind(id)
                        .bind(start + n)
                        .bind(text)
                        .bind(item["action"].as_str().filter(|a| !a.is_empty()))
                        .execute(&mut *db)
                        .await?;
                    n += 1;
                }
                (n > 0).then(|| format!("Added the {tname} checklist"))
            }
            Action::CreateChild { subject, body } => {
                if cur.parent_id.is_some() {
                    bail!("this ticket is a child itself; tickets nest one level only");
                }
                let vars: HashMap<&str, String> = HashMap::from([("ticket.number", format!("T-{}", cur.number)), ("ticket.subject", cur.subject.clone())]);
                let created = tickets::create(
                    db,
                    NewTicket {
                        client_id: cur.client_id,
                        site_id: cur.site_id,
                        contact_id: cur.contact_id,
                        board_id: cur.board_id,
                        type_id: cur.type_id,
                        priority: cur.priority,
                        subject: ticket_mail::render(subject.trim(), &vars).chars().take(300).collect(),
                        body: ticket_mail::render(body.trim(), &vars),
                        body_public: false,
                        source: "rule",
                        team_id: cur.team_id,
                        author: author.clone(),
                        parent_id: Some(id),
                        ..Default::default()
                    },
                )
                .await
                .map_err(|e| match e {
                    sqlx::Error::RowNotFound => anyhow::anyhow!("the board has no status in the New category"),
                    e => e.into(),
                })?;
                effects.push(Effect::Announce(created.id));
                Some(format!("Opened child ticket T-{}", created.number))
            }
            Action::LinkAgents => {
                let agents: Vec<(Uuid, String)> = match cur.client_id {
                    Some(c) => sqlx::query_as("SELECT a.id, a.hostname FROM agents a JOIN sites s ON s.id = a.site_id WHERE s.client_id = $1")
                        .bind(c)
                        .fetch_all(&mut *db)
                        .await?,
                    None => vec![],
                };
                let mut linked = vec![];
                for a in hosts_named(&cur.subject, &agents).into_iter().take(20) {
                    let n = sqlx::query("INSERT INTO ticket_agents (ticket_id, agent_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
                        .bind(id)
                        .bind(a)
                        .execute(&mut *db)
                        .await?
                        .rows_affected();
                    if n > 0 {
                        linked.extend(agents.iter().find(|x| x.0 == a).map(|x| x.1.clone()));
                    }
                }
                (!linked.is_empty()).then(|| format!("Linked {}", linked.join(", ")))
            }
            Action::Webhook { subscription_id } => {
                let payload = json!({
                    "ticket": { "id": id, "number": cur.number, "subject": cur.subject, "priority": cur.priority },
                    "rule": { "id": rule.id, "name": rule.name, "trigger": trigger },
                });
                let hook: Option<String> = sqlx::query_scalar(
                    "INSERT INTO webhook_deliveries (subscription_id, event, payload)
                     SELECT s.id, 'ticket.rule', $2 FROM webhook_subscriptions s WHERE s.id = $1 AND s.enabled
                     RETURNING (SELECT name FROM webhook_subscriptions WHERE id = $1)",
                )
                .bind(subscription_id)
                .bind(&payload)
                .fetch_optional(&mut *db)
                .await?;
                let Some(hook) = hook else { bail!("the webhook is gone or turned off") };
                Some(format!("Called the {hook} webhook"))
            }
            Action::Triage => Some("Filed to triage".into()),
            Action::Drop => None,
        };
        if let Some(d) = desc {
            tickets::add_event(db, id, "rule", false, &author, &d, json!({ "rule_id": rule.id, "rule": rule.name, "action": action.kind(), "trigger": trigger }))
                .await?;
            did.push(d);
        }
    }
    Ok(did)
}

async fn set_owner(db: &mut PgConnection, id: Uuid, user: Option<Uuid>) -> sqlx::Result<()> {
    sqlx::query("UPDATE tickets SET assignee_id = $2 WHERE id = $1").bind(id).bind(user).execute(&mut *db).await?;
    sqlx::query("DELETE FROM ticket_assignees WHERE ticket_id = $1 AND user_id = $2").bind(id).bind(user).execute(&mut *db).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Inbound mail
// ---------------------------------------------------------------------------

/// What the `email_received` rules decided about a message before it was filed.
#[derive(Default)]
pub struct Parsed {
    /// Don't file it: the reason recorded on the inbound log.
    pub drop: Option<&'static str>,
    /// File a new ticket without a client.
    pub triage: bool,
    /// The rules that matched, whose other actions run on the ticket once it's filed.
    rules: Vec<Rule>,
}

/// Runs the `email_received` rules on a message about to be filed. Never fails: a broken rule
/// is logged and the message filed as usual.
pub async fn parse_email(st: &AppState, mailbox_id: Uuid, from: &str, to: &[String], subject: &str, body: &str) -> Parsed {
    let res: anyhow::Result<Parsed> = async {
        let rules = load_rules(&st.db, "email_received").await?;
        if rules.is_empty() {
            return Ok(Parsed::default());
        }
        let mut conn = st.db.acquire().await?;
        let (client_id, contact_id) = crate::email::resolve_sender(&mut conn, from).await?;
        let (board, address): (Option<Uuid>, Option<String>) =
            sqlx::query_as("SELECT board_id, lower(address) FROM mailboxes WHERE id = $1").bind(mailbox_id).fetch_optional(&mut *conn).await?.unwrap_or((None, None));
        let vip: bool = match contact_id {
            Some(c) => sqlx::query_scalar("SELECT vip FROM contacts WHERE id = $1").bind(c).fetch_one(&mut *conn).await?,
            None => false,
        };
        let mut f = Facts {
            board_id: board,
            status_category: "new".into(),
            priority: 3,
            source: "email".into(),
            client_id,
            contact_id,
            contact_vip: vip,
            mailbox_id: Some(mailbox_id),
            subject: subject.to_string(),
            body: body.to_string(),
            sender: from.to_ascii_lowercase(),
            recipients: to.iter().map(|a| a.to_ascii_lowercase()).chain(address).collect(),
            approval: "none".into(),
            ..Default::default()
        };
        let mut out = Parsed::default();
        for rule in rules {
            if !rule.on_board(f.board_id) {
                continue;
            }
            prepare(&mut conn, &rule.conditions, &mut f, Utc::now()).await?;
            if !matches(&rule.conditions, &f) {
                continue;
            }
            if rule.actions.iter().any(|a| matches!(a, Action::Drop)) {
                record_run(st, rule.id, None, "email_received", true, &[format!("Dropped mail from {from}: {}", subject.chars().take(200).collect::<String>())], None)
                    .await;
                out.drop = Some("dropped by a rule");
                return Ok(out);
            }
            if rule.actions.iter().any(|a| matches!(a, Action::Triage)) {
                out.triage = true;
            }
            let stop = rule.stop;
            out.rules.push(rule);
            if stop {
                break;
            }
        }
        Ok(out)
    }
    .await;
    res.unwrap_or_else(|e| {
        warn!("incoming mail rules: {e:#}");
        Parsed::default()
    })
}

/// The message was filed: run the matched rules' actions on the ticket, then the `created` or
/// `client_replied` rules.
pub async fn email_filed(st: &AppState, parsed: &Parsed, ticket_id: Uuid, created: bool) {
    if IN_RULE.try_with(|_| ()).is_ok() {
        return;
    }
    let run = async {
        let mut changed = false;
        for rule in &parsed.rules {
            if rule.actions.iter().any(|a| !matches!(a, Action::Triage)) || created {
                changed |= execute(st, rule, ticket_id, "email_received").await.is_ok();
            }
        }
        if changed {
            tickets::announce(st, ticket_id).await;
        }
    };
    IN_RULE.scope((), run).await;
    fire(st, ticket_id, if created { Trigger::Created } else { Trigger::ClientReplied }).await;
}

// ---------------------------------------------------------------------------
// Transitions and approval holds
// ---------------------------------------------------------------------------

/// May `u` move the ticket to `to`? A board with transitions allows only those moves (admins
/// may make any), and a status that holds for approval can't be left while the ticket waits for
/// one. Rules and the sweepers don't ask.
pub async fn check_move(db: &mut PgConnection, u: &User, ticket_id: Uuid, to: Uuid) -> ApiResult<()> {
    let (board, from): (Uuid, Uuid) =
        sqlx::query_as("SELECT board_id, status_id FROM tickets WHERE id = $1").bind(ticket_id).fetch_one(&mut *db).await?;
    if from == to {
        return Ok(());
    }
    if u.require(Role::Admin).is_err() {
        let (limited, allowed): (bool, bool) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM board_transitions WHERE board_id = $1),
                    EXISTS (SELECT 1 FROM board_transitions WHERE board_id = $1 AND from_status_id = $2 AND to_status_id = $3)",
        )
        .bind(board)
        .bind(from)
        .bind(to)
        .fetch_one(&mut *db)
        .await?;
        if limited && !allowed {
            return Err(ApiError::Field("status", "this board doesn't allow that move".into()));
        }
    }
    let held: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM status_approval_holds WHERE status_id = $1)").bind(from).fetch_one(&mut *db).await?;
    if held && crate::ticket_approvals::waiting(db, ticket_id).await? {
        return Err(ApiError::Field("status", "this ticket is waiting for approval".into()));
    }
    Ok(())
}

/// For `/tickets/meta`: `{ transitions: { board_id: { from_status_id: [to_status_id] } },
/// approval_holds: [status_id] }`. A board missing from `transitions` allows any move.
pub async fn workflow(db: &sqlx::PgPool) -> sqlx::Result<Value> {
    let rows: Vec<(Uuid, Uuid, Vec<Uuid>)> = sqlx::query_as(
        "SELECT board_id, from_status_id, array_agg(to_status_id ORDER BY to_status_id) FROM board_transitions GROUP BY 1, 2",
    )
    .fetch_all(db)
    .await?;
    let mut boards: serde_json::Map<String, Value> = serde_json::Map::new();
    for (b, from, to) in rows {
        let e = boards.entry(b.to_string()).or_insert_with(|| json!({}));
        e[from.to_string()] = json!(to);
    }
    let holds: Vec<Uuid> = sqlx::query_scalar("SELECT status_id FROM status_approval_holds").fetch_all(db).await?;
    Ok(json!({ "transitions": boards, "approval_holds": holds }))
}

// ---------------------------------------------------------------------------
// Dry run
// ---------------------------------------------------------------------------

/// Which of the last 200 tickets (that `scope` may see) the rule's board limit and conditions
/// match now. Time clocks aren't checked.
pub async fn dry_run(st: &AppState, rule: &Rule, scope: Option<&[Uuid]>) -> anyhow::Result<Vec<Value>> {
    let ids: Vec<(Uuid, i64, String)> = sqlx::query_as(
        "SELECT id, number, subject FROM tickets WHERE merged_into IS NULL AND ($1::uuid[] IS NULL OR client_id = ANY($1))
          ORDER BY created_at DESC LIMIT 200",
    )
    .bind(scope)
    .fetch_all(&st.db)
    .await?;
    let mut conn = st.db.acquire().await?;
    let now = Utc::now();
    let mut out = vec![];
    for (id, number, subject) in ids {
        let Some(mut f) = facts(&mut conn, id).await? else { continue };
        if !rule.on_board(f.board_id) {
            continue;
        }
        prepare(&mut conn, &rule.conditions, &mut f, now).await?;
        if matches(&rule.conditions, &f) {
            out.push(json!({ "id": id, "number": number, "subject": subject }));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// The sweeper
// ---------------------------------------------------------------------------

/// Whether a time trigger's clock has run out. `start` is the ticket's creation (for the SLA
/// share), `anchor` when the clock started (the due date for `due_in`, the resolve deadline
/// for `sla_percent`).
pub fn clock_due(cfg: &TimeCfg, start: DateTime<Utc>, anchor: DateTime<Utc>, now: DateTime<Utc>, cal: &Calendar) -> bool {
    match cfg.kind.as_str() {
        "due_in" => now + Duration::minutes(cfg.minutes) >= anchor,
        "sla_percent" => {
            let total = (anchor - start).num_seconds();
            total > 0 && (now - start).num_seconds() * 100 >= cfg.percent * total
        }
        _ => {
            let elapsed = if cfg.business { cal.between(anchor, now) } else { (now - anchor).num_seconds() };
            elapsed >= cfg.minutes * 60
        }
    }
}

/// The anchor of each time trigger, and what else must hold (on the inner and outer query).
fn time_sql(kind: &str) -> (&'static str, &'static str, &'static str) {
    match kind {
        "in_status" => (
            "coalesce((SELECT max(e.created_at) FROM ticket_events e WHERE e.ticket_id = t.id AND e.kind = 'change' AND e.data ->> 'field' = 'status'), t.created_at)",
            "",
            "",
        ),
        "no_staff_reply" => (
            "(SELECT max(e.created_at) FROM ticket_events e WHERE e.ticket_id = t.id AND e.kind IN ('created', 'message'))",
            "",
            "AND NOT EXISTS (SELECT 1 FROM ticket_events r WHERE r.ticket_id = x.id AND r.kind IN ('reply', 'resolution') AND r.public
                                AND r.author_id IS NOT NULL AND r.created_at >= x.anchor)",
        ),
        "no_client_reply" => (
            "(SELECT max(e.created_at) FROM ticket_events e WHERE e.ticket_id = t.id AND e.kind IN ('reply', 'resolution') AND e.public AND e.author_id IS NOT NULL)",
            "",
            "AND NOT EXISTS (SELECT 1 FROM ticket_events r WHERE r.ticket_id = x.id AND r.kind = 'message' AND r.created_at > x.anchor)",
        ),
        "due_in" => ("t.due_at", "", ""),
        "sla_percent" => ("t.resolve_by", "AND t.sla_paused_at IS NULL", ""),
        _ => (
            "coalesce((SELECT max(e.created_at) FROM ticket_events e WHERE e.ticket_id = t.id AND e.kind = 'change' AND e.data ->> 'field' = 'assignee'), t.created_at)",
            "AND t.assignee_id IS NULL",
            "",
        ),
    }
}

/// Runs the time rules on open tickets whose clocks ran out. Returns how many runs.
pub async fn sweep_time(st: &AppState) -> anyhow::Result<usize> {
    let rules = load_rules(&st.db, "time").await?;
    let now = Utc::now();
    let mut runs = 0;
    for rule in rules {
        let Some(cfg) = &rule.time else { continue };
        let (anchor, inner, outer) = time_sql(&cfg.kind);
        let ready = match cfg.kind.as_str() {
            "due_in" => "x.anchor <= now() + make_interval(mins => $3)",
            "sla_percent" => "x.anchor > x.created_at AND $3::int >= 0",
            _ => "x.anchor <= now() - make_interval(mins => $3)",
        };
        let sql = format!(
            "SELECT x.id, x.created_at, x.anchor, x.sla_policy_id FROM (
                SELECT t.id, t.created_at, t.sla_policy_id, {anchor} AS anchor FROM tickets t JOIN board_statuses s ON s.id = t.status_id
                 WHERE t.merged_into IS NULL AND s.category NOT IN ('resolved', 'closed') {inner}
                   AND (cardinality($1::uuid[]) = 0 OR t.board_id = ANY($1))) x
              WHERE x.anchor IS NOT NULL AND {ready} {outer}
                AND NOT EXISTS (SELECT 1 FROM ticket_rule_fired f WHERE f.rule_id = $2 AND f.ticket_id = x.id AND f.anchor >= x.anchor)
              ORDER BY x.anchor LIMIT 2000"
        );
        #[allow(clippy::type_complexity)]
        let due: Vec<(Uuid, DateTime<Utc>, DateTime<Utc>, Option<Uuid>)> = sqlx::query_as(AssertSqlSafe(sql))
            .bind(&rule.board_ids)
            .bind(rule.id)
            .bind(cfg.minutes.clamp(0, 525_600) as i32)
            .fetch_all(&st.db)
            .await?;
        let mut cals: HashMap<Option<Uuid>, Calendar> = HashMap::new();
        for (id, created, anchor, policy) in due {
            let mut conn = st.db.acquire().await?;
            if cfg.business && !cals.contains_key(&policy) {
                cals.insert(policy, calendar_for(&mut conn, cfg.calendar_id, policy).await?);
            }
            let cal = cals.get(&policy).cloned().unwrap_or_else(Calendar::always);
            if !clock_due(cfg, created, anchor, now, &cal) {
                continue;
            }
            let Some(mut f) = facts(&mut conn, id).await? else { continue };
            prepare(&mut conn, &rule.conditions, &mut f, now).await?;
            if !matches(&rule.conditions, &f) {
                continue;
            }
            drop(conn);
            // Once per clock, whether it worked or not: a failing rule isn't retried every minute.
            sqlx::query(
                "INSERT INTO ticket_rule_fired (rule_id, ticket_id, anchor) VALUES ($1, $2, $3)
                 ON CONFLICT (rule_id, ticket_id) DO UPDATE SET anchor = EXCLUDED.anchor",
            )
            .bind(rule.id)
            .bind(id)
            .bind(anchor)
            .execute(&st.db)
            .await?;
            if execute(st, &rule, id, "time").await.is_ok() {
                tickets::announce(st, id).await;
            }
            runs += 1;
        }
    }
    Ok(runs)
}

#[derive(sqlx::FromRow)]
struct Waiting {
    id: Uuid,
    number: i64,
    subject: String,
    board_id: Uuid,
    client_id: Option<Uuid>,
    remind_days: i32,
    reminders: i16,
    reminded: i16,
}

/// Waiting on the client: after the board's `waiting_remind_days` remind them, up to
/// `waiting_reminders` times; after that, if the board says so, resolve the ticket. A client
/// reply moves the ticket out of Waiting, which resets the count.
pub async fn sweep_waiting(st: &AppState) -> anyhow::Result<usize> {
    let due: Vec<Waiting> = sqlx::query_as(
        "SELECT t.id, t.number, t.subject, t.board_id, t.client_id, b.waiting_remind_days AS remind_days, b.waiting_reminders AS reminders,
                t.waiting_reminded AS reminded
           FROM tickets t JOIN boards b ON b.id = t.board_id JOIN board_statuses s ON s.id = t.status_id
          WHERE s.category = 'waiting_client' AND t.merged_into IS NULL AND b.waiting_remind_days IS NOT NULL AND t.waiting_since IS NOT NULL
            AND (t.waiting_reminded < b.waiting_reminders OR b.waiting_close)
            AND t.waiting_since <= now() - make_interval(days => b.waiting_remind_days * (t.waiting_reminded + 1))
          ORDER BY t.waiting_since LIMIT 200",
    )
    .fetch_all(&st.db)
    .await?;
    let mut done = 0;
    for w in due {
        let to = ticket_mail::client_address(st, w.id).await?;
        let brand = crate::email::brand(st);
        let mut tx = st.db.begin().await?;
        if w.reminded < w.reminders {
            let n = sqlx::query("UPDATE tickets SET waiting_reminded = waiting_reminded + 1 WHERE id = $1 AND waiting_reminded = $2 AND waiting_since IS NOT NULL")
                .bind(w.id)
                .bind(w.reminded)
                .execute(&mut *tx)
                .await?
                .rows_affected();
            if n == 0 {
                continue;
            }
            let k = w.reminded + 1;
            let body = match &to {
                Some(a) => format!("Reminder {k} of {} sent to {a}.", w.reminders),
                None => format!("Reminder {k} of {} due, but there's no address to send it to.", w.reminders),
            };
            tickets::add_event(&mut tx, w.id, "reminder", false, &Author::system("Waiting on client"), &body, json!({ "reason": "waiting_client", "reminder": k }))
                .await?;
            tx.commit().await?;
            if let Some(a) = to {
                // T1: switch to email templates (waiting_reminder).
                ticket_mail::queue(
                    st,
                    Mail {
                        ticket_id: Some(w.id),
                        to: vec![a],
                        subject: format!("Re: {} [T-{}]", w.subject, w.number),
                        body: format!(
                            "{}\n\nWe're still waiting to hear from you about ticket T-{}: {}.\n\nReply to this email to carry on; we'll pick it up from there.\n\n{brand}\n",
                            crate::email::REPLY_MARKER,
                            w.number,
                            w.subject
                        ),
                        purpose: "reminder",
                        event: "waiting_reminder",
                        client_id: w.client_id,
                        threaded: true,
                    },
                )
                .await?;
            }
        } else {
            let Some(resolved) = tickets::status_of(&mut tx, w.board_id, "resolved").await? else { continue };
            let author = Author::system("Waiting on client");
            tickets::set_status(&mut tx, w.id, resolved, &author).await?;
            let days = w.remind_days as i64 * (w.reminders as i64 + 1);
            tickets::add_event(
                &mut tx,
                w.id,
                "reminder",
                false,
                &author,
                &format!("Resolved: no reply from the client in {days} days."),
                json!({ "reason": "waiting_closed" }),
            )
            .await?;
            tx.commit().await?;
            if let Some(a) = to {
                // T1: switch to email templates (waiting_closed).
                ticket_mail::queue(
                    st,
                    Mail {
                        ticket_id: Some(w.id),
                        to: vec![a],
                        subject: format!("Re: {} [T-{}]", w.subject, w.number),
                        body: format!(
                            "{}\n\nWe haven't heard back about ticket T-{}: {}, so we've marked it resolved.\n\nIf you still need help, reply to this email and we'll reopen it.\n\n{brand}\n",
                            crate::email::REPLY_MARKER,
                            w.number,
                            w.subject
                        ),
                        purpose: "reminder",
                        event: "waiting_closed",
                        client_id: w.client_id,
                        threaded: true,
                    },
                )
                .await?;
            }
        }
        tickets::announce(st, w.id).await;
        done += 1;
    }
    Ok(done)
}

/// One pass: time rules, waiting on the client, resolved → closed, recurring tickets, and the
/// run log's pruning.
pub async fn sweep(st: &AppState) {
    if let Err(e) = sweep_time(st).await {
        warn!("ticket rules, time triggers: {e:#}");
    }
    if let Err(e) = sweep_waiting(st).await {
        warn!("waiting-on-client reminders: {e:#}");
    }
    if let Err(e) = tickets::auto_close(st, st.cfg.ticket_close_days).await {
        warn!("closing resolved tickets: {e:#}");
    }
    if let Err(e) = crate::ticket_recurring::run_due(st).await {
        warn!("recurring tickets: {e:#}");
    }
    if let Err(e) = sqlx::query("DELETE FROM ticket_rule_runs WHERE at < now() - interval '30 days'").execute(&st.db).await {
        warn!("pruning rule runs: {e}");
    }
}

/// Every minute (`RMM_RULES_SWEEP_SECS` for tests).
pub async fn run(st: Arc<AppState>) {
    let secs = std::env::var("RMM_RULES_SWEEP_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(60u64).max(1);
    let mut tick = tokio::time::interval(StdDuration::from_secs(secs));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        sweep(&st).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn rule(cond: Value) -> Group {
        serde_json::from_value(cond).unwrap()
    }

    fn facts() -> Facts {
        Facts {
            board_id: Some(Uuid::from_u128(1)),
            status_category: "open".into(),
            priority: 2,
            source: "email".into(),
            subject: "Backup failed on FS01".into(),
            body: "The nightly job stopped.".into(),
            sender: "ann@client.example".into(),
            recipients: vec!["help@msp.example".into()],
            contact_vip: true,
            tags: vec![Uuid::from_u128(7)],
            category_ids: vec![Uuid::from_u128(30), Uuid::from_u128(3)],
            fields: HashMap::from([("contract_hours".to_string(), json!(12)), ("site_code".to_string(), json!("LON"))]),
            approval: "none".into(),
            ..Default::default()
        }
    }

    #[test]
    fn conditions() {
        let f = facts();
        let yes = |c: Value| assert!(matches(&rule(c.clone()), &f), "{c}");
        let no = |c: Value| assert!(!matches(&rule(c.clone()), &f), "{c}");
        yes(json!({ "match": "all", "items": [] }));
        yes(json!({ "match": "any", "items": [] }));
        yes(json!({ "items": [{ "field": "priority", "op": "in", "value": [1, 2] }, { "field": "source", "op": "is", "value": "email" }] }));
        no(json!({ "items": [{ "field": "priority", "op": "in", "value": [1, 2] }, { "field": "source", "op": "is", "value": "alert" }] }));
        yes(json!({ "match": "any", "items": [{ "field": "priority", "op": "is", "value": 4 }, { "field": "contact_vip", "op": "is", "value": true }] }));
        yes(json!({ "items": [{ "field": "priority", "op": "lte", "value": 2 }] }));
        no(json!({ "items": [{ "field": "priority", "op": "gte", "value": 3 }] }));
        yes(json!({ "items": [{ "field": "subject", "op": "contains", "value": "BACKUP" }] }));
        yes(json!({ "items": [{ "field": "subject", "op": "matches", "value": "backup*fs??" }] }));
        yes(json!({ "items": [{ "field": "subject", "op": "regex", "value": "(?i)fail(ed|ure)" }] }));
        no(json!({ "items": [{ "field": "body", "op": "not_contains", "value": "nightly" }] }));
        yes(json!({ "items": [{ "field": "sender", "op": "ends_with", "value": "@client.example" }] }));
        yes(json!({ "items": [{ "field": "recipient", "op": "is", "value": "HELP@msp.example" }] }));
        no(json!({ "items": [{ "field": "recipient", "op": "not_contains", "value": "msp" }] }));
        yes(json!({ "items": [{ "field": "board", "op": "is", "value": Uuid::from_u128(1) }] }));
        yes(json!({ "items": [{ "field": "owner", "op": "not_set" }] }));
        no(json!({ "items": [{ "field": "owner", "op": "set" }] }));
        // A category matches its subcategories' tickets.
        yes(json!({ "items": [{ "field": "category", "op": "is", "value": Uuid::from_u128(3) }] }));
        yes(json!({ "items": [{ "field": "tag", "op": "has", "value": [Uuid::from_u128(7)] }] }));
        no(json!({ "items": [{ "field": "tag", "op": "not_has", "value": [Uuid::from_u128(7), Uuid::from_u128(8)] }] }));
        yes(json!({ "items": [{ "field": "custom", "name": "contract_hours", "op": "gte", "value": "10" }] }));
        yes(json!({ "items": [{ "field": "custom", "name": "site_code", "op": "is", "value": "lon" }] }));
        no(json!({ "items": [{ "field": "custom", "name": "missing", "op": "set" }] }));
        yes(json!({ "items": [{ "field": "approval", "op": "is", "value": "none" }] }));
        // Nested: all of (any of (P1, VIP), not the alerts source).
        yes(json!({ "items": [
            { "match": "any", "items": [{ "field": "priority", "op": "is", "value": 1 }, { "field": "contact_vip", "op": "is", "value": true }] },
            { "field": "source", "op": "is_not", "value": "alert" }] }));
    }

    #[test]
    fn business_hours_condition() {
        let mut f = facts();
        let cal = Uuid::from_u128(9);
        let g = rule(json!({ "items": [{ "field": "business_hours", "op": "out", "value": cal }] }));
        f.open.insert(Some(cal), true);
        assert!(!matches(&g, &f));
        f.open.insert(Some(cal), false);
        assert!(matches(&g, &f));
    }

    #[test]
    fn validation() {
        let ok = |t: &str, cfg: Value, c: Value, a: Value| validate(t, &cfg, &rule(c), &serde_json::from_value::<Vec<Action>>(a).unwrap());
        let note = json!([{ "type": "add_note", "body": "hi" }]);
        assert!(ok("created", json!({}), json!({ "items": [] }), note.clone()).is_ok());
        assert!(ok("nope", json!({}), json!({ "items": [] }), note.clone()).is_err());
        assert!(ok("created", json!({}), json!({ "items": [] }), json!([])).is_err(), "needs an action");
        assert!(ok("created", json!({}), json!({ "items": [{ "field": "subject", "op": "regex", "value": "(" }] }), note.clone()).is_err());
        assert!(ok("created", json!({}), json!({ "items": [{ "field": "subject", "op": "regex", "value": "a".repeat(301) }] }), note.clone()).is_err());
        assert!(ok("created", json!({}), json!({ "items": [{ "field": "priority", "op": "is", "value": 7 }] }), note.clone()).is_err());
        assert!(ok("created", json!({}), json!({ "items": [{ "field": "board", "op": "is", "value": "x" }] }), note.clone()).is_err());
        assert!(ok("created", json!({}), json!({ "items": [{ "field": "nope", "op": "is", "value": 1 }] }), note.clone()).is_err());
        assert!(ok("created", json!({}), json!({ "items": [] }), json!([{ "type": "drop" }])).is_err(), "drop is for mail only");
        assert!(ok("email_received", json!({}), json!({ "items": [] }), json!([{ "type": "drop" }])).is_ok());
        assert!(ok("email_received", json!({}), json!({ "items": [] }), json!([{ "type": "drop" }, { "type": "add_note", "body": "x" }])).is_err());
        assert!(ok("time", json!({ "kind": "in_status", "minutes": 60 }), json!({ "items": [] }), note.clone()).is_ok());
        assert!(ok("time", json!({ "kind": "in_status", "minutes": 0 }), json!({ "items": [] }), note.clone()).is_err());
        assert!(ok("time", json!({ "kind": "sla_percent", "percent": 75 }), json!({ "items": [] }), note.clone()).is_ok());
        assert!(ok("time", json!({ "kind": "soon" }), json!({ "items": [] }), note.clone()).is_err());
        assert!(ok("updated", json!({ "fields": ["status", "priority"] }), json!({ "items": [] }), note.clone()).is_ok());
        assert!(ok("updated", json!({ "fields": ["colour"] }), json!({ "items": [] }), note.clone()).is_err());
        assert!(ok("created", json!({}), json!({ "items": [] }), json!([{ "type": "set_priority", "step": -1 }])).is_ok());
        assert!(ok("created", json!({}), json!({ "items": [] }), json!([{ "type": "set_priority" }])).is_err());
        assert!(ok("created", json!({}), json!({ "items": [] }), json!([{ "type": "send_mail", "to": "address", "address": "x", "subject": "s", "body": "b" }])).is_err());
        assert!(ok("created", json!({}), json!({ "items": [] }), json!([{ "type": "send_mail", "to": "address", "address": "a@b.io", "subject": "s", "body": "b" }])).is_ok());
        // Deeply nested groups are refused.
        let deep = json!({ "items": [{ "items": [{ "items": [{ "items": [] }] }] }] });
        assert!(ok("created", json!({}), deep, note).is_err());
    }

    #[test]
    fn glob_and_hosts() {
        assert!(glob("*fail*", "Backup FAILED"));
        assert!(glob("a?c", "abc"));
        assert!(!glob("a?c", "abbc"));
        assert!(glob("*", ""));
        let agents = vec![(Uuid::from_u128(1), "FS01.corp.local".to_string()), (Uuid::from_u128(2), "web-02".to_string()), (Uuid::from_u128(3), "db".to_string())];
        assert_eq!(hosts_named("Disk full on fs01, also WEB-02.", &agents), vec![Uuid::from_u128(1), Uuid::from_u128(2)]);
        assert!(hosts_named("dbx is slow", &agents).is_empty());
    }

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn time_clocks() {
        // Monday to Friday, 09:00-17:00 UTC.
        let mut hours: crate::sla::Hours = Default::default();
        for d in hours.iter_mut().take(5) {
            d.push((9 * 60, 17 * 60));
        }
        let office = Calendar::new(Tz::UTC, hours, Default::default());
        let fri_4pm = utc("2026-01-09T16:00:00Z");
        let cfg = TimeCfg { kind: "in_status".into(), minutes: 120, business: true, ..Default::default() };
        // Friday 16:00 + two business hours is Monday 10:00.
        assert!(!clock_due(&cfg, fri_4pm, fri_4pm, utc("2026-01-12T09:30:00Z"), &office));
        assert!(clock_due(&cfg, fri_4pm, fri_4pm, utc("2026-01-12T10:00:00Z"), &office));
        let wall = TimeCfg { business: false, ..cfg.clone() };
        assert!(clock_due(&wall, fri_4pm, fri_4pm, utc("2026-01-09T18:00:00Z"), &office));
        let due = TimeCfg { kind: "due_in".into(), minutes: 60, ..Default::default() };
        assert!(!clock_due(&due, fri_4pm, utc("2026-01-09T18:00:00Z"), fri_4pm, &office));
        assert!(clock_due(&due, fri_4pm, utc("2026-01-09T17:00:00Z"), fri_4pm, &office));
        let sla = TimeCfg { kind: "sla_percent".into(), percent: 75, ..Default::default() };
        let start = Utc.with_ymd_and_hms(2026, 1, 9, 8, 0, 0).unwrap();
        let resolve_by = Utc.with_ymd_and_hms(2026, 1, 9, 12, 0, 0).unwrap();
        assert!(!clock_due(&sla, start, resolve_by, utc("2026-01-09T10:59:00Z"), &office));
        assert!(clock_due(&sla, start, resolve_by, utc("2026-01-09T11:00:00Z"), &office));
    }

    #[tokio::test]
    async fn rules_never_trigger_rules() {
        // Inside a rule run, the guard is set: fire returns before touching anything.
        let inside = IN_RULE.scope((), async { IN_RULE.try_with(|_| ()).is_ok() }).await;
        assert!(inside);
        assert!(IN_RULE.try_with(|_| ()).is_err(), "and only there");
    }

    #[test]
    fn actions_parse() {
        let a: Vec<Action> = serde_json::from_value(json!([
            { "type": "set_priority", "step": -1 }, { "type": "link_agents" }, { "type": "set_owner", "user_id": null },
            { "type": "send_mail", "to": "team", "subject": "s", "body": "b" }
        ]))
        .unwrap();
        assert_eq!(a[0], Action::SetPriority { priority: None, step: Some(-1) });
        assert_eq!(a[1], Action::LinkAgents);
        assert_eq!(a[2], Action::SetOwner { user_id: None });
        assert_eq!(serde_json::to_value(&a[1]).unwrap(), json!({ "type": "link_agents" }));
    }
}
