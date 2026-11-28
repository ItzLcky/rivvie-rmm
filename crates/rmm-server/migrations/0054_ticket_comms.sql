-- Ticketing revamp T1: conversation and email (docs/design/ticketing-revamp.md).
--
-- Email templates per event (built-in defaults live in code, a row overrides), mail on entering
-- a status, signatures, blocked senders, HTML and CC on outbound mail, and the notification
-- preferences for mentions and followed tickets. Event bodies stay as written; Markdown ones
-- carry data.format = 'md', and mentions, pins and edits live in ticket_events.data too.

-- One row per event that has been edited; no row: the built-in default.
CREATE TABLE email_templates (
    event      text PRIMARY KEY CHECK (event IN (
        'ticket_created', 'reply', 'resolved', 'closed', 'waiting_reminder', 'waiting_closed',
        'assigned', 'mention', 'follow', 'approval_request', 'approval_result', 'survey', 'sla_warning',
        'client_message', 'follow_up', 'forward')),
    subject    text NOT NULL CHECK (char_length(subject) BETWEEN 1 AND 300),
    body_md    text NOT NULL CHECK (char_length(body_md) <= 20000),
    enabled    boolean NOT NULL DEFAULT true,
    updated_at timestamptz NOT NULL DEFAULT now(),
    updated_by uuid REFERENCES users(id) ON DELETE SET NULL
);

-- Entering a status mails these people with this template.
CREATE TABLE board_status_notifications (
    status_id      uuid NOT NULL REFERENCES board_statuses(id) ON DELETE CASCADE,
    audience       text NOT NULL CHECK (audience IN ('contact', 'cc', 'owner', 'resources', 'team', 'followers')),
    template_event text NOT NULL CHECK (template_event IN (
        'ticket_created', 'reply', 'resolved', 'closed', 'waiting_reminder', 'waiting_closed',
        'assigned', 'mention', 'follow', 'approval_request', 'approval_result', 'survey', 'sla_warning')),
    PRIMARY KEY (status_id, audience)
);
-- Seed: every resolved status tells the contact.
INSERT INTO board_status_notifications (status_id, audience, template_event)
SELECT id, 'contact', 'resolved' FROM board_statuses WHERE category = 'resolved';
-- And so does a resolved status added later (the board editor can take it off again).
CREATE FUNCTION board_status_notify_default() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.category = 'resolved' THEN
        INSERT INTO board_status_notifications (status_id, audience, template_event) VALUES (NEW.id, 'contact', 'resolved')
        ON CONFLICT DO NOTHING;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER board_status_notify_default AFTER INSERT ON board_statuses
    FOR EACH ROW EXECUTE FUNCTION board_status_notify_default();

-- Status changes waiting for their mail: written by tickets::set_status in the changing
-- transaction, expanded into email_messages by the outbox worker. `skip` lists the audiences
-- already reached (a reply sent in the same step).
CREATE TABLE ticket_status_mail (
    id         bigserial PRIMARY KEY,
    ticket_id  uuid NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
    status_id  uuid NOT NULL REFERENCES board_statuses(id) ON DELETE CASCADE,
    skip       text[] NOT NULL DEFAULT '{}',
    created_at timestamptz NOT NULL DEFAULT now()
);

-- Markdown, appended to the technician's replies.
ALTER TABLE users ADD COLUMN signature text NOT NULL DEFAULT '' CHECK (char_length(signature) <= 2000);

ALTER TABLE company_settings
    -- Used when a technician has none of their own.
    ADD COLUMN email_signature       text NOT NULL DEFAULT '' CHECK (char_length(email_signature) <= 2000),
    -- Inbound: drop signatures ("-- ") and common disclaimers from the stored text.
    ADD COLUMN email_trim_signatures boolean NOT NULL DEFAULT false,
    -- Outbound: the conversation so far under a reply.
    ADD COLUMN email_history         boolean NOT NULL DEFAULT true;

-- Mail from these never opens or updates a ticket: an address, or *@domain.
CREATE TABLE blocked_senders (
    id         uuid PRIMARY KEY,
    pattern    text NOT NULL CHECK (pattern = lower(pattern) AND char_length(pattern) BETWEEN 3 AND 254),
    reason     text NOT NULL DEFAULT '' CHECK (char_length(reason) <= 200),
    created_by uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX blocked_senders_pattern ON blocked_senders (pattern);

-- Outbound mail: an HTML alternative, copies, and inline images (cid → attachment).
ALTER TABLE email_messages
    ADD COLUMN html      text,
    ADD COLUMN bcc_addrs text[] NOT NULL DEFAULT '{}';

-- Being mentioned, and news on a ticket you follow, can be turned off like the others.
ALTER TABLE user_notification_prefs DROP CONSTRAINT user_notification_prefs_event_check;
ALTER TABLE user_notification_prefs ADD CONSTRAINT user_notification_prefs_event_check CHECK (event IN (
    'alert_critical', 'alert_warning', 'page', 'ticket_assigned', 'ticket_reply', 'sla_warning', 'ticket_mention', 'ticket_follow'));
