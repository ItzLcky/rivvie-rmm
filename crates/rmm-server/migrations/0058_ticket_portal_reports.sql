-- Ticketing revamp, portal, knowledge and reporting (docs/design/ticketing-revamp.md, T5): the
-- portal's request catalog (forms with their questions), how often knowledge base articles are
-- used on tickets, and the ticket analysis report for schedules. The service desk dashboard and
-- the portal ticket page need no schema.

-- ---------------------------------------------------------------------------
-- The request catalog: what a client can ask for in the portal, each with its own form.
-- ---------------------------------------------------------------------------

CREATE TABLE request_forms (
    id           uuid PRIMARY KEY,
    name         text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    description  text NOT NULL DEFAULT '' CHECK (char_length(description) <= 500),
    -- A Lucide icon name from the catalog's short list; '' = the default.
    icon         text NOT NULL DEFAULT '' CHECK (char_length(icon) <= 40),
    -- What a request made with it becomes. NULL: the type's default board, else the portal's.
    type_id      uuid REFERENCES ticket_types(id) ON DELETE SET NULL,
    category_id  uuid REFERENCES ticket_categories(id) ON DELETE SET NULL,
    board_id     uuid REFERENCES boards(id) ON DELETE SET NULL,
    -- Its checklist is copied onto the ticket. NULL: the type's template, if any.
    template_id  uuid REFERENCES ticket_templates(id) ON DELETE SET NULL,
    -- The clients that see it. Empty: every client.
    client_ids   uuid[] NOT NULL DEFAULT '{}',
    position     integer NOT NULL DEFAULT 0,
    enabled      boolean NOT NULL DEFAULT true,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX request_forms_order ON request_forms (position, lower(name));

CREATE TABLE request_form_questions (
    id        uuid PRIMARY KEY,
    form_id   uuid NOT NULL REFERENCES request_forms(id) ON DELETE CASCADE,
    position  integer NOT NULL DEFAULT 0,
    label     text NOT NULL CHECK (char_length(label) BETWEEN 1 AND 200),
    help      text NOT NULL DEFAULT '' CHECK (char_length(help) <= 500),
    -- long: several lines; file: attachments on the request; checkbox: yes or no.
    kind      text NOT NULL CHECK (kind IN ('text', 'long', 'number', 'date', 'select', 'checkbox', 'file')),
    -- The choices of a select.
    options   text[] NOT NULL DEFAULT '{}' CHECK (cardinality(options) <= 50),
    required  boolean NOT NULL DEFAULT false,
    -- The answer is stored in this ticket custom field; NULL: appended to the description.
    field_id  uuid REFERENCES custom_fields(id) ON DELETE SET NULL,
    CHECK (kind = 'select' OR cardinality(options) = 0),
    CHECK (kind <> 'file' OR field_id IS NULL)
);
CREATE INDEX request_form_questions_form ON request_form_questions (form_id, position);

-- ---------------------------------------------------------------------------
-- Knowledge on tickets: each time an article is linked or pasted into a ticket, and each time
-- a client opens one the portal suggested while they were writing a request.
-- ---------------------------------------------------------------------------

CREATE TABLE kb_article_uses (
    id          bigserial PRIMARY KEY,
    article_id  uuid NOT NULL REFERENCES kb_articles(id) ON DELETE CASCADE,
    ticket_id   uuid REFERENCES tickets(id) ON DELETE SET NULL,
    -- link / content: a technician put it in a reply; suggested: a client opened it from the
    -- portal's suggestions.
    kind        text NOT NULL CHECK (kind IN ('link', 'content', 'suggested')),
    user_id     uuid REFERENCES users(id) ON DELETE SET NULL,
    contact_id  uuid REFERENCES contacts(id) ON DELETE SET NULL,
    created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX kb_article_uses_article ON kb_article_uses (article_id, created_at);

-- ---------------------------------------------------------------------------
-- Scheduled reports: the ticket analysis report (staff figures: never to client contacts, which
-- crate::reports::recipient_rule enforces).
-- ---------------------------------------------------------------------------

ALTER TABLE report_schedules DROP CONSTRAINT report_schedules_report_check;
ALTER TABLE report_schedules ADD CONSTRAINT report_schedules_report_check
    CHECK (report IN ('service_desk', 'utilisation', 'profitability', 'qbr', 'tickets'));
