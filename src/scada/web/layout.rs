//! The mimic page and the graphics placed on it.
use super::{DB, Error, styles::Colour};
use crate::scada::valid_id;
use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::HashSet;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Fit {
    Meet,
    Fill,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    title: String,
    width: u32,
    height: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    background: Option<Colour>,
    fit: Fit,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Label,
    Panel,
    Meter,
    Gauge,
    Bar,
    Tank,
    Pump,
    Valve,
    Lamp,
    Video,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Align {
    Left,
    Center,
    Right,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Widget {
    key: String,
    #[serde(rename = "type")]
    kind: Kind,
    /// The point as `plc/tag`, or empty.
    id: String,
    name: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    max: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    style: Option<String>,
    /// Keys of the graphics that this one is connected to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    links: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    align: Option<Align>,
    #[serde(skip_serializing_if = "Option::is_none")]
    split: Option<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cameras: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    locked: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Layout {
    page: Page,
    widgets: Vec<Widget>,
}

fn text(value: &str, max: usize) -> bool {
    value.chars().count() <= max && !value.chars().any(char::is_control)
}

impl Widget {
    fn valid(&self, keys: &HashSet<&str>) -> bool {
        let point = self.id.is_empty()
            || self
                .id
                .split_once('/')
                .is_some_and(|(plc, tag)| valid_id(plc) && valid_id(tag));
        valid_id(&self.key)
            && point
            && text(&self.name, 200)
            && [self.x, self.y].iter().all(|v| (0. ..=7680.).contains(v))
            && [self.w, self.h].iter().all(|v| (10. ..=7680.).contains(v))
            && self.max.is_finite()
            && self.max > 0.
            && self.style.as_deref().is_none_or(valid_id)
            && self.links.len() <= 40
            && self.links.iter().all(|k| keys.contains(k.as_str()))
            && self.size.is_none_or(|v| (8..=300).contains(&v))
            && self.split.is_none_or(|v| matches!(v, 1 | 2 | 4 | 6 | 9))
            && self.cameras.len() <= 9
            && self.cameras.iter().all(|c| c.is_empty() || valid_id(c))
            && (self.kind == Kind::Video || self.split.is_none() && self.cameras.is_empty())
    }
}

/// The stored value as it is. Pages can still convert the older plain list.
pub(super) async fn load(db: &mut SqliteConnection) -> Result<Value, Error> {
    let row: Option<String> = sqlx::query_scalar("SELECT widgets FROM scada_layout WHERE id=1")
        .fetch_optional(db)
        .await
        .map_err(|_| DB)?;
    match row {
        Some(text) => serde_json::from_str(&text).map_err(|_| DB),
        None => Ok(Value::Null),
    }
}

pub(super) async fn get(State(db): State<SqlitePool>) -> Result<Json<Value>, Error> {
    load(&mut *db.acquire().await.map_err(|_| DB)?)
        .await
        .map(Json)
}

pub(super) async fn save(
    State(db): State<SqlitePool>,
    Json(layout): Json<Layout>,
) -> Result<Error, Error> {
    let keys: HashSet<&str> = layout.widgets.iter().map(|w| w.key.as_str()).collect();
    if !text(&layout.page.title, 60)
        || !(320..=7680).contains(&layout.page.width)
        || !(240..=4320).contains(&layout.page.height)
        || layout.widgets.len() > 200
        || keys.len() != layout.widgets.len()
        || !layout.widgets.iter().all(|w| w.valid(&keys))
    {
        return Err(Error::BAD_REQUEST);
    }
    sqlx::query("INSERT INTO scada_layout(id,widgets) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET widgets=excluded.widgets")
        .bind(sqlx::types::Json(layout))
        .execute(&db)
        .await
        .map_err(|_| DB)?;
    Ok(Error::NO_CONTENT)
}
