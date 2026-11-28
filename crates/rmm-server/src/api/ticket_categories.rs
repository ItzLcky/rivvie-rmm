//! Ticket categories: category › subcategory › item, three levels at most, each optionally
//! limited to some boards and carrying defaults for new tickets. Edited as a whole tree.

use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::auth::{self, User};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// At most this many categories in all.
const MAX: usize = 500;

#[derive(Serialize, sqlx::FromRow)]
pub struct CategoryRow {
    id: Uuid,
    parent_id: Option<Uuid>,
    name: String,
    depth: i16,
    position: i32,
    board_ids: Vec<Uuid>,
    default_priority: Option<i16>,
    default_team_id: Option<Uuid>,
    archived: bool,
}

/// Every category, parents before children, siblings in order.
pub async fn all(db: &sqlx::PgPool) -> sqlx::Result<Vec<CategoryRow>> {
    sqlx::query_as(
        "WITH RECURSIVE tree AS (
             SELECT c.*, ARRAY[c.position, 0, 0] AS sort, ARRAY[lower(c.name)] AS names FROM ticket_categories c WHERE c.parent_id IS NULL
             UNION ALL
             SELECT c.*, CASE t.depth WHEN 1 THEN ARRAY[t.sort[1], c.position, 0] ELSE ARRAY[t.sort[1], t.sort[2], c.position] END,
                    t.names || lower(c.name)
               FROM ticket_categories c JOIN tree t ON c.parent_id = t.id)
         SELECT id, parent_id, name, depth, position, board_ids, default_priority, default_team_id, archived
           FROM tree ORDER BY sort, names",
    )
    .fetch_all(db)
    .await
}

pub async fn list(State(st): State<Arc<AppState>>, _u: User) -> ApiResult<Json<Vec<CategoryRow>>> {
    Ok(Json(all(&st.db).await?))
}

#[derive(Deserialize)]
pub struct CategoriesIn {
    /// The whole tree, parents before their children; siblings in display order. Existing
    /// categories left out are deleted (their tickets keep no category).
    categories: Vec<CategoryIn>,
}

#[derive(Deserialize)]
pub struct CategoryIn {
    /// Existing category; omit for a new one.
    id: Option<Uuid>,
    /// How the others refer to this one as `parent`: its id, or any string for a new one.
    key: String,
    /// The parent's `key`; omit for a top-level category.
    parent: Option<String>,
    name: String,
    #[serde(default)]
    board_ids: Vec<Uuid>,
    default_priority: Option<i16>,
    default_team_id: Option<Uuid>,
    #[serde(default)]
    archived: bool,
}

/// Depth of each item (1-3) and its parent's index, or why the tree is invalid.
fn shape(items: &[CategoryIn]) -> Result<Vec<(usize, Option<usize>)>, String> {
    let mut index: HashMap<&str, usize> = HashMap::new();
    let mut out: Vec<(usize, Option<usize>)> = vec![];
    let mut sibling_names: HashMap<(Option<usize>, String), ()> = HashMap::new();
    for (i, c) in items.iter().enumerate() {
        let name = c.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() || name.chars().count() > 80 {
            return Err("category names must be 1-80 characters".into());
        }
        let parent = match c.parent.as_deref() {
            None => None,
            Some(k) => Some(*index.get(k).ok_or_else(|| format!("{name}: its parent must come before it")).map_err(|e: String| e)?),
        };
        let depth = parent.map(|p| out[p].0 + 1).unwrap_or(1);
        if depth > 3 {
            return Err(format!("{name}: categories go three levels deep at most"));
        }
        if sibling_names.insert((parent, name.to_lowercase()), ()).is_some() {
            return Err(format!("two categories in the same place are called {name}"));
        }
        if index.insert(c.key.as_str(), i).is_some() {
            return Err("two categories share a key".into());
        }
        out.push((depth, parent));
    }
    Ok(out)
}

