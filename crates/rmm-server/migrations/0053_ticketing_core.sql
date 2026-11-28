-- Ticketing revamp, core model (docs/design/ticketing-revamp.md, T0): categories, type and
-- status behaviour, the new ticket columns, resources, followers, links and tags, and every
-- CHECK union the later ticketing migrations (0054-0059) need, so none of them re-declares a
-- constraint. The `desk.manage` permission (auth::Perm::DeskManage) needs no schema: it is a
-- name in users.permissions, and admins hold it by default.

-- ---------------------------------------------------------------------------
-- Ticket types (the ITIL kinds) gain defaults and behaviour.
-- ---------------------------------------------------------------------------

ALTER TABLE ticket_types
    ADD COLUMN description       text NOT NULL DEFAULT '' CHECK (char_length(description) <= 500),
    -- A new ticket of this type goes to this board, unless the caller chose one.
    ADD COLUMN default_board_id  uuid REFERENCES boards(id) ON DELETE SET NULL,
    -- ... and gets this priority, unless the caller set one (or impact and urgency).
    ADD COLUMN default_priority  smallint CHECK (default_priority BETWEEN 1 AND 4),
    -- Its checklist template (applied by T4's new-ticket form and T3's rules).
    ADD COLUMN template_id       uuid REFERENCES ticket_templates(id) ON DELETE SET NULL,
    -- Offered in the client portal's request form.
    ADD COLUMN portal_visible    boolean NOT NULL DEFAULT true,
    -- New tickets of this type ask for approval (T3).
    ADD COLUMN requires_approval boolean NOT NULL DEFAULT false,
    -- Kept for old tickets, not offered for new ones.
    ADD COLUMN archived          boolean NOT NULL DEFAULT false;

-- ---------------------------------------------------------------------------
-- Categories: category / subcategory / item, three levels at most.
-- ---------------------------------------------------------------------------

CREATE TABLE ticket_categories (
    id               uuid PRIMARY KEY,
    parent_id        uuid REFERENCES ticket_categories(id) ON DELETE CASCADE,
    name             text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    -- 1 for a top-level category; kept from the parent's by the trigger below.
    depth            smallint NOT NULL DEFAULT 1 CHECK (depth BETWEEN 1 AND 3),
    position         integer NOT NULL DEFAULT 0,
    -- The boards it may be used on. Empty: every board. Children inherit their parent's limit
    -- (the API checks the whole path).
    board_ids        uuid[] NOT NULL DEFAULT '{}',
    -- Applied when the category is chosen on a new ticket, to fields the caller left alone.
    default_priority smallint CHECK (default_priority BETWEEN 1 AND 4),
    default_team_id  uuid REFERENCES teams(id) ON DELETE SET NULL,
    archived         boolean NOT NULL DEFAULT false,
    created_at       timestamptz NOT NULL DEFAULT now(),
    CHECK (parent_id IS DISTINCT FROM id)
);
CREATE UNIQUE INDEX ticket_categories_name ON ticket_categories (coalesce(parent_id, '00000000-0000-0000-0000-000000000000'), lower(name));
CREATE INDEX ticket_categories_parent ON ticket_categories (parent_id, position);

-- depth = parent's depth + 1. Moving a category re-derives its subtree's depths, so a move that
-- would put an item below the third level (or make a loop) fails the depth CHECK.
CREATE FUNCTION ticket_categories_depth() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.parent_id IS NULL THEN
        NEW.depth := 1;
    ELSE
        NEW.depth := coalesce((SELECT depth FROM ticket_categories WHERE id = NEW.parent_id), 0) + 1;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER ticket_categories_depth BEFORE INSERT OR UPDATE OF parent_id, depth ON ticket_categories
    FOR EACH ROW EXECUTE FUNCTION ticket_categories_depth();

