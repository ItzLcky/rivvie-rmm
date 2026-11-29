//! Assignment pools: who a new ticket goes to. A pool is a team plus a method: round robin,
//! least open tickets, or whoever the pool's on-call schedule has on call (falling back to least
//! open when that person can't take it). People marked away (`users.away_until`) and people at
//! the pool's cap of open tickets are skipped; so is anyone who can't see the ticket's client.
//!
//! Used by a board's default pool (new unassigned tickets) and the rules' "assign from a pool"
//! action, through [`pick`].

use chrono::Utc;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::state::AppState;

pub const METHODS: &[&str] = &["round_robin", "least_open", "on_call"];

/// Someone who could take the ticket.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub id: Uuid,
    pub name: String,
    pub open: i64,
}

/// The choice among eligible candidates (already filtered for away, cap and client).
/// `candidates` are in a stable order (by name); `last` is who got the previous ticket from a
/// round-robin pool; `on_call` whoever the schedule has on call now.
pub fn choose(method: &str, candidates: &[Candidate], last: Option<Uuid>, on_call: Option<Uuid>) -> Option<Uuid> {
    if candidates.is_empty() {
        return None;
    }
    let least = || candidates.iter().min_by_key(|c| c.open).map(|c| c.id);
    match method {
        "round_robin" => {
            let after = last.and_then(|l| candidates.iter().position(|c| c.id == l)).map(|i| i + 1).unwrap_or(0);
            Some(candidates[after % candidates.len()].id)
        }
        "on_call" => on_call.filter(|o| candidates.iter().any(|c| c.id == *o)).or_else(least),
        _ => least(),
    }
}

#[derive(sqlx::FromRow)]
struct Pool {
    method: String,
    schedule_id: Option<Uuid>,
    last_user_id: Option<Uuid>,
}

/// The pool's members who could take a ticket of `client` on `board` now (a restricted board
/// only offers those who may see it).
pub async fn candidates(db: &mut PgConnection, pool_id: Uuid, client: Option<Uuid>, board: Option<Uuid>) -> sqlx::Result<Vec<Candidate>> {
    let rows: Vec<(Uuid, String, i64)> = sqlx::query_as(
        "SELECT u.id, u.name,
                (SELECT count(*) FROM tickets t JOIN board_statuses s ON s.id = t.status_id
                  WHERE t.assignee_id = u.id AND t.merged_into IS NULL AND s.category NOT IN ('resolved', 'closed')) AS open
           FROM assignment_pools p JOIN team_members m ON m.team_id = p.team_id JOIN users u ON u.id = m.user_id
          WHERE p.id = $1 AND NOT u.disabled AND u.role IN ('technician', 'admin')
            AND (NOT p.skip_away OR u.away_until IS NULL OR u.away_until <= now())
            AND (u.role = 'admin' OR u.all_clients OR ($2::uuid IS NOT NULL AND EXISTS
                 (SELECT 1 FROM user_clients uc WHERE uc.user_id = u.id AND uc.client_id = $2)))
            AND ($3::uuid IS NULL OR ticket_board_visible($3, u.id))
          ORDER BY lower(u.name), u.id",
    )
    .bind(pool_id)
    .bind(client)
    .bind(board)
    .fetch_all(&mut *db)
    .await?;
    let cap: Option<i32> = sqlx::query_scalar("SELECT max_open FROM assignment_pools WHERE id = $1").bind(pool_id).fetch_optional(&mut *db).await?.flatten();
    Ok(rows
        .into_iter()
        .filter(|(_, _, open)| cap.is_none_or(|c| *open < c as i64))
        .map(|(id, name, open)| Candidate { id, name, open })
        .collect())
}

/// Picks the owner for a ticket of `client` from the pool and, for round robin, moves the
/// pool's turn on. `None`: nobody can take it (or the pool is gone).
pub async fn pick(st: &AppState, db: &mut PgConnection, pool_id: Uuid, client: Option<Uuid>, board: Option<Uuid>) -> sqlx::Result<Option<Uuid>> {
    let Some(p): Option<Pool> = sqlx::query_as(
        "SELECT method, schedule_id, last_user_id FROM assignment_pools WHERE id = $1 FOR UPDATE",
    )
    .bind(pool_id)
    .fetch_optional(&mut *db)
    .await?
    else {
        return Ok(None);
    };
    let list = candidates(db, pool_id, client, board).await?;
    let on_call = match (p.method.as_str(), p.schedule_id) {
        ("on_call", Some(s)) => crate::oncall::load_schedule(&st.db, s, Utc::now()).await?.and_then(|s| s.on_call(Utc::now())).map(|w| w.0),
        _ => None,
    };
    let chosen = choose(&p.method, &list, p.last_user_id, on_call);
    if let Some(c) = chosen {
        sqlx::query("UPDATE assignment_pools SET last_user_id = $2 WHERE id = $1").bind(pool_id).bind(c).execute(&mut *db).await?;
    }
    Ok(chosen)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(n: u128, open: i64) -> Candidate {
        Candidate { id: Uuid::from_u128(n), name: format!("u{n}"), open }
    }

    #[test]
    fn round_robin_takes_turns() {
        let list = [c(1, 5), c(2, 0), c(3, 9)];
        assert_eq!(choose("round_robin", &list, None, None), Some(Uuid::from_u128(1)));
        assert_eq!(choose("round_robin", &list, Some(Uuid::from_u128(1)), None), Some(Uuid::from_u128(2)));
        assert_eq!(choose("round_robin", &list, Some(Uuid::from_u128(3)), None), Some(Uuid::from_u128(1)), "wraps");
        // The last one left the pool (or is away): start from the top.
        assert_eq!(choose("round_robin", &list, Some(Uuid::from_u128(42)), None), Some(Uuid::from_u128(1)));
        assert_eq!(choose("round_robin", &[], None, None), None);
    }

    #[test]
    fn least_open_and_on_call() {
        let list = [c(1, 5), c(2, 1), c(3, 1)];
        assert_eq!(choose("least_open", &list, None, None), Some(Uuid::from_u128(2)), "ties go to the first by name");
        assert_eq!(choose("on_call", &list, None, Some(Uuid::from_u128(3))), Some(Uuid::from_u128(3)));
        // On call but away, capped or not in the team: the least busy instead.
        assert_eq!(choose("on_call", &list, None, Some(Uuid::from_u128(9))), Some(Uuid::from_u128(2)));
        assert_eq!(choose("on_call", &list, None, None), Some(Uuid::from_u128(2)));
    }
}
