//! The mimic pages and the graphics placed on it.
use super::{DB, Error, Version, agree, styles::Paint, version};
use crate::scada::valid_id;
pub(super) use crate::scada::valid_point as point;
use axum::{
    Json,
    extract::State,
    http::{Extensions, HeaderMap},
};
use serde::Deserialize;
use serde_json::Value;
use sqlx::{SqliteConnection, SqlitePool};
use std::{collections::HashSet, ops::RangeInclusive};

// Saving only checks these types, so some fields are never read.
#[allow(dead_code)]
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Scale {
    Meet,
    Fill,
}

#[allow(dead_code)]
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Fit {
    Contain,
    Cover,
    Fill,
    Tile,
    None,
}

#[allow(dead_code)]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    title: String,
    width: u32,
    height: u32,
    background: Option<Paint>,
    image: Option<i64>,
    image_fit: Option<Fit>,
    fit: Scale,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Label,
    Pipe,
    Video,
    Trend,
    History,
    Alarms,
    Alarmlog,
    Player,
}

/// The live picture of one camera.
#[allow(dead_code)]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Video {
    camera: String,
    fit: Option<Fit>,
    bare: Option<bool>,
    radius: Option<u16>,
}
impl Video {
    fn valid(&self) -> bool {
        (self.camera.is_empty() || valid_id(&self.camera)) && within(&self.radius, 0..=1000)
    }
}

/// A curve of a trend chart.
#[allow(dead_code)]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pen {
    id: String,
    color: Option<Paint>,
}

/// Settings of trend charts and event lists.
#[allow(dead_code)]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Panel {
    title: Option<String>,
    size: Option<u16>,
    back: Option<Paint>,
    #[serde(default)]
    pens: Vec<Pen>,
    /// A shared group of points to show in place of the pens.
    group: Option<String>,
    /// Hide the search row of an event list.
    plain: Option<bool>,
    minutes: Option<u32>,
    low: Option<f64>,
    high: Option<f64>,
    plc: Option<String>,
    camera: Option<String>,
    records: Option<bool>,
    bare: Option<bool>,
}
impl Panel {
    fn valid(&self) -> bool {
        self.title.as_ref().is_none_or(|t| text(t, 60))
            && within(&self.size, 8..=60)
            && self.pens.len() <= 8
            && self.pens.iter().all(|p| point(&p.id))
            && within(&self.minutes, 1..=527_040)
            && self.plc.as_deref().is_none_or(valid_id)
            && self.group.as_deref().is_none_or(valid_id)
            && self.camera.as_deref().is_none_or(valid_id)
            && !matches!((self.low, self.high), (Some(a), Some(b)) if a >= b)
    }
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Shape {
    Straight,
    Poly,
    Ortho,
    Curve,
}

#[allow(dead_code)]
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Cap {
    Round,
    Butt,
    Square,
}

#[allow(dead_code)]
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum When {
    Always,
    On,
}

/// A line or pipe. The points are relative to the position of the graphic.
#[allow(dead_code)]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pipe {
    shape: Shape,
    points: Vec<[f64; 2]>,
    width: Option<f64>,
    color: Option<Paint>,
    line: Option<Line>,
    cap: Option<Cap>,
    vertical: Option<bool>,
    wall: Option<Paint>,
    wall_width: Option<f64>,
    opacity: Option<u8>,
    arrow_start: Option<bool>,
    arrow_end: Option<bool>,
    flow: Option<When>,
    flow_reverse: Option<bool>,
}
impl Pipe {
    fn valid(&self) -> bool {
        (2..=100).contains(&self.points.len())
            && (self.shape != Shape::Straight || self.points.len() == 2)
            && self
                .points
                .iter()
                .flatten()
                .all(|v| (0. ..=7680.).contains(v))
            && within(&self.width, 1. ..=300.)
            && within(&self.wall_width, 0. ..=100.)
            && within(&self.opacity, 0..=100)
    }
}

#[allow(dead_code)]
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Font {
    Sans,
    Serif,
    Mono,
    Kai,
}

#[allow(dead_code)]
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Side {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
    Fill,
}

#[allow(dead_code)]
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Line {
    Solid,
    Dashed,
    Dotted,
    Double,
}

