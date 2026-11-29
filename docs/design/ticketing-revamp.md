# Ticketing revamp: implementation plan

Design record, 2026-11-28. Status: built (T0 to T6, 2026-11-29, unreleased; see [Built](#built) for what differs from the plan and what is left). The goal is a service desk a technician coming from ConnectWise Manage (PSA) or HaloPSA would find complete: the same depth of classification, workflow, communication and list tooling, without their clutter. Branch `ticketing-revamp` from `main` (378b67d).

## Where ticketing stands

Built (see [psa.md](psa.md), migrations `0011`, `0016`, `0017`, `0024`, `0050`, `0052`): contacts, boards with statuses in six categories, a flat global list of ticket types, P1-P4 from impact × urgency, an append-only timeline (reply, note, change, alert, job, session…), attachments, merge, split, bulk edits of status, priority and assignee, full-text search, linked agents and documentation pages, plain-text email both ways (IMAP, webhook, Graph) with threading and loop protection, alert tickets with dedupe, teams, canned responses with simple macros, CSAT, the client portal, SLA policies with calendars and pausing, time entries and timers, templates with checklists, on-call paging for P1s, webhooks.

What it is today is a competent shared inbox. What ConnectWise and Halo add on top, and we lack:

| Area | ConnectWise Manage / HaloPSA | Here today |
|---|---|---|
| Classification | Type → subtype → item per board (CW); ticket types plus a category tree (Halo) | One flat global type list |
| Statuses | Per-status behaviour: client-facing name, SLA clock, notifications, required fields, allowed next statuses | A name and a category |
| People on a ticket | Owner plus extra resources, followers, CC'd contacts | One assignee, one contact |
| Relationships | Parent/child (bundles), related tickets, problem → incidents | Merge only |
| Fields | Custom fields per board or type, required on create or on close | None on tickets (agents, clients, sites only) |
| Dates and budget | Due date, follow-up/snooze, estimated hours against actual | None |
| Billing on the ticket | Agreement picker, billable / no charge override | Decided at timesheet approval only |
| Notes | Discussion, internal and resolution notes; rich text with inline images; @mentions | Plain-text reply and note |
| Email | HTML mail, templates per event, per-status notifications to contact / CC / resources, signatures, CC handling, sender blocking | Plain text, fixed wording, To only |
| Automation | Workflow rules (event or elapsed time + conditions → actions), email parsing rules, auto-assignment, waiting-on-client reminders and auto-close, recurring tickets | Macros run by hand; alert → ticket |
| Approvals | Change and request approvals by a manager or the client | None |
| List | Saved views, filter builder, many columns, grouping, kanban, preview pane, inline edit | Ten fixed tabs, four dropdowns |
| Ticket page | Client and contact context (alerts, contract, recent tickets, their devices), tabs for tasks / time / related / audit, collision warning | Timeline plus a properties card |
| Portal | Request catalog with per-type forms, approvals | One free-text form |
| Reporting | Queue dashboard, ageing, workload, reopen rate, by category | Four reports |
| Access | Boards limited to teams | Client scope only |

## Decisions

- **Evolve, don't rewrite.** The data model's bones are right (timeline, boards, SLA, scope). Every change is additive in a migration; no ticket is renumbered or moved. "Revamp" is the surface and the depth, not a new store.
- **Types stay ITIL kinds; categories are new.** `ticket_types` (Incident, Service request, Problem, Change, Alert) gain defaults and behaviour. A separate `ticket_categories` tree, three levels at most, gives CW's type/subtype/item and Halo's categories. A category can be limited to boards.
- **One owner, many resources.** `tickets.assignee_id` stays the owner (every existing query and "Mine" keeps working). `ticket_assignees` adds further technicians. "Mine" becomes owner or resource.
- **Body format is Markdown** (CommonMark plus tables and strikethrough), stored as written in `ticket_events.body` with `data.format = "md"`; old events have no format and render as plain text. The server renders it to sanitised HTML for email (`pulldown-cmark` + `ammonia`); the web renders with the documentation feature's existing Markdown renderer. No HTML is ever stored or trusted from a client. Inbound HTML mail is converted to Markdown-ish text as today's text path does, with inline images kept as attachments.
- **Rules are a new small engine, not the device automations.** `automations` is keyed on agents and policy items. Ticket rules have their own table, triggers and actions, and one evaluation function called from `tickets.rs` write paths plus a sweeper for the time-based ones. Every action a rule takes is recorded on the timeline as a `rule` event with the rule's name, and a rule can't trigger rules (depth 1) to rule out loops.
- **Status behaviour hangs off the status row**, category stays as the reporting and reopening axis. `sla_pause` moves from "category is waiting_client/resolved/closed" to a per-status flag seeded from that rule, so behaviour is unchanged until someone edits it.
- **Email templates are data** with the same `{{variable}}` syntax as canned responses, one row per event with a built-in default that can be reset. Branding (`branding::resolve`) wraps every template.
- **Presence is ephemeral**: hub events, an in-memory map with a 30 s expiry, nothing in Postgres.
- **Permissions:** one new permission, `desk.manage` (boards, statuses, categories, rules, templates, SLA, mailboxes), granted to admins by default, so a service manager needn't be a full admin. Restricted boards are a visibility filter next to the client scope.
- **Out of scope:** opportunities and quoting, procurement, an AI assistant, live chat, importing from ConnectWise/Halo/Autotask (stays under Integrations in the roadmap), telephony integration (a "phone" source and a quick call log are in).

## Migration numbering

One migration per track, pre-assigned so parallel tracks don't collide. `0053` declares every CHECK union the later ones need, so no later migration re-declares a constraint.

| No. | File | Track | Contents |
|---|---|---|---|
| 0053 | `ticketing_core.sql` | T0 | Categories, type and status behaviour, ticket columns, assignees, followers, links, tags, the full CHECK unions, `desk.manage` |
| 0054 | `ticket_comms.sql` | T1 | Email templates, status notifications, signatures, blocked senders, mentions |
| 0055 | `ticket_views.sql` | T2 | Saved-view defaults and sharing for tickets, kanban ordering |
| 0056 | `ticket_rules.sql` | T3 | Rules, rule runs, recurring tickets, assignment pools, approvals, board transitions |
| 0057 | `ticket_workspace.sql` | T4 | Ticket custom fields scoping, client alert notes, pinned events |
| 0058 | `ticket_portal_reports.sql` | T5 | Request catalog, form questions |
| 0059 | `board_access.sql` | T6 | Restricted boards |

A track that finds it needs a column another track owns asks for it in its report rather than adding a second migration that alters the same table.

## T0. Core model (first, alone)

Everything else builds on this, and it reshapes the two files every track would otherwise fight over.

### Restructure, no behaviour change

- `crates/rmm-server/src/api/tickets.rs` (1,456 lines) becomes `api/tickets/` with `mod.rs` (rows, `COLS`/`FROM`/`VISIBLE`, `fetch`, `visible`), `list.rs`, `detail.rs`, `update.rs`, `events.rs`, `bulk.rs`, `links.rs` (agents, docs, merge, split, and later ticket links), `meta.rs`. Later tracks add files (`rules.rs`, `views.rs`, `presence.rs`…) instead of growing these.
- `web/src/routes/tickets/[id]/+page.svelte` (803 lines) is split into `lib/components/ticket/`: `TicketHeader`, `Timeline`, `TimelineEvent`, `Composer`, `PropertiesPanel`, `SlaPanel`, `AgentsPanel`, `DocsPanel`, `AttachmentsPanel`, `MergeModal`. The page keeps layout and data loading. **T1 owns `Composer` and `TimelineEvent`; T4 owns the page, header and panels.**
- e2e and visual tests must pass unchanged after this step, before any schema work, and it is its own commit.

### Schema (`0053`)

```sql
-- ITIL kinds gain behaviour.
ALTER TABLE ticket_types
    ADD COLUMN description       text NOT NULL DEFAULT '',
    ADD COLUMN default_board_id  uuid REFERENCES boards(id) ON DELETE SET NULL,
    ADD COLUMN default_priority  smallint CHECK (default_priority BETWEEN 1 AND 4),
    ADD COLUMN template_id       uuid REFERENCES ticket_templates(id) ON DELETE SET NULL,
    ADD COLUMN portal_visible    boolean NOT NULL DEFAULT true,
    ADD COLUMN requires_approval boolean NOT NULL DEFAULT false,
    ADD COLUMN archived          boolean NOT NULL DEFAULT false;

-- Category / subcategory / item. depth is 1-3, kept by a trigger from the parent's.
CREATE TABLE ticket_categories (
    id         uuid PRIMARY KEY,
    parent_id  uuid REFERENCES ticket_categories(id) ON DELETE CASCADE,
    name       text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    depth      smallint NOT NULL DEFAULT 1 CHECK (depth BETWEEN 1 AND 3),
    position   integer NOT NULL DEFAULT 0,
    -- Empty: every board.
    board_ids  uuid[] NOT NULL DEFAULT '{}',
    -- Defaults applied when the category is chosen on a new ticket (NULL: leave alone).
    default_priority smallint CHECK (default_priority BETWEEN 1 AND 4),
    default_team_id  uuid REFERENCES teams(id) ON DELETE SET NULL,
    archived   boolean NOT NULL DEFAULT false
);
CREATE UNIQUE INDEX ON ticket_categories (coalesce(parent_id, '00000000-0000-0000-0000-000000000000'), lower(name));

ALTER TABLE board_statuses
    ADD COLUMN portal_label     text NOT NULL DEFAULT '',     -- what the client sees; '' = name
    ADD COLUMN color            text NOT NULL DEFAULT '',     -- a token name from the UI palette, '' = by category
    ADD COLUMN sla_pause        boolean NOT NULL DEFAULT false,
    ADD COLUMN is_default       boolean NOT NULL DEFAULT false, -- new tickets on the board start here
    ADD COLUMN require_resolution boolean NOT NULL DEFAULT false,
    ADD COLUMN require_time     boolean NOT NULL DEFAULT false;
UPDATE board_statuses SET sla_pause = category IN ('waiting_client', 'resolved', 'closed');
-- One default per board: the first 'new' status.

ALTER TABLE boards
    ADD COLUMN auto_close_days     integer CHECK (auto_close_days BETWEEN 1 AND 365),  -- resolved → closed
    ADD COLUMN waiting_remind_days integer CHECK (waiting_remind_days BETWEEN 1 AND 90),
    ADD COLUMN waiting_reminders   smallint NOT NULL DEFAULT 2 CHECK (waiting_reminders BETWEEN 0 AND 5),
    ADD COLUMN waiting_close       boolean NOT NULL DEFAULT false,
    ADD COLUMN mailbox_id          uuid REFERENCES mailboxes(id) ON DELETE SET NULL, -- replies go out from here
    ADD COLUMN archived            boolean NOT NULL DEFAULT false;

ALTER TABLE tickets
    ADD COLUMN category_id       uuid REFERENCES ticket_categories(id) ON DELETE SET NULL,
    ADD COLUMN parent_id         uuid REFERENCES tickets(id) ON DELETE SET NULL,
    ADD COLUMN due_at            timestamptz,
    ADD COLUMN follow_up_at      timestamptz,      -- snoozed until then
    ADD COLUMN estimated_minutes integer CHECK (estimated_minutes >= 0),
    ADD COLUMN contract_id       uuid REFERENCES contracts(id) ON DELETE SET NULL,
    ADD COLUMN billing           text NOT NULL DEFAULT 'default' CHECK (billing IN ('default', 'billable', 'no_charge')),
    ADD COLUMN resolution        text NOT NULL DEFAULT '',
    ADD COLUMN cc                text[] NOT NULL DEFAULT '{}',
    ADD COLUMN waiting_reminded  smallint NOT NULL DEFAULT 0,
    ADD COLUMN waiting_since     timestamptz,
    ADD COLUMN reopens           integer NOT NULL DEFAULT 0,
    ADD COLUMN board_rank        double precision; -- manual order inside a kanban column
CREATE INDEX tickets_parent ON tickets (parent_id) WHERE parent_id IS NOT NULL;
CREATE INDEX tickets_follow_up ON tickets (follow_up_at) WHERE follow_up_at IS NOT NULL;
CREATE INDEX tickets_category ON tickets (category_id) WHERE category_id IS NOT NULL;

ALTER TABLE contacts ADD COLUMN vip boolean NOT NULL DEFAULT false;

CREATE TABLE ticket_assignees (ticket_id, user_id, added_by, added_at, PRIMARY KEY (ticket_id, user_id));
CREATE TABLE ticket_followers (ticket_id, user_id, added_at, PRIMARY KEY (ticket_id, user_id));
CREATE TABLE ticket_links (
    ticket_id uuid, other_id uuid, kind text CHECK (kind IN ('related', 'duplicate', 'caused_by', 'blocks')),
    created_by uuid, created_at timestamptz, PRIMARY KEY (ticket_id, other_id), CHECK (ticket_id <> other_id));
CREATE TABLE ticket_tags (ticket_id uuid, tag_id uuid REFERENCES tags(id) ON DELETE CASCADE, PRIMARY KEY (ticket_id, tag_id));
```

The CHECK unions, declared once here for every track:

- `tickets_source_check`: adds `phone`, `recurring`, `rule`.
- `ticket_events_kind_check`: today's list (read it from the latest migration that declares it) plus `resolution`, `rule`, `link`, `approval`, `forward`, `call`, `reminder`.
- `notifications_event_check`: adds `ticket_mention`, `ticket_follow`, `ticket_assigned`, `ticket_approval`, `ticket_due`.
- `saved_views_page_check`: adds `tickets`.
- `custom_fields_entity_check` and the `custom_field_values` one-of check: add `ticket` (`ticket_id` column, cascade).
- `email_messages.purpose` is free text; document the new values (`status`, `reminder`, `approval`, `forward`, `mention`).

Search: add `resolution` to `tickets_search_base` and to the refresh trigger's column list.

### Server behaviour

- **Create and update** accept the new fields; each change is a `change` event as today. Choosing a type or category applies its defaults only to fields the caller didn't set. `tickets::NewTicket` gains the fields so email, portal, alert, tray and API creation all take them.
- **Category must be valid for the board**; moving a ticket to a board where its category isn't allowed clears it (recorded).
- **Parent/child:** one level (a child can't have children; a parent can't become a child). Resolving or closing a parent offers `cascade: true`, which applies the same status category and the resolution text to open children. A public reply on a parent with `to_children: true` is copied to each child's contact. Merge keeps working and moves children to the surviving ticket.
- **Resolution:** an event kind `resolution` (public by default) sets `tickets.resolution`; moving into a status with `require_resolution` without one is a 400 with a field error; `require_time` needs at least one time entry.
- **Follow-up:** `follow_up_at` in the future hides the ticket from "Open"/"Mine" counts and lists unless `snoozed=1`; a sweeper clears it when due, adds a `reminder` event and notifies the owner. A client message clears it at once.
- **Resources and followers:** endpoints `PUT /tickets/{id}/assignees`, `PUT /tickets/{id}/followers`, `POST/DELETE /tickets/{id}/follow` (self). Replying or being @mentioned makes you a follower. Followers and resources get the notifications the owner gets (T1 sends them).
- **CC:** `tickets.cc` is a validated address list (max 20); inbound mail's Cc addresses are merged in, minus our own mailboxes; public replies copy them (T1 does the sending).
- **SLA:** `sla.rs` reads `board_statuses.sla_pause` instead of the category. Reopen (done → not done) increments `reopens`.
- **`desk.manage`:** `Perm::DeskManage`, default for admins; the service desk settings endpoints accept it in place of the admin role. Update `Perm::ALL` and `Permission` in `web/src/lib/session.svelte.ts`.
- **Settings UI:** Service desk settings gain Categories (a three-level tree editor with drag ordering), richer Types, and per-status options on the board editor.
- **`/tickets/meta`** returns categories (flat with `parent_id`), type defaults, status flags, tags.
- API v1 (`api::public::OPS`) and webhook payloads carry the new fields.

## T1. Conversation and email

Owns `Composer`, `TimelineEvent`, `email.rs` outbound, migration `0054`.

- **Composer:** Markdown with a toolbar (bold, italic, lists, link, code, quote, table), live preview, paste or drop an image to upload and insert it, canned responses and KB article links from a `/` menu, `@` to mention a technician, `#` to reference a ticket (`#10423` links). Three modes, as in ConnectWise: **Reply** (public), **Internal note**, **Resolution**. Recipients line on a reply: To (contact), CC chips (add, remove; remembered on the ticket), "also send to resources". Draft kept per ticket in `localStorage`. Options under the send button: send and set status (split button listing the board's statuses), send and log time (opens `LogTimeModal` with the text).
- **Timeline:** rendered Markdown, inline image thumbnails, filters (All / Conversation / Internal / System), collapse runs of `change` events, pinned events at the top (`data.pinned`, T4 adds the column if needed), quoted earlier mail collapsed, delivery state per recipient, edit of your own note within 15 minutes (`data.edited_at`, original kept in `data.history`), a copy-link per event.
- **Forward / email a third party:** "Email vendor" sends the composed text (optionally quoting selected events) to arbitrary addresses as kind `forward`; their reply threads back into the ticket as an internal message (public only if the sender is the contact or a CC).
- **HTML email:** every outbound ticket mail becomes `multipart/alternative` (text + HTML) built from the template, wrapped in a branded layout (logo, accent, footer from `branding::resolve`), with the conversation so far below the new message, and inline images as `cid:` parts. Threading headers unchanged.
- **Templates:** `email_templates (event PRIMARY KEY, subject, body_md, enabled, updated_at)`, events: `ticket_created` (the auto-reply), `reply`, `resolved`, `closed`, `waiting_reminder`, `waiting_closed`, `assigned` (staff), `mention` (staff), `follow` (staff), `approval_request`, `approval_result`, `survey`, `sla_warning` (staff). Built-in defaults live in code; a row overrides. Variables: `ticket.*` (number, subject, status, priority, url, portal_url), `contact.*`, `client.*`, `technician.*`, `company.*`, `message` (the reply). Settings page with preview against a real ticket and "Send test to me".
- **Status notifications:** `board_status_notifications (status_id, audience CHECK IN ('contact','cc','owner','resources','team','followers'), template_event)`: on entering a status, mail those people. Seeds: Resolved → contact with `resolved`.
- **Signatures:** `users.signature` (Markdown), appended to replies; a company default in service desk settings.
- **Mentions and follows:** `@name` in a note stores `data.mentions = [user ids]`, makes them followers, raises a `ticket_mention` notification (in-app, Web Push through the existing push path, and email by preference).
- **Inbound:** Cc capture; HTML-only mail converted with structure kept (lists, links, tables to text); inline images saved and referenced; signature and disclaimer trimming made a setting; `blocked_senders (pattern, reason)` checked before a ticket is opened (address or `*@domain`), with "Block sender" on a triage ticket; a triage ticket's "Create contact at client…" action that also files the sender's other triage tickets.
- **Tests:** unit tests for Markdown → HTML sanitising (script, `javascript:` links, images limited to `cid:` and our attachment URLs), template rendering and escaping, recipient calculation; e2e in `tests/e2e_parts/ticket_comms.rs` with the existing SMTP sink and GreenMail.

## T2. The ticket list as a workspace

Owns `routes/tickets/+page.svelte`, `TicketTable`, `api/tickets/list.rs`, `api/tickets/bulk.rs`, `api/views.rs` (tickets page), migration `0055`.

- **Views replace the fixed tabs.** A left rail (collapsible; a dropdown on phones) lists: built-in views (My open, My team's, Unassigned, Open, Waiting, Due soon, SLA missed, Following, Snoozed, Triage, Recently resolved, All), then **Boards** (each with its open count), then **Saved views** (mine, shared). A saved view is the page's query string plus columns, grouping and layout, through the existing `saved_views` (page `tickets`), extended with `shared boolean`, `position`, and a per-user default. Counts next to each built-in view from `/tickets/summary` (extended; one query).
- **Filter builder:** a filter bar with chips. Fields: board, status (multi; by name or category), type, category (matches descendants), priority (multi), owner / resource (multi, me, none), team, client, site, contact, source, tags, SLA state (ok / warning / breached / paused), has parent / is parent, created / updated / resolved / due ranges (presets and custom), custom fields (T4 supplies the definitions; the list filters `cf`/`cfv` as agents do), text. All in the URL so views and links work. Server: `ListQuery` takes the multi-valued forms; keep every existing parameter working.
- **Columns:** add category, type, client, site, contact, source, team, resources, due, follow-up, time logged vs estimate, last reply by (client or us), age, tags, CSAT; chooser and order remembered per view. Row markers: unread client reply (bold; `last_public_in_at > coalesce(owner's last view, …)`, tracked in `ticket_reads (ticket_id, user_id, read_at)`), VIP contact, has attachment, child count.
- **Grouping** by status, owner, priority, client, board or category with collapsible group headers and counts (server `group` parameter returning group totals; rows still keyset-paged inside the sort).
- **Kanban:** a layout toggle (List / Board) when one board is selected. Columns are the board's statuses; cards show number, subject, client, priority, SLA, owner avatar; drag between columns changes status (honouring required-resolution rules with a prompt), drag within a column sets `board_rank`. `GET /tickets/kanban?board_id=…` returns the first 50 per status with totals; columns load more on scroll. Keyboard: arrow keys move focus, `m` opens a move menu, so it works without a mouse.
- **Preview pane:** selecting a row (or `Space`) opens a right-hand peek with the last messages, properties and a quick reply/note box, without leaving the list. `Enter` opens the ticket.
- **Inline edits:** status, priority and owner cells open a menu in place.
- **Bulk:** adds board, team, category, tags, resources, follow-up, merge selected into one, link as children of…, reply to all (public reply to each), close with a resolution, and export selected / matching as CSV.
- **Keyboard:** `j`/`k` rows, `x` select, `a` assign to me, `s` status, `p` priority, `r` reply in the peek, `/` search, `g` then a view number. Listed in the existing shortcuts help.
- **Quick create:** `New ticket` stays a button here; T4 owns the form.
- **Tests:** unit tests for the filter SQL builder; e2e in `tests/e2e_parts/ticket_views.rs`; visual baselines for list, grouped list, kanban, peek, phone.

## T3. Workflow and automation

Owns new `ticket_rules.rs`, `api/tickets/rules.rs`, `recurring.rs`, `approvals.rs`, migration `0056`, and the Service desk settings pages for them.

- **Rules** (`ticket_rules`: name, enabled, position, `trigger`, `conditions jsonb`, `actions jsonb`, `stop boolean`, board scope):
  - Triggers: `created`, `updated` (optionally "field X changed"), `client_replied`, `staff_replied`, `email_received` (before the ticket is filed: parsing rules), `time` (evaluated by a sweeper every minute: "in status S for N business hours", "no staff reply for N", "no client reply for N", "due in N", "SLA at N %", "unassigned for N").
  - Conditions: all/any groups over board, status, type, category, priority, source, client, client tag, site, contact VIP, owner, team, subject / body / sender / recipient mailbox (contains, matches, regex with a size and time limit), custom fields, business hours (in / out, by calendar), tags.
  - Actions: set board, status, type, category, priority, owner, team, due date, tags, custom field; assign from a pool; add resources or followers; add an internal note; send a template to contact / owner / team / address; notify a channel; page an on-call policy; apply a ticket template (checklist); create a child ticket; link agents named in the subject; call a webhook; for `email_received`: drop, or file to triage.
  - `ticket_rule_runs` keeps the last 30 days (rule, ticket, when, what it did or why it failed). A **dry run** in the editor lists which of the last 200 tickets would have matched.
  - Seeds (disabled): "P1 unassigned for 15 minutes → notify the team", "Backup failure alerts → Alerts board, category Backup", "VIP contact → priority up one".
- **Assignment pools** (`assignment_pools`: team, method `round_robin | least_open | on_call`, skip people marked away, cap of open tickets per person): used by a board default or a rule action. `users.away_until` with a toggle in the account menu.
- **Waiting on client:** per board (`0053` columns): after `waiting_remind_days` send the `waiting_reminder` template, up to `waiting_reminders` times, then if `waiting_close` resolve with `waiting_closed`. Counts reset on a client reply. Resolved → Closed after `auto_close_days`.
- **Transitions:** `board_transitions (board_id, from_status_id, to_status_id)`; none for a board means any move is allowed (today's behaviour). The status menu only offers allowed moves; the API refuses others; admins and rules may bypass.
- **Recurring tickets** (`ticket_schedules`: template or inline fields, client / site / contact, board, owner or pool, a recurrence in the same form the script schedules use (reuse `schedules` cron parsing and its preview endpoint), timezone, lead time, next run, last ticket, enabled): the sweeper creates the ticket with source `recurring`; a "Recurring" page under Tickets; "Make recurring" from a ticket.
- **Approvals** (`ticket_approvals`: ticket, step, approver user or contact or "client's primary contact", state `pending | approved | rejected | cancelled`, comment, token hash, decided at): request from the ticket or automatically for types with `requires_approval`; approvers get the `approval_request` mail with one-click approve / reject links (token, single use, 14 days) and see it in the portal (T5) or the dashboard ("Approvals" built-in view); the ticket shows the chain; a rule trigger `approval_decided`; statuses can be gated ("can't leave New until approved").
- **Tests:** unit tests for condition evaluation, business-hours time triggers, pool selection, loop guard; e2e in `tests/e2e_parts/ticket_rules.rs` driving the sweeper with the existing test clock hooks.

## T4. Ticket workspace

Owns `routes/tickets/[id]/+page.svelte`, the header and panels, `NewTicket`, `api/tickets/detail.rs`, `presence.rs`, migration `0057`.

- **Layout** (desktop three columns, collapsing to tabs on narrow screens):
  - **Header:** number, subject (inline edit), status as a split button showing allowed next statuses, priority, SLA countdown (the nearest running target, colour by state), owner and resource avatars, Follow, and an actions menu (merge, split, link, make child, make recurring, convert to KB article, convert to project task, print, copy link). Previous / next arrows that walk the list the ticket was opened from (list query kept in `sessionStorage`).
  - **Left: who and what.** Client card (name, site and address, phone, contract and SLA policy, **alert notes**: `client_alert_notes (client_id, body, severity, show_on_tickets)` shown as a banner, e.g. "No work without a PO"), contact card (name, VIP, title, email, phone, portal state; change contact; add CC), the contact's other open tickets and last five closed, **their devices** (agents whose logged-in user or assigned contact matches, one click to link), linked agents with live state and actions (as today), linked documentation, vault shortcuts where permitted.
  - **Centre: tabs.** Conversation (T1's timeline and composer), Tasks (the checklist, with assignee and due per item, add from template), Time & charges (entries, timer, products on the ticket, estimate vs actual bar, billing override and contract picker), Related (parent, children with status and a progress count, linked tickets, merged tickets, tickets on the same devices in the last 30 days, linked alerts), Approvals (when any), Activity (every `change`, `rule`, `sla` event as an audit table with filters).
  - **Right: properties.** Board, status, type, category (cascading picker), priority with impact × urgency, owner, resources, team, due, follow-up (snooze presets: later today, tomorrow, next week, date), estimate, tags, custom fields, source, created / updated / resolved times. Saves field by field as today.
- **Custom fields on tickets:** `custom_fields` with entity `ticket`, scoped by `board_ids`, `type_ids`, with `required_on` (`never | create | resolve`), `portal_visible`, `portal_editable`. Values through the existing `custom_field_values`. Shown in properties, in the new-ticket form, as list columns and filters (T2 reads the definitions from meta), in rule conditions (T3) and webhook payloads.
- **New ticket form** (a full drawer, not a small modal): client → contact (with "new contact" inline) → type and category first, which bring their template, defaults and required custom fields; duplicate warning (open tickets from the same contact or with a similar subject in the last 7 days, with "add to that ticket instead"); devices suggested from the contact; description in the Markdown editor with attachments; owner or "use the board's pool"; due, estimate. A **Log a call** shortcut (source `phone`): the same form reduced to contact, summary and outcome, optionally resolved at once with time logged.
- **Presence:** `POST /tickets/{id}/presence` (viewing | replying) every 15 s while the page is open; the hub fans out `ticket_presence`; the header shows who else is here and the composer warns "Alex is replying". If a reply arrives while you're writing, a banner offers to show it before you send.
- **Pinned events** and a pinned internal summary at the top of the conversation.
- **Convert:** to a KB article (draft prefilled from the subject and resolution, linked back), to a project task (existing projects API).
- **Client and contact pages:** the Tickets tabs get the new table and a "New ticket" prefilled; client settings get alert notes.
- **Tests:** e2e in `tests/e2e_parts/ticket_workspace.rs`; visual baselines for the page at desktop, tablet and phone, each tab, the new-ticket drawer, presence.

## T5. Portal, knowledge and reporting (after T3 and T4)

Migration `0058`. Owns `routes/portal/**`, `api/portal.rs` ticket parts, reports.

- **Request catalog:** `request_forms (id, name, description, icon, type_id, category_id, board_id, template_id, client_ids, position, enabled)` with `request_form_questions` (label, help, kind text/long/number/date/select/checkbox/file, required, maps to a custom field or is appended to the description). The portal's "New request" becomes a catalog of cards, then the form; KB articles matching what's typed are suggested before submit.
- **Portal ticket page:** status by `portal_label`, a progress line, CC management, reopen within the board's window, mark as resolved, approvals (approve / reject with a comment), Markdown rendering, CSAT inline after resolution, the visible custom fields.
- **Knowledge on tickets:** suggested articles in the ticket's left column from the subject and category; "insert link" and "insert content" into a reply; article usage counts.
- **Service desk dashboard** (`/tickets/dashboard`, also a card on the home dashboard): open by status and by board, incoming vs resolved per day, ageing buckets, SLA attainment (response, resolution), unassigned, per-technician workload (open, due today, breaching), oldest waiting-on-client, CSAT. A wallboard mode (`?wall=1`: no chrome, auto-refresh).
- **Reports:** add ticket ageing, tickets by category and type, reopen rate, first-contact resolution, time to first response and resolution percentiles, technician performance, top contacts and devices by tickets; all with the existing CSV / PDF / schedule machinery.

## T6. Access, API and release polish (last)

Migration `0059`.

- **Restricted boards:** `boards.restricted` and `board_access (board_id, team_id)`. A restricted board's tickets are visible to its teams' members and admins only. Implement as one SQL fragment next to `VISIBLE` in `api/tickets/mod.rs` and apply it everywhere tickets are read: list, detail, summary, search and the command palette, time entries' ticket pickers, reports, webhooks, notifications, the kanban, rules' notifications. A unit test greps for `FROM tickets` outside the audited list.
- **API v1 and webhooks:** every new entity (categories, rules, views, approvals, recurring, links, resources, followers) in `api::public::OPS` and the OpenAPI document; new webhook events `ticket.assigned`, `ticket.approval`, `ticket.linked`.
- **Upgrade and restore:** `tests/upgrade.rs` seeds for the new tables; the restore drill's row counts.
- **Docs:** `psa.md` gets a "Ticketing revamp" decisions section; FEATURES, CHANGELOG, ROADMAP, OPERATOR (new settings, templates, rules); this file's status line.
- **Whole-product pass:** the unslop skill's rules on every new label and empty state, accessibility checks on kanban and the composer, and regenerated visual baselines.

## Order and parallelism

| Wave | Tracks | Notes |
|---|---|---|
| 1 | T0 | Alone. Restructure commit, then the core model. Merged before anything else starts. |
| 2 | T1, T2, T3, T4 | In parallel from T0's head, each in its own worktree and its own files. |
| 3 | T5, T6 | After wave 2 is merged. T6 finishes last. |

Shared files every track touches, and how to keep merges small: `api/mod.rs` (routes: add in one contiguous block per track, at the end of the tickets section), `web/src/lib/types.ts` (new types in `web/src/lib/servicedesk/types.ts`, re-exported), `web/tests/visual/mock.ts` (new handlers in `web/tests/visual/mocks/<track>.ts`, registered with one line), `tests/e2e.rs` (one `include!` and one call per track), settings navigation, `CHANGELOG.md` / `FEATURES.md` (left to T6; tracks put their notes in their report).

## Checklist for each track

- `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and the e2e suite (`RMM_E2E_ONLY` narrowed while iterating, full once before reporting).
- Web: `npm run check`, lint, unit tests, and `npm run test:visual:docker` with new baselines for new screens only.
- Every list endpoint keyset-paged through `paging.rs`; every query scoped (`VISIBLE`); every settings write audited; every `*_sealed` column in `rotate::TABLES`.
- New UI uses the existing components in `web/src/lib/ui`, works with the keyboard, at phone width, in both themes.
- No behaviour change for existing API callers: old parameters and response fields stay.
- The NAS has no symlinks: npm with `bin-links=false` only; `CARGO_TARGET_DIR=/home/sean/NAS/DATA/coding/rmm-targets/<track>`.
- Commit on the track's branch; no push.

## What can't be proven here

HTML mail in real Outlook, Gmail and Apple Mail; Graph mailboxes sending multipart mail with inline images; Web Push for mentions on real browsers; rule time triggers over real weeks (covered with the test clock only); kanban with thousands of cards per column on a slow device.

## Built

All seven tracks are built on `ticketing-revamp` (migrations `0053` to `0059`). The decisions made while building are in [psa.md](psa.md#ticketing-revamp-2026-11). Where the build differs from the plan:

- **`board_access`** takes individual users as well as teams (one of the two per row), and the rule is one SQL function, `ticket_board_visible(board, user)`. Admins always see every board. Owners, resources, followers, mentions, approvers and pool picks must be people who may see the board; webhooks go to subscriptions whose creator may see it.
- **Not limited by restricted boards, on purpose:** the client portal (contacts see their own company's tickets), notification channels configured on a board or SLA policy, on-call paging for P1 tickets, and open-ticket counts on settings pages (teams, contacts, SLA policies). A rule's actions run as the system, so a rule can still set an owner who can't see the board (their mail and pushes are still held back).
- **Webhook events:** `ticket.approval` became `ticket.approval_requested` and `ticket.approval_decided`; `ticket.assigned` covers resources as well as the owner.
- **API keys** reach the service desk settings with the `desk.manage` permission on the key; settings that need an admin (custom field definitions) stay out of the public API, since a key never acts as more than a technician.
- **Upgrade test:** the previous release has none of the new tables, so the upgrade job checks what the migrations did to its rows (defaults, the SLA pause, the resolved status mail, unrestricted boards); the restore drill seeds and counts every new table instead.

Left for later: what the section above can't prove here (real mail clients, Graph multipart sending, Web Push on real browsers, time triggers over real weeks, very large kanban columns), and importing from ConnectWise, Halo or Autotask, which stays under Integrations in the roadmap.
