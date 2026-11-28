-- The ticket list as a workspace (docs/design/ticketing-revamp.md, T2): saved views with an
-- order, a column order and a per-user default; unread tracking; kanban ordering.

-- The rail lists the user's views in their own order, then the shared ones.
ALTER TABLE saved_views
    ADD COLUMN position      integer NOT NULL DEFAULT 0,
    -- Column ids in the order shown; NULL keeps the table's own order.
    ADD COLUMN column_order  text[] CHECK (column_order IS NULL OR cardinality(column_order) <= 60);

-- What a list page opens on when its URL names no filters: one of the user's (or a shared)
-- saved views, or a built-in view by name.
CREATE TABLE saved_view_defaults (
    user_id     uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    page        text NOT NULL CHECK (page IN ('agents', 'tickets')),
    view_id     uuid REFERENCES saved_views(id) ON DELETE CASCADE,
    builtin     text CHECK (builtin ~ '^[a-z_]{1,40}$'),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, page),
    CHECK (num_nonnulls(view_id, builtin) = 1)
);

-- When a user last opened a ticket. A client message after the owner's last look (anyone's,
-- while it has no owner) marks the row unread.
CREATE TABLE ticket_reads (
    ticket_id  uuid NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
    user_id    uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    read_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (ticket_id, user_id)
);
CREATE INDEX ticket_reads_user ON ticket_reads (user_id);

-- The latest public message or reply of a ticket (unread markers, "last reply by").
CREATE INDEX ticket_events_public ON ticket_events (ticket_id, id DESC) WHERE public;

-- A kanban column: one status of one board, in manual order.
CREATE INDEX tickets_board_column ON tickets (board_id, status_id, board_rank) WHERE merged_into IS NULL;