pub async fn save(State(st): State<Arc<AppState>>, u: User, Json(b): Json<CategoriesIn>) -> ApiResult<Json<Vec<CategoryRow>>> {
    u.desk_manage()?;
    if b.categories.len() > MAX {
        return Err(ApiError::BadRequest(format!("at most {MAX} categories")));
    }
    let shape = shape(&b.categories).map_err(ApiError::BadRequest)?;
    for c in &b.categories {
        if c.default_priority.is_some_and(|p| !(1..=4).contains(&p)) {
            return Err(ApiError::BadRequest("default priority must be 1-4".into()));
        }
        if c.board_ids.len() > 100 {
            return Err(ApiError::BadRequest("limit a category to at most 100 boards".into()));
        }
    }
    let mut tx = st.db.begin().await?;
    let keep: Vec<Uuid> = b.categories.iter().filter_map(|c| c.id).collect();
    // Flatten first (and park the names), so moves and renames never collide on the way, and
    // deleting a parent doesn't take a kept child with it.
    sqlx::query("UPDATE ticket_categories SET parent_id = NULL, name = id::text").execute(&mut *tx).await?;
    sqlx::query("DELETE FROM ticket_categories WHERE NOT (id = ANY($1))").bind(&keep).execute(&mut *tx).await?;
    let mut ids: Vec<Uuid> = vec![];
    let mut positions: HashMap<Option<usize>, i32> = HashMap::new();
    for (i, c) in b.categories.iter().enumerate() {
        let (_, parent) = shape[i];
        let parent_id = parent.map(|p| ids[p]);
        let pos = positions.entry(parent).or_insert(0);
        let position = *pos;
        *pos += 1;
        let name = c.name.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut boards = c.board_ids.clone();
        boards.sort();
        boards.dedup();
        let id = match c.id {
            Some(id) => {
                let n = sqlx::query(
                    "UPDATE ticket_categories SET parent_id = $2, name = $3, position = $4, board_ids = $5, default_priority = $6,
                            default_team_id = $7, archived = $8 WHERE id = $1",
                )
                .bind(id)
                .bind(parent_id)
                .bind(&name)
                .bind(position)
                .bind(&boards)
                .bind(c.default_priority)
                .bind(c.default_team_id)
                .bind(c.archived)
                .execute(&mut *tx)
                .await
                .map_err(refs)?
                .rows_affected();
                if n == 0 {
                    return Err(ApiError::NotFound("category"));
                }
                id
            }
            None => {
                let id = Uuid::new_v4();
                sqlx::query(
                    "INSERT INTO ticket_categories (id, parent_id, name, position, board_ids, default_priority, default_team_id, archived)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                )
                .bind(id)
                .bind(parent_id)
                .bind(&name)
                .bind(position)
                .bind(&boards)
                .bind(c.default_priority)
                .bind(c.default_team_id)
                .bind(c.archived)
                .execute(&mut *tx)
                .await
                .map_err(refs)?;
                id
            }
        };
        ids.push(id);
    }
    let unknown: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM (SELECT DISTINCT unnest(board_ids) b FROM ticket_categories) x WHERE NOT EXISTS (SELECT 1 FROM boards WHERE id = x.b)",
    )
    .fetch_one(&mut *tx)
    .await?;
    if unknown > 0 {
        return Err(ApiError::BadRequest("unknown board".into()));
    }
    tx.commit().await?;
    auth::audit(&st.db, Some(u.id), "ticket_categories.update", None, json!({ "categories": b.categories.len() })).await;
    Ok(Json(all(&st.db).await?))
}

fn refs(e: sqlx::Error) -> ApiError {
    match e {
        sqlx::Error::Database(d) if d.is_foreign_key_violation() => ApiError::BadRequest("unknown team".into()),
        e => e.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str, parent: Option<&str>, name: &str) -> CategoryIn {
        CategoryIn {
            id: None,
            key: key.into(),
            parent: parent.map(str::to_string),
            name: name.into(),
            board_ids: vec![],
            default_priority: None,
            default_team_id: None,
            archived: false,
        }
    }

    #[test]
    fn tree_shape() {
        let ok = [item("a", None, "Hardware"), item("b", Some("a"), "Printer"), item("c", Some("b"), "Toner"), item("d", None, "Software")];
        assert_eq!(shape(&ok).unwrap(), vec![(1, None), (2, Some(0)), (3, Some(1)), (1, None)]);
        let deep = [item("a", None, "A"), item("b", Some("a"), "B"), item("c", Some("b"), "C"), item("d", Some("c"), "D")];
        assert!(shape(&deep).unwrap_err().contains("three levels"));
        let orphan = [item("b", Some("a"), "B"), item("a", None, "A")];
        assert!(shape(&orphan).unwrap_err().contains("before"));
        let twins = [item("a", None, "A"), item("b", Some("a"), "Same"), item("c", Some("a"), "same ")];
        assert!(shape(&twins).unwrap_err().contains("same place"));
        // The same name in different places is fine.
        let cousins = [item("a", None, "A"), item("b", None, "B"), item("c", Some("a"), "Other"), item("d", Some("b"), "Other")];
        assert!(shape(&cousins).is_ok());
        assert!(shape(&[item("a", None, "  ")]).is_err());
    }
}
