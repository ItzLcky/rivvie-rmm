-- Ticketing revamp, the ticket workspace (docs/design/ticketing-revamp.md, T4): custom fields on
-- tickets scoped by board and type with a point where they become required, client alert notes,
-- an internal summary on the ticket, and an owner and due date per checklist item. Pinned
-- timeline entries need no schema: `ticket_events.data.pinned`. Presence is in memory only.

-- ---------------------------------------------------------------------------
-- Custom fields on tickets (entity 'ticket', allowed by 0053).
-- ---------------------------------------------------------------------------

ALTER TABLE custom_fields
    -- The boards and ticket types it applies to. Empty: every board / every type (and tickets
    -- without a type).
    ADD COLUMN board_ids       uuid[] NOT NULL DEFAULT '{}',
    ADD COLUMN type_ids        uuid[] NOT NULL DEFAULT '{}',
    -- When it must have a value: never, when the ticket is opened, or before it is resolved or
    -- closed.
    ADD COLUMN required_on     text NOT NULL DEFAULT 'never' CHECK (required_on IN ('never', 'create', 'resolve')),
    -- Shown to the client in the portal, and editable by them there (T5).
    ADD COLUMN portal_visible  boolean NOT NULL DEFAULT false,
    ADD COLUMN portal_editable boolean NOT NULL DEFAULT false,
    ADD CONSTRAINT custom_fields_ticket_only CHECK (
        entity = 'ticket' OR (cardinality(board_ids) = 0 AND cardinality(type_ids) = 0 AND required_on = 'never'
                              AND NOT portal_visible AND NOT portal_editable)),
    ADD CONSTRAINT custom_fields_portal_check CHECK (portal_visible OR NOT portal_editable);

-- The ticket list's custom field filter (T2) and "tickets with a value".
CREATE INDEX custom_field_values_by_ticket_field ON custom_field_values (field_id, ticket_id) WHERE ticket_id IS NOT NULL;

-- ---------------------------------------------------------------------------
-- Client alert notes: "No work without a PO", shown as a banner on the client's tickets.
-- ---------------------------------------------------------------------------

CREATE TABLE client_alert_notes (
    id               uuid PRIMARY KEY,
    client_id        uuid NOT NULL REFERENCES clients(id) ON DELETE CASCADE,
    body             text NOT NULL CHECK (char_length(body) BETWEEN 1 AND 500),
    severity         text NOT NULL DEFAULT 'warning' CHECK (severity IN ('info', 'warning', 'danger')),
    show_on_tickets  boolean NOT NULL DEFAULT true,
    created_by       uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX client_alert_notes_client ON client_alert_notes (client_id, created_at);

-- ---------------------------------------------------------------------------
-- The ticket's internal summary: a short state of play for whoever picks it up next, shown
-- pinned at the top of the conversation. Staff only; never in the portal or in mail.
-- ---------------------------------------------------------------------------

ALTER TABLE tickets ADD COLUMN summary text NOT NULL DEFAULT '' CHECK (char_length(summary) <= 4000);

-- ---------------------------------------------------------------------------
-- Checklist items get an owner and a due date (the ticket's Tasks tab).
-- ---------------------------------------------------------------------------

ALTER TABLE ticket_checklist_items
    ADD COLUMN assignee_id uuid REFERENCES users(id) ON DELETE SET NULL,
    ADD COLUMN due_at      timestamptz;
