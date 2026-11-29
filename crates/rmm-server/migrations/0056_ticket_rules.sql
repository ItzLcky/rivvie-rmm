-- Ticketing revamp, workflow and automation (docs/design/ticketing-revamp.md, T3): ticket rules
-- and their run log, assignment pools and "away", board transitions, recurring tickets and
-- approvals. Every CHECK union this needs on older tables (event kinds `rule`, `approval`,
-- `reminder`; sources `recurring`, `rule`; notification events `ticket_approval`, `ticket_due`)
-- was declared by 0053.

-- ---------------------------------------------------------------------------
-- Rules: a trigger, conditions and actions (crate::ticket_rules).
-- ---------------------------------------------------------------------------

CREATE TABLE ticket_rules (
    id              uuid PRIMARY KEY,
    name            text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 120),
    description     text NOT NULL DEFAULT '' CHECK (char_length(description) <= 1000),
    enabled         boolean NOT NULL DEFAULT false,
    -- Rules of one trigger run in this order.
    position        integer NOT NULL DEFAULT 0,
    trigger         text NOT NULL CHECK (trigger IN ('created', 'updated', 'client_replied', 'staff_replied', 'email_received',
                                                     'time', 'approval_decided')),
    -- updated: {"fields": [...]} (empty: any change); time: {"kind", "minutes", "business", "calendar_id"}.
    trigger_config  jsonb NOT NULL DEFAULT '{}',
    -- {"match": "all" | "any", "items": [{"field", "op", "value"} | {"match", "items"}]}
    conditions      jsonb NOT NULL DEFAULT '{"match": "all", "items": []}',
    -- [{"type": ..., ...}]
    actions         jsonb NOT NULL DEFAULT '[]',
    -- When it matches, later rules of the same trigger don't run.
    stop            boolean NOT NULL DEFAULT false,
    -- Empty: every board.
    board_ids       uuid[] NOT NULL DEFAULT '{}',
    created_by      uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX ticket_rules_trigger ON ticket_rules (trigger, position) WHERE enabled;

-- What each rule did, kept 30 days. No ticket for mail a rule dropped before it was filed.
CREATE TABLE ticket_rule_runs (
    id          bigserial PRIMARY KEY,
    rule_id     uuid NOT NULL REFERENCES ticket_rules(id) ON DELETE CASCADE,
    ticket_id   uuid REFERENCES tickets(id) ON DELETE CASCADE,
    trigger     text NOT NULL,
    at          timestamptz NOT NULL DEFAULT now(),
    ok          boolean NOT NULL,
    -- One line per action taken.
    did         text[] NOT NULL DEFAULT '{}',
    error       text
);
CREATE INDEX ON ticket_rule_runs (rule_id, at DESC);
CREATE INDEX ON ticket_rule_runs (ticket_id) WHERE ticket_id IS NOT NULL;
CREATE INDEX ON ticket_rule_runs (at);

-- A time rule fires once per ticket per start of its clock (`anchor`: entering the status, the
-- last reply, the due date...). Kept apart from the pruned run log so an old clock never refires.
CREATE TABLE ticket_rule_fired (
    rule_id     uuid NOT NULL REFERENCES ticket_rules(id) ON DELETE CASCADE,
    ticket_id   uuid NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
    anchor      timestamptz NOT NULL,
    PRIMARY KEY (rule_id, ticket_id)
);

-- ---------------------------------------------------------------------------
-- Assignment pools (crate::ticket_pools) and people away.
-- ---------------------------------------------------------------------------

