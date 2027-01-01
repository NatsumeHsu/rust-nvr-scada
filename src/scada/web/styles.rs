//! Named appearances shared by mimic graphics, with the conditions that change them.
use super::{DB, Error, Version, agree, version};
use crate::scada::{valid_id, valid_name};
use axum::{Json, extract::State, http::HeaderMap};
use serde::Deserialize;
use serde_json::Value;
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::HashSet;

/// A theme colour, which suits both the dark and the light theme, or `#rrggbb`.
#[derive(Deserialize)]
#[serde(try_from = "String")]
pub(super) struct Paint;
impl TryFrom<String> for Paint {
    type Error = &'static str;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        let theme = [
            "ink", "muted", "surface", "line", "blue", "cyan", "green", "yellow", "orange", "red",
            "purple", "gray",
        ];
        let custom = text
            .strip_prefix('#')
            .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()));
        if custom || theme.contains(&text.as_str()) {
            Ok(Self)
        } else {
            Err("unknown colour")
        }
    }
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Motion {
    /// Stops the motion of the normal state.
    None,
    Blink,
    Pulse,
    Spin,
    Shake,
    Float,
    Glow,
}

// Saving only checks these types, so some fields are never read.
#[allow(dead_code)]
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Look {
    text: Option<Paint>,
    fill: Option<Paint>,
    border: Option<Paint>,
    image: Option<i64>,
    back_image: Option<i64>,
    label: Option<String>,
    blink: bool,
    animation: Option<Motion>,
    /// How long one round of the animation takes.
    seconds: Option<f64>,
    hidden: bool,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum When {
    Ge,
    Le,
    Eq,
    Ne,
    Alarm,
    Bad,
}

/// A further condition of an event.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Test {
    point: Option<String>,
    when: When,
    value: Option<Value>,
}

/// An event: conditions, and the look while they hold.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Condition {
    /// Another point as `plc/tag`. By default the graphic's own point decides.
    point: Option<String>,
    when: When,
    value: Option<Value>,
    #[serde(default)]
    more: Vec<Test>,
    /// One condition is enough. Otherwise all of them must hold.
    #[serde(default)]
    #[allow(dead_code)]
    any: bool,
    #[serde(default)]
    look: Look,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Style {
    id: String,
    name: String,
    #[serde(default)]
    look: Look,
    /// While the mouse is on the graphic.
    hover: Option<Look>,
    /// While the mouse button is down on it.
    press: Option<Look>,
    /// The first condition that holds is applied on top of `look`.
    #[serde(default)]
    conditions: Vec<Condition>,
}

impl Look {
    fn valid(&self) -> bool {
        self.label
            .as_ref()
            .is_none_or(|text| valid_name(text) && text.chars().count() <= 100)
            && self.seconds.is_none_or(|s| (0.1..=60.).contains(&s))
    }
    /// A graphic that vanishes under the mouse would flicker.
    fn valid_touched(&self) -> bool {
        self.valid() && !self.hidden
    }
}
fn tests(point: &Option<String>, when: &When, value: &Option<Value>) -> bool {
    let compares = match when {
        When::Alarm | When::Bad => value.is_none(),
        When::Ge | When::Le => value.as_ref().is_some_and(Value::is_number),
        When::Eq | When::Ne => value.as_ref().is_some_and(|v| match v {
            Value::String(text) => text.chars().count() <= 250,
            other => other.is_number() || other.is_boolean(),
        }),
    };
    compares
        && point.as_ref().is_none_or(|point| {
            point
                .split_once('/')
                .is_some_and(|(plc, tag)| valid_id(plc) && valid_id(tag))
        })
}
impl Condition {
    fn valid(&self) -> bool {
        tests(&self.point, &self.when, &self.value)
            && self.more.len() < 10
            && self.more.iter().all(|t| tests(&t.point, &t.when, &t.value))
            && self.look.valid()
    }
}

pub(crate) async fn load(db: &mut SqliteConnection) -> Result<Value, Error> {
    let row: Option<String> = sqlx::query_scalar("SELECT styles FROM scada_styles WHERE id=1")
        .fetch_optional(db)
        .await
        .map_err(|_| DB)?;
    match row {
        Some(text) => serde_json::from_str(&text).map_err(|_| DB),
        None => Ok(Value::Array(Vec::new())),
    }
}

pub(super) async fn list(State(db): State<SqlitePool>) -> Result<(Version, Json<Value>), Error> {
    let value = load(&mut *db.acquire().await.map_err(|_| DB)?).await?;
    Ok((version(&value), Json(value)))
}

/// The style at fault and what is wrong with it.
pub(crate) fn check(value: &Value) -> Result<(), (String, String)> {
    let list = value
        .as_array()
        .ok_or((String::new(), "格式不正確".to_owned()))?;
    if list.len() > 50 {
        return Err((String::new(), "最多 50 個".into()));
    }
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for item in list {
        let id = item["id"].as_str().unwrap_or_default();
        let s = Style::deserialize(item).map_err(|e| (id.into(), e.to_string()))?;
        if !(valid_id(&s.id)
            && ids.insert(s.id)
            && valid_name(&s.name)
            && s.name.chars().count() <= 30
            && names.insert(s.name.trim().to_owned())
            && s.look.valid()
            && s.hover.as_ref().is_none_or(Look::valid_touched)
            && s.press.as_ref().is_none_or(Look::valid_touched)
            && s.conditions.len() <= 20
            && s.conditions.iter().all(Condition::valid))
        {
            return Err((id.into(), "名稱、條件或比較值不符合規則".into()));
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
    sqlx::query(
        "INSERT INTO scada_styles(id,styles) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET styles=excluded.styles",
    )
    .bind(value.to_string())
    .execute(db)
    .await
    .map_err(|_| DB)?;
    Ok(())
}