/// Everything about the looks of a text graphic. Absent fields use the default.
#[allow(dead_code)]
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Design {
    font: Option<Font>,
    size: Option<u16>,
    color: Option<Paint>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    align: Option<Side>,
    valign: Option<Side>,
    line: Option<f64>,
    spacing: Option<f64>,
    nowrap: Option<bool>,
    decimals: Option<u8>,
    on_text: Option<String>,
    off_text: Option<String>,

    image: Option<i64>,
    place: Option<Side>,
    image_fit: Option<Fit>,
    image_w: Option<u16>,
    image_h: Option<u16>,
    gap: Option<u16>,
    image_opacity: Option<u8>,
    rotate: Option<i16>,
    flip_x: Option<bool>,
    flip_y: Option<bool>,

    back: Option<Paint>,
    back_opacity: Option<u8>,
    back2: Option<Paint>,
    back_angle: Option<i16>,
    back_image: Option<i64>,
    back_fit: Option<Fit>,
    back_image_opacity: Option<u8>,
    border: Option<Paint>,
    border_width: Option<u16>,
    border_style: Option<Line>,
    radius: Option<u16>,
    padding: Option<u16>,
    shadow: Option<bool>,
}

#[derive(Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
enum On {
    Click,
    Dblclick,
    Down,
    Up,
    Enter,
    Leave,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Do {
    Command,
    Script,
    Program,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Command {
    Page,
    Home,
    Previous,
    Next,
    Details,
    Trend,
    Log,
    Recordings,
    Ack,
    Fullscreen,
    Theme,
}

/// What a mouse event on a graphic does.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Action {
    on: On,
    #[serde(rename = "do")]
    what: Do,
    command: Option<Command>,
    /// The page to open, or the camera whose recordings to show.
    target: Option<String>,
    /// The body of a JavaScript function that runs in the browser.
    code: Option<String>,
    /// A file in the program folder of the server.
    program: Option<String>,
    args: Option<Vec<String>>,
    /// A question to ask first.
    confirm: Option<String>,
}
impl Action {
    fn valid(&self, sheets: &HashSet<&str>) -> bool {
        let own = [
            self.command.is_some(),
            self.code.is_some(),
            self.program.is_some(),
        ];
        let target = self.target.as_deref();
        self.confirm.as_ref().is_none_or(|t| text(t, 200))
            && (self.args.is_none() || self.what == Do::Program)
            && match self.what {
                Do::Command => {
                    own == [true, false, false]
                        && match self.command {
                            Some(Command::Page) => target.is_some_and(|t| sheets.contains(t)),
                            Some(Command::Recordings) => target.is_some_and(valid_id),
                            _ => target.is_none(),
                        }
                }
                Do::Script => {
                    own == [false, true, false]
                        && target.is_none()
                        && self
                            .code
                            .as_ref()
                            .is_some_and(|c| c.chars().count() <= 10_000)
                }
                Do::Program => {
                    own == [false, false, true]
                        && target.is_none()
                        && self
                            .program
                            .as_deref()
                            .is_some_and(crate::web::programs::valid_name)
                        && self.args.as_ref().is_none_or(|list| {
                            list.len() <= 20
                                && list.iter().all(|a| {
                                    a.chars().count() <= 500 && !a.chars().any(char::is_control)
                                })
                        })
                }
            }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Widget {
    key: String,
    #[serde(rename = "type")]
    kind: Kind,
    /// The point as `plc/tag`, or empty.
    id: String,
    /// Further points, for a graphic that shows several.
    #[serde(default)]
    points: Vec<String>,
    name: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    /// Degrees clockwise around the centre.
    angle: Option<f64>,
    style: Option<String>,
    /// Graphics with the same name are selected together while designing.
    group: Option<String>,
    #[serde(default)]
    actions: Vec<Action>,
    /// The page that a click opens, from before there were actions.
    go: Option<String>,
    /// Keys of the graphics that this one is connected to.
    #[serde(default)]
    links: Vec<String>,
    design: Option<Design>,
    pipe: Option<Pipe>,
    panel: Option<Panel>,
    video: Option<Video>,
    #[serde(default)]
    #[allow(dead_code)]
    locked: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sheet {
    id: String,
    page: Page,
    widgets: Vec<Widget>,
}
impl Sheet {
    /// The key of the graphic at fault, or nothing for the page itself.
    fn check(&self, sheets: &HashSet<&str>) -> Result<(), &str> {
        let keys: HashSet<&str> = self.widgets.iter().map(|w| w.key.as_str()).collect();
        let page = valid_id(&self.id)
            && !self.page.title.trim().is_empty()
            && text(&self.page.title, 60)
            && (320..=7680).contains(&self.page.width)
            && (240..=4320).contains(&self.page.height)
            && self.widgets.len() <= 200
            && keys.len() == self.widgets.len();
        let fault = self.widgets.iter().find(|w| {
            !w.valid(&keys)
                || !w.acts(sheets)
                || w.go.as_deref().is_some_and(|page| !sheets.contains(page))
        });
        match fault {
            Some(w) => Err(&w.key),
            None if page => Ok(()),
            None => Err(""),
        }
    }
}

fn text(value: &str, max: usize) -> bool {
    value.chars().count() <= max && !value.chars().any(|c| c.is_control() && c != '\n')
}
fn within<T: PartialOrd>(value: &Option<T>, range: RangeInclusive<T>) -> bool {
    value.as_ref().is_none_or(|v| range.contains(v))
}

impl Design {
    fn valid(&self) -> bool {
        within(&self.size, 6..=500)
            && within(&self.line, 0.5..=5.)
            && within(&self.spacing, -20. ..=100.)
            && within(&self.decimals, 0..=10)
            && [&self.on_text, &self.off_text]
                .iter()
                .all(|t| t.as_ref().is_none_or(|t| text(t, 100)))
            && [&self.image_w, &self.image_h]
                .iter()
                .all(|v| within(v, 1..=7680))
            && [&self.gap, &self.radius, &self.padding]
                .iter()
                .all(|v| within(v, 0..=1000))
            && [
                &self.image_opacity,
                &self.back_opacity,
                &self.back_image_opacity,
            ]
            .iter()
            .all(|v| within(v, 0..=100))
            && within(&self.rotate, -360..=360)
            && within(&self.back_angle, -360..=360)
            && within(&self.border_width, 0..=100)
    }
}

impl Widget {
    fn acts(&self, sheets: &HashSet<&str>) -> bool {
        let mut seen = HashSet::new();
        (self.actions.is_empty() || matches!(self.kind, Kind::Label | Kind::Pipe))
            && self
                .actions
                .iter()
                .all(|a| a.valid(sheets) && seen.insert(&a.on))
    }
    fn binds(&self) -> bool {
        let mut seen = HashSet::from([self.id.as_str()]);
        self.points.is_empty()
            || !self.id.is_empty()
                && matches!(self.kind, Kind::Label | Kind::Pipe)
                && self.points.len() < 20
                && self.points.iter().all(|p| point(p) && seen.insert(p))
    }
    fn valid(&self, keys: &HashSet<&str>) -> bool {
        // Each kind has its own settings and none of the others.
        let own = [
            self.design.is_some(),
            self.pipe.is_some(),
            self.video.is_some(),
            self.panel.is_some(),
        ];
        let kind = match self.kind {
            Kind::Label => !own[1] && !own[2] && !own[3],
            Kind::Pipe => own == [false, true, false, false],
            Kind::Video => own == [false, false, true, false],
            _ => own == [false, false, false, true],
        } && self.pipe.as_ref().is_none_or(Pipe::valid)
            && self.video.as_ref().is_none_or(Video::valid)
            && self.panel.as_ref().is_none_or(Panel::valid);
        valid_id(&self.key)
            && (self.id.is_empty() || point(&self.id))
            && self.binds()
            && kind
            && text(&self.name, 1000)
            // Turned around its centre, a long graphic can start outside of the page.
            && [self.x, self.y].iter().all(|v| {
                (if self.angle.is_some() { -7680. } else { 0. }..=7680.).contains(v)
            })
            // A level line has no height.
            && [self.w, self.h].iter().all(|v| {
                (if self.kind == Kind::Pipe { 0. } else { 10. }..=7680.).contains(v)
            })
            && within(&self.angle, -360. ..=360.)
            && self.style.as_deref().is_none_or(valid_id)
            && self.group.as_deref().is_none_or(valid_id)
            && self.links.len() <= 40
            && self.links.iter().all(|k| keys.contains(k.as_str()))
            && self.design.as_ref().is_none_or(Design::valid)
    }
}

/// The stored value as it is. Pages can still convert older formats.
pub(crate) async fn load(db: &mut SqliteConnection) -> Result<Value, Error> {
    let row: Option<String> = sqlx::query_scalar("SELECT widgets FROM scada_layout WHERE id=1")
        .fetch_optional(db)
        .await
        .map_err(|_| DB)?;
    match row {
        Some(text) => serde_json::from_str(&text).map_err(|_| DB),
        None => Ok(Value::Null),
    }
}

pub(super) async fn get(State(db): State<SqlitePool>) -> Result<(Version, Json<Value>), Error> {
    let value = load(&mut *db.acquire().await.map_err(|_| DB)?).await?;
    Ok((version(&value), Json(value)))
}

/// Whether any graphic runs its own code or a program of the server.
pub(crate) fn runs_code(widget: &Value) -> bool {
    widget["actions"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|a| a["do"] != "command")
}

pub(super) async fn save(
    State(db): State<SqlitePool>,
    extensions: Extensions,
    headers: HeaderMap,
    Json(value): Json<Value>,
) -> Result<(Error, Version), Error> {
    check(&value).map_err(|_| Error::BAD_REQUEST)?;
    // A shared token does not tell who saves, so it cannot bring code along.
    let admin = extensions.get::<crate::web::accounts::Session>().is_some();
    let pages = value["pages"].as_array().into_iter().flatten();
    let mut widgets = pages.flat_map(|p| p["widgets"].as_array().into_iter().flatten());
    if !admin && widgets.any(runs_code) {
        return Err(Error::FORBIDDEN);
    }
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await.map_err(|_| DB)?;
    agree(&headers, &load(&mut tx).await?)?;
    store(&mut tx, &value).await?;
    tx.commit().await.map_err(|_| DB)?;
    Ok((Error::NO_CONTENT, version(&value)))
}

/// The page or graphic at fault as `page/key`, and what is wrong with it.
pub(crate) fn check(value: &Value) -> Result<(), (String, String)> {
    // The first page opens after signing in.
    let list = value
        .as_object()
        .filter(|fields| fields.len() == 1)
        .and_then(|fields| fields.get("pages")?.as_array())
        .ok_or((String::new(), "格式不正確".to_owned()))?;
    let sheets: HashSet<&str> = list.iter().filter_map(|p| p["id"].as_str()).collect();
    if !(1..=50).contains(&list.len()) || sheets.len() != list.len() {
        return Err((String::new(), "需有 1 到 50 頁，且頁面 ID 不可重複".into()));
    }
    for item in list {
        let id = item["id"].as_str().unwrap_or_default();
        let sheet = Sheet::deserialize(item).map_err(|e| {
            // Name the graphic instead of the page if one is the cause.
            let widgets = item["widgets"].as_array().into_iter().flatten();
            for w in widgets {
                if let Err(e) = Widget::deserialize(w) {
                    let key = w["key"].as_str().unwrap_or_default();
                    return (format!("{id}/{key}"), e.to_string());
                }
            }
            (id.to_owned(), e.to_string())
        })?;
        sheet.check(&sheets).map_err(|key| match key {
            "" => (
                id.to_owned(),
                "頁面的名稱、大小或圖元數量不符合規則".to_owned(),
            ),
            key => (
                format!("{id}/{key}"),
                "座標、大小、連結或這種圖元的設定不符合規則".to_owned(),
            ),
        })?;
    }
    Ok(())
}

pub(crate) async fn store(db: &mut SqliteConnection, value: &Value) -> Result<(), Error> {
    sqlx::query("INSERT INTO scada_layout(id,widgets) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET widgets=excluded.widgets")
        .bind(value.to_string())
        .execute(db)
        .await
        .map_err(|_| DB)?;
    Ok(())
}