CREATE FUNCTION ticket_categories_subtree() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.depth IS DISTINCT FROM OLD.depth THEN
        UPDATE ticket_categories SET depth = NEW.depth + 1 WHERE parent_id = NEW.id;
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER ticket_categories_subtree AFTER UPDATE OF parent_id, depth ON ticket_categories
    FOR EACH ROW EXECUTE FUNCTION ticket_categories_subtree();

-- ---------------------------------------------------------------------------
-- Status behaviour. `category` stays the reporting and reopening axis.
-- ---------------------------------------------------------------------------

ALTER TABLE board_statuses
    -- What the client sees in the portal and in mail; '' = the name.
    ADD COLUMN portal_label       text NOT NULL DEFAULT '' CHECK (char_length(portal_label) <= 60),
    -- A colour token from the UI palette; '' = by category.
    ADD COLUMN color              text NOT NULL DEFAULT '' CHECK (color IN ('', 'slate', 'red', 'orange', 'amber', 'green', 'teal', 'blue', 'violet', 'pink')),
    -- The SLA clock stops while a ticket is in this status.
    ADD COLUMN sla_pause          boolean NOT NULL DEFAULT false,
    -- New tickets on the board start here (one per board).
    ADD COLUMN is_default         boolean NOT NULL DEFAULT false,
    -- Moving a ticket here needs a resolution / at least one time entry.
    ADD COLUMN require_resolution boolean NOT NULL DEFAULT false,
    ADD COLUMN require_time       boolean NOT NULL DEFAULT false;

-- Same behaviour as before: these categories paused the clock.
UPDATE board_statuses SET sla_pause = category IN ('waiting_client', 'resolved', 'closed');
-- New tickets started in the first New status (by position, then name).
UPDATE board_statuses s SET is_default = true
  FROM (SELECT DISTINCT ON (board_id) id FROM board_statuses WHERE category = 'new' ORDER BY board_id, position, name) f
 WHERE s.id = f.id;
CREATE UNIQUE INDEX board_statuses_one_default ON board_statuses (board_id) WHERE is_default;

