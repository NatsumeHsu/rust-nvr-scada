//! Named sets of points that trend charts share.
use super::{DB, Error, Version, agree, version};
use crate::scada::{valid_id, valid_name};
use axum::{Json, extract::State, http::HeaderMap};
use serde::Deserialize;
use serde_json::Value;
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    id: String,
    name: String,
    /// Points as `plc/tag`, in the order of the curves.
    points: Vec<String>,
}

pub(super) async fn list(State(db): State<SqlitePool>) -> Result<(Version, Json<Value>), Error> {
    let value = load(&mut *db.acquire().await.map_err(|_| DB)?).await?;
    Ok((version(&value), Json(value)))
}

pub(crate) async fn load(db: &mut SqliteConnection) -> Result<Value, Error> {
    let row: Option<String> = sqlx::query_scalar("SELECT groups FROM scada_groups WHERE id=1")
        .fetch_optional(db)
        .await
        .map_err(|_| DB)?;
    match row {
        Some(text) => serde_json::from_str(&text).map_err(|_| DB),
        None => Ok(Value::Array(Vec::new())),
    }
}

/// The group at fault and what is wrong with it.
pub(crate) fn check(value: &Value) -> Result<(), (String, String)> {
    let list = value
        .as_array()
        .ok_or((String::new(), "格式不正確".to_owned()))?;
    if list.len() > 100 {
        return Err((String::new(), "最多 100 個".into()));
    }
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for item in list {
        let id = item["id"].as_str().unwrap_or_default();
        let g = Group::deserialize(item).map_err(|e| (id.into(), e.to_string()))?;
        let mut points = HashSet::new();
        if !(valid_id(&g.id)
            && ids.insert(g.id)
            && valid_name(&g.name)
            && g.name.chars().count() <= 30
            && names.insert(g.name.trim().to_owned())
            // A chart can show eight curves that are still easy to tell apart.
            && (1..=8).contains(&g.points.len())
            && g.points
                .iter()
                .all(|p| super::layout::point(p) && points.insert(p)))
        {
            return Err((id.into(), "名稱不可重複，且需有 1 到 8 個不同的點位".into()));
        }
    }
    Ok(())
}

pub(super) async fn save(
    State(db): State<SqlitePool>,
    headers: HeaderMap,
    Json(value): Json<Value>,
) -> Result<(Error, Version), Error> {
    check(&value).map_err(|_| Error::BAD_REQUEST)?;
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await.map_err(|_| DB)?;
    agree(&headers, &load(&mut tx).await?)?;
    store(&mut tx, &value).await?;
    tx.commit().await.map_err(|_| DB)?;
    Ok((Error::NO_CONTENT, version(&value)))
}

pub(crate) async fn store(db: &mut SqliteConnection, value: &Value) -> Result<(), Error> {
    sqlx::query("INSERT INTO scada_groups(id,groups) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET groups=excluded.groups")
        .bind(value.to_string())
        .execute(db)
        .await
        .map_err(|_| DB)?;
    Ok(())
}
