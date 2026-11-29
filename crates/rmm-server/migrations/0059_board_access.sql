-- Ticketing revamp T6: restricted boards.
--
-- A restricted board's tickets are visible only to admins and to the users and teams on its
-- access list. Everyone else gets nothing from it anywhere: lists, counts, search, reports,
-- notifications, mail to the team or followers, webhooks and the API. Client portal contacts are
-- unaffected (they see their own company's tickets whatever the board).

ALTER TABLE boards ADD COLUMN restricted boolean NOT NULL DEFAULT false;

CREATE TABLE board_access (
    id        uuid PRIMARY KEY,
    board_id  uuid NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
    team_id   uuid REFERENCES teams(id) ON DELETE CASCADE,
    user_id   uuid REFERENCES users(id) ON DELETE CASCADE,
    added_at  timestamptz NOT NULL DEFAULT now(),
    CHECK ((team_id IS NULL) <> (user_id IS NULL))
);
CREATE UNIQUE INDEX board_access_team ON board_access (board_id, team_id) WHERE team_id IS NOT NULL;
CREATE UNIQUE INDEX board_access_user ON board_access (board_id, user_id) WHERE user_id IS NOT NULL;
CREATE INDEX board_access_by_team ON board_access (team_id) WHERE team_id IS NOT NULL;
CREATE INDEX board_access_by_user ON board_access (user_id) WHERE user_id IS NOT NULL;

-- The one definition of who may see a board's tickets. Request paths load the boards a user may
-- not see once per request (`User::hidden_boards`); background paths (notifications, mail to staff,
-- Web Push) call this with the recipient.
CREATE FUNCTION ticket_board_visible(board uuid, usr uuid) RETURNS boolean
    LANGUAGE sql STABLE AS $$
    SELECT coalesce((SELECT NOT b.restricted FROM boards b WHERE b.id = board), true)
        OR EXISTS (SELECT 1 FROM users u WHERE u.id = usr AND u.role = 'admin')
        OR EXISTS (SELECT 1 FROM board_access a
                    WHERE a.board_id = board
                      AND (a.user_id = usr OR a.team_id IN (SELECT m.team_id FROM team_members m WHERE m.user_id = usr)))
$$;
