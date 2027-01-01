//! Named appearances shared by mimic graphics, with the conditions that change them.
use super::{DB, Error};
use crate::scada::{valid_id, valid_name};
use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{SqliteConnection, SqlitePool, types::Json as Stored};
use std::collections::HashSet;

/// Theme colours, so a style stays readable in both the dark and the light theme.
#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub(super) enum Colour {
    Blue,
    Cyan,
    Green,
    Yellow,
    Orange,
    Red,
    Purple,
    Gray,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Look {
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<Colour>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<Colour>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fill: Option<Colour>,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    blink: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    hidden: bool,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum When {
    Ge,
    Le,
    Eq,
    Ne,
    Alarm,
    Bad,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Condition {
    /// Another point as `plc/tag`. By default the graphic's own point decides.
    #[serde(skip_serializing_if = "Option::is_none")]
    point: Option<String>,
    when: When,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<Value>,
    #[serde(default)]
    look: Look,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Style {
    id: String,
    name: String,
    #[serde(default)]
    look: Look,
    /// The first condition that holds is applied on top of `look`.
    #[serde(default)]
    conditions: Vec<Condition>,
}

impl Look {
    fn valid(&self) -> bool {
        self.label
            .as_ref()
            .is_none_or(|text| valid_name(text) && text.chars().count() <= 12)
    }
}
impl Condition {
    fn valid(&self) -> bool {
        let value = match self.when {
            When::Alarm | When::Bad => self.value.is_none(),
            When::Ge | When::Le => self.value.as_ref().is_some_and(Value::is_number),
            When::Eq | When::Ne => self.value.as_ref().is_some_and(|v| match v {
                Value::String(text) => text.chars().count() <= 250,
                other => other.is_number() || other.is_boolean(),
            }),
        };
        let point = self.point.as_ref().is_none_or(|point| {
            point
                .split_once('/')
                .is_some_and(|(plc, tag)| valid_id(plc) && valid_id(tag))
        });
        value && point && self.look.valid()
    }
}

pub(super) async fn load(db: &mut SqliteConnection) -> Result<Vec<Style>, Error> {
    let row: Option<Stored<Vec<Style>>> =
        sqlx::query_scalar("SELECT styles FROM scada_styles WHERE id=1")
            .fetch_optional(db)
            .await
            .map_err(|_| DB)?;
    Ok(row.map(|r| r.0).unwrap_or_default())
}

pub(super) async fn list(State(db): State<SqlitePool>) -> Result<Json<Vec<Style>>, Error> {
    load(&mut *db.acquire().await.map_err(|_| DB)?)
        .await
        .map(Json)
}

pub(super) async fn save(
    State(db): State<SqlitePool>,
    Json(styles): Json<Vec<Style>>,
) -> Result<Error, Error> {
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    if styles.len() > 50
        || !styles.iter().all(|s| {
            valid_id(&s.id)
                && ids.insert(&s.id)
                && valid_name(&s.name)
                && s.name.chars().count() <= 30
                && names.insert(s.name.trim())
                && s.look.valid()
                && s.conditions.len() <= 20
                && s.conditions.iter().all(Condition::valid)
        })
    {
        return Err(Error::BAD_REQUEST);
    }
    sqlx::query(
        "INSERT INTO scada_styles(id,styles) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET styles=excluded.styles",
    )
    .bind(Stored(styles))
    .execute(&db)
    .await
    .map_err(|_| DB)?;
    Ok(Error::NO_CONTENT)
}