CREATE TABLE assignment_pools (
    id           uuid PRIMARY KEY,
    name         text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    -- Its members. A pool without a team can't pick anyone.
    team_id      uuid REFERENCES teams(id) ON DELETE SET NULL,
    method       text NOT NULL DEFAULT 'round_robin' CHECK (method IN ('round_robin', 'least_open', 'on_call')),
    -- on_call: whoever this schedule has on call (when they are in the team).
    schedule_id  uuid REFERENCES oncall_schedules(id) ON DELETE SET NULL,
    skip_away    boolean NOT NULL DEFAULT true,
    -- Skip people with this many open tickets or more. NULL: no cap.
    max_open     integer CHECK (max_open BETWEEN 1 AND 10000),
    -- round_robin: who got the last one.
    last_user_id uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX assignment_pools_name ON assignment_pools (lower(name));

-- New unassigned tickets on the board get an owner from this pool.
ALTER TABLE boards ADD COLUMN default_pool_id uuid REFERENCES assignment_pools(id) ON DELETE SET NULL;

-- Away until then: pools skip them. NULL or past: here.
ALTER TABLE users ADD COLUMN away_until timestamptz;

-- ---------------------------------------------------------------------------
-- Transitions: the moves a board allows. None for a board: any move.
-- ---------------------------------------------------------------------------

CREATE TABLE board_transitions (
    board_id        uuid NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
    from_status_id  uuid NOT NULL REFERENCES board_statuses(id) ON DELETE CASCADE,
    to_status_id    uuid NOT NULL REFERENCES board_statuses(id) ON DELETE CASCADE,
    PRIMARY KEY (board_id, from_status_id, to_status_id),
    CHECK (from_status_id <> to_status_id)
);

-- A ticket in one of these statuses can't leave it while it waits for approval.
CREATE TABLE status_approval_holds (
    status_id  uuid PRIMARY KEY REFERENCES board_statuses(id) ON DELETE CASCADE
);

-- ---------------------------------------------------------------------------
-- Recurring tickets (crate::ticket_recurring).
-- ---------------------------------------------------------------------------

CREATE TABLE ticket_schedules (
    id               uuid PRIMARY KEY,
    name             text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 120),
    enabled          boolean NOT NULL DEFAULT true,
    -- The template's subject, body, board, type, priority and checklist; the fields below override.
    template_id      uuid REFERENCES ticket_templates(id) ON DELETE SET NULL,
    subject          text NOT NULL DEFAULT '' CHECK (char_length(subject) <= 300),
    body             text NOT NULL DEFAULT '' CHECK (char_length(body) <= 100000),
    client_id        uuid NOT NULL REFERENCES clients(id) ON DELETE CASCADE,
    site_id          uuid REFERENCES sites(id) ON DELETE SET NULL,
    contact_id       uuid REFERENCES contacts(id) ON DELETE SET NULL,
    board_id         uuid REFERENCES boards(id) ON DELETE SET NULL,
    type_id          uuid REFERENCES ticket_types(id) ON DELETE SET NULL,
    category_id      uuid REFERENCES ticket_categories(id) ON DELETE SET NULL,
    priority         smallint CHECK (priority BETWEEN 1 AND 4),
    assignee_id      uuid REFERENCES users(id) ON DELETE SET NULL,
    pool_id          uuid REFERENCES assignment_pools(id) ON DELETE SET NULL,
    team_id          uuid REFERENCES teams(id) ON DELETE SET NULL,
    -- Five-field cron, as the script schedules (crate::scheduler::next_run).
    cron             text NOT NULL,
    timezone         text NOT NULL DEFAULT 'UTC',
    -- The ticket opens this long before each occurrence, which becomes its due date.
    lead_minutes     integer NOT NULL DEFAULT 0 CHECK (lead_minutes BETWEEN 0 AND 43200),
    next_run_at      timestamptz,
    last_run_at      timestamptz,
    last_ticket_id   uuid REFERENCES tickets(id) ON DELETE SET NULL,
    -- "Make recurring" from this ticket.
    from_ticket_id   uuid REFERENCES tickets(id) ON DELETE SET NULL,
    created_by       uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX ticket_schedules_due ON ticket_schedules (next_run_at) WHERE enabled;

-- ---------------------------------------------------------------------------
-- Approvals (crate::ticket_approvals): a chain of steps, each one approver.
-- ---------------------------------------------------------------------------

CREATE TABLE ticket_approvals (
    id                uuid PRIMARY KEY,
    ticket_id         uuid NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
    step              smallint NOT NULL CHECK (step BETWEEN 1 AND 10),
    -- user or contact; primary_contact is resolved to the client's primary contact when asked.
    approver_kind     text NOT NULL CHECK (approver_kind IN ('user', 'contact', 'primary_contact')),
    user_id           uuid REFERENCES users(id) ON DELETE SET NULL,
    contact_id        uuid REFERENCES contacts(id) ON DELETE SET NULL,
    -- Kept for the timeline when the person is deleted.
    approver_name     text NOT NULL DEFAULT '',
    approver_email    text NOT NULL DEFAULT '',
    state             text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'approved', 'rejected', 'cancelled')),
    comment           text NOT NULL DEFAULT '' CHECK (char_length(comment) <= 5000),
    -- The one-click link's token (sha256), single use; NULL once decided or until its step is reached.
    token_hash        bytea UNIQUE,
    token_expires_at  timestamptz,
    requested_by      uuid REFERENCES users(id) ON DELETE SET NULL,
    requested_at      timestamptz NOT NULL DEFAULT now(),
    -- When the approver was asked (their step was reached).
    asked_at          timestamptz,
    decided_at        timestamptz,
    decided_by_name   text NOT NULL DEFAULT ''
);
CREATE INDEX ON ticket_approvals (ticket_id, step);
CREATE INDEX ticket_approvals_user ON ticket_approvals (user_id) WHERE state = 'pending';

-- ---------------------------------------------------------------------------
-- Seeds, disabled.
-- ---------------------------------------------------------------------------

INSERT INTO ticket_rules (id, name, description, position, trigger, trigger_config, conditions, actions)
VALUES
    (gen_random_uuid(), 'P1 unassigned for 15 minutes', 'Tells the ticket''s team when a P1 still has no owner after 15 minutes.', 0,
     'time', '{"kind": "unassigned", "minutes": 15, "business": false}',
     '{"match": "all", "items": [{"field": "priority", "op": "in", "value": [1]}]}',
     '[{"type": "send_mail", "to": "team", "subject": "P1 still unassigned: {{ticket.number}} {{ticket.subject}}", "body": "Ticket {{ticket.number}} ({{ticket.subject}}) has had no owner for 15 minutes.\n\n{{ticket.url}}"}]'),
    (gen_random_uuid(), 'Backup failure alerts to the Alerts board', 'Files alert tickets about backups on the Alerts board. Add a Backup category to the actions once you have one.', 0,
     'created', '{}',
     '{"match": "all", "items": [{"field": "source", "op": "is", "value": "alert"}, {"field": "subject", "op": "contains", "value": "backup"}]}',
     coalesce((SELECT jsonb_build_array(jsonb_build_object('type', 'set_board', 'board_id', id)) FROM boards WHERE lower(name) = 'alerts' LIMIT 1), '[]')),
    (gen_random_uuid(), 'VIP contact: priority up one', 'Raises new tickets from VIP contacts one priority level.', 1,
     'created', '{}',
     '{"match": "all", "items": [{"field": "contact_vip", "op": "is", "value": true}]}',
     '[{"type": "set_priority", "step": -1}]');