-- ---------------------------------------------------------------------------
-- Board options (the sweepers that use them are T3's).
-- ---------------------------------------------------------------------------

ALTER TABLE boards
    -- Resolved → Closed after this many days. NULL: the server-wide RMM_TICKET_CLOSE_DAYS.
    ADD COLUMN auto_close_days     integer CHECK (auto_close_days BETWEEN 1 AND 365),
    -- Waiting on the client: remind them every N days, up to `waiting_reminders` times, then
    -- (with `waiting_close`) resolve the ticket. NULL: no reminders.
    ADD COLUMN waiting_remind_days integer CHECK (waiting_remind_days BETWEEN 1 AND 90),
    ADD COLUMN waiting_reminders   smallint NOT NULL DEFAULT 2 CHECK (waiting_reminders BETWEEN 0 AND 5),
    ADD COLUMN waiting_close       boolean NOT NULL DEFAULT false,
    -- Replies on this board's tickets go out from this mailbox. NULL: the ticket's own, else SMTP.
    ADD COLUMN mailbox_id          uuid REFERENCES mailboxes(id) ON DELETE SET NULL,
    -- Kept for old tickets, not offered for new ones.
    ADD COLUMN archived            boolean NOT NULL DEFAULT false;

-- ---------------------------------------------------------------------------
-- Ticket columns.
-- ---------------------------------------------------------------------------

ALTER TABLE tickets
    ADD COLUMN category_id       uuid REFERENCES ticket_categories(id) ON DELETE SET NULL,
    -- One level of parent / child: a child has no children, a parent no parent (the API keeps it).
    ADD COLUMN parent_id         uuid REFERENCES tickets(id) ON DELETE SET NULL,
    ADD COLUMN due_at            timestamptz,
    -- Snoozed until then: hidden from the open views and counts.
    ADD COLUMN follow_up_at      timestamptz,
    ADD COLUMN estimated_minutes integer CHECK (estimated_minutes BETWEEN 0 AND 1000000),
    -- The agreement its time bills against. NULL: decided at timesheet approval, as before.
    ADD COLUMN contract_id       uuid REFERENCES contracts(id) ON DELETE SET NULL,
    -- default: as the work type and contract say; billable / no_charge: override for its time.
    ADD COLUMN billing           text NOT NULL DEFAULT 'default' CHECK (billing IN ('default', 'billable', 'no_charge')),
    -- The resolution note's text (the latest `resolution` event).
    ADD COLUMN resolution        text NOT NULL DEFAULT '',
    -- Copied on public replies; inbound mail's Cc addresses are merged in.
    ADD COLUMN cc                text[] NOT NULL DEFAULT '{}' CHECK (cardinality(cc) <= 20),
    -- Waiting-on-client reminders sent since the ticket entered a waiting status (T3).
    ADD COLUMN waiting_reminded  smallint NOT NULL DEFAULT 0,
    ADD COLUMN waiting_since     timestamptz,
    -- Times it went from done (resolved / closed) back to not done.
    ADD COLUMN reopens           integer NOT NULL DEFAULT 0,
    -- Manual order inside a kanban column (T2); NULL sorts by the list order.
    ADD COLUMN board_rank        double precision,
    ADD CONSTRAINT tickets_parent_check CHECK (parent_id IS DISTINCT FROM id);
CREATE INDEX tickets_parent ON tickets (parent_id) WHERE parent_id IS NOT NULL;
CREATE INDEX tickets_follow_up ON tickets (follow_up_at) WHERE follow_up_at IS NOT NULL;
CREATE INDEX tickets_category ON tickets (category_id) WHERE category_id IS NOT NULL;
CREATE INDEX tickets_due ON tickets (due_at) WHERE due_at IS NOT NULL;
CREATE INDEX tickets_contract ON tickets (contract_id) WHERE contract_id IS NOT NULL;

ALTER TABLE contacts ADD COLUMN vip boolean NOT NULL DEFAULT false;

-- Technicians working the ticket besides the owner (tickets.assignee_id).
CREATE TABLE ticket_assignees (
    ticket_id  uuid NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
    user_id    uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    added_by   uuid REFERENCES users(id) ON DELETE SET NULL,
    added_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (ticket_id, user_id)
);
CREATE INDEX ticket_assignees_user ON ticket_assignees (user_id);

-- Staff who get the ticket's notifications without working it.
CREATE TABLE ticket_followers (
    ticket_id  uuid NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
    user_id    uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    added_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (ticket_id, user_id)
);
CREATE INDEX ticket_followers_user ON ticket_followers (user_id);

-- Ticket to ticket, stored once from the side that made it: `ticket_id` is related to /
-- a duplicate of / caused by / blocks `other_id`.
CREATE TABLE ticket_links (
    ticket_id   uuid NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
    other_id    uuid NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
    kind        text NOT NULL CHECK (kind IN ('related', 'duplicate', 'caused_by', 'blocks')),
    created_by  uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (ticket_id, other_id),
    CHECK (ticket_id <> other_id)
);
CREATE INDEX ticket_links_other ON ticket_links (other_id);

-- The MSP-wide tags (0029) on tickets.
CREATE TABLE ticket_tags (
    ticket_id   uuid NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
    tag_id      uuid NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    created_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (ticket_id, tag_id)
);
CREATE INDEX ticket_tags_tag ON ticket_tags (tag_id, ticket_id);

-- ---------------------------------------------------------------------------
-- CHECK unions for every ticketing track (read from 0052, 0024, 0016 and 0029).
-- ---------------------------------------------------------------------------

-- phone: a logged call (T4); recurring: a schedule made it (T3); rule: a rule made it (T3).
ALTER TABLE tickets DROP CONSTRAINT tickets_source_check;
ALTER TABLE tickets ADD CONSTRAINT tickets_source_check
    CHECK (source IN ('dashboard', 'email', 'alert', 'portal', 'api', 'agent', 'phone', 'recurring', 'rule'));

-- resolution: sets tickets.resolution; rule: what a rule did (T3); link: ticket links (T4);
-- approval (T3); forward: mail to a third party (T1); call: a logged call (T4); reminder: a
-- follow-up came due, or a waiting-on-client reminder went out.
ALTER TABLE ticket_events DROP CONSTRAINT ticket_events_kind_check;
ALTER TABLE ticket_events ADD CONSTRAINT ticket_events_kind_check CHECK (kind IN (
    'created', 'reply', 'message', 'note', 'change', 'alert', 'job', 'session', 'merge', 'agent', 'sla', 'split', 'csat', 'time', 'doc',
    'resolution', 'rule', 'link', 'approval', 'forward', 'call', 'reminder'));

ALTER TABLE notifications DROP CONSTRAINT notifications_event_check;
ALTER TABLE notifications ADD CONSTRAINT notifications_event_check CHECK (event IN (
    'opened', 'resolved', 'reminder', 'test', 'sla_warning', 'sla_breach', 'ticket_created',
    'ticket_mention', 'ticket_follow', 'ticket_assigned', 'ticket_approval', 'ticket_due'));

-- The ticket list's saved views (T2).
ALTER TABLE saved_views DROP CONSTRAINT saved_views_page_check;
ALTER TABLE saved_views ADD CONSTRAINT saved_views_page_check CHECK (page IN ('agents', 'tickets'));

-- Custom fields on tickets (T4).
ALTER TABLE custom_fields DROP CONSTRAINT custom_fields_entity_check;
ALTER TABLE custom_fields ADD CONSTRAINT custom_fields_entity_check CHECK (entity IN ('agent', 'client', 'site', 'ticket'));
ALTER TABLE custom_field_values ADD COLUMN ticket_id uuid REFERENCES tickets(id) ON DELETE CASCADE;
ALTER TABLE custom_field_values DROP CONSTRAINT custom_field_values_check;
ALTER TABLE custom_field_values ADD CONSTRAINT custom_field_values_check CHECK (num_nonnulls(agent_id, client_id, site_id, ticket_id) = 1);
CREATE UNIQUE INDEX custom_field_values_ticket ON custom_field_values (ticket_id, field_id) WHERE ticket_id IS NOT NULL;

-- email_messages.purpose stays free text. Besides auto_reply, reply, assigned, client_message,
-- sla, survey, portal_link, invoice, report, low_balance and follow_up, the later tracks use
-- status (a status notification), reminder (waiting on client), approval, forward and mention.
COMMENT ON COLUMN email_messages.purpose IS
    'What an outbound message is: auto_reply, reply, assigned, client_message, sla, follow_up, status, reminder, approval, forward, mention, and the non-ticket kinds';

-- ---------------------------------------------------------------------------
-- Search: the resolution text counts too.
-- ---------------------------------------------------------------------------

CREATE OR REPLACE FUNCTION tickets_search_base(t tickets) RETURNS tsvector LANGUAGE sql STABLE AS $$
    SELECT setweight(to_tsvector('simple', coalesce(t.subject, '')), 'A')
        || setweight(to_tsvector('simple', coalesce((SELECT name || ' ' || email FROM contacts WHERE id = t.contact_id), '')), 'B')
        || setweight(to_tsvector('simple', coalesce(t.requester_name, '') || ' ' || coalesce(t.requester_email, '')), 'B')
        || setweight(to_tsvector('simple', left(coalesce(t.resolution, ''), 20000)), 'B')
$$;
DROP TRIGGER tickets_search_refresh ON tickets;
CREATE TRIGGER tickets_search_refresh BEFORE INSERT OR UPDATE OF subject, contact_id, requester_name, requester_email, resolution ON tickets
    FOR EACH ROW EXECUTE FUNCTION tickets_search_refresh();
