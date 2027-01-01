//! The stored settings as flat tables, and back.
use super::{
    Entry, MAX_PROBLEMS,
    sheet::{Row, SECTIONS},
};
use crate::{
    config::Config,
    scada::web::{groups, images, layout, styles},
    web::{DB, Error, devices},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Map, Value, json};
use sqlx::SqliteConnection;
use std::{
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
};

const GENERAL: usize = 0;
const CAMERAS: usize = 1;
const PLCS: usize = 2;
const TEMPLATES: usize = 3;
const TEMPLATE_EVENTS: usize = 4;
const TAGS: usize = 5;
const VARIABLES: usize = 6;
const PARAMETERS: usize = 7;
const EVENTS: usize = 8;
const USES: usize = 9;
const IMAGES: usize = 10;
const STYLES: usize = 11;
const GROUPS: usize = 12;
const PAGES: usize = 13;
const WIDGETS: usize = 14;
const USERS: usize = 15;

/// The points that the service makes itself, with what stands for their PLC.
const INTERNAL: [(usize, &str, &str); 2] = [
    (VARIABLES, "variables", "var"),
    (PARAMETERS, "parameters", "par"),
];

/// A spreadsheet cell holds at most 32767 characters.
const CHUNK: usize = 30_000;

const COMMON: [(&str, &str); 4] = [
    ("storage.retention_days", "錄影保存天數，空白為不限"),
    ("storage.quota_bytes", "錄影磁碟配額（bytes），空白為不限"),
    ("storage.low_space_bytes", "磁碟空間低於此值時告警（bytes）"),
    ("scada.retention_days", "點位歷史保存天數，空白為不限"),
];

#[derive(Clone)]
pub(super) struct Item {
    pub key: Vec<String>,
    /// The line in the file, or 0 when the entry is not from the file.
    pub line: usize,
    pub rows: Vec<Row>,
}
pub(super) type Table = Vec<Item>;

pub(super) enum Stop {
    Storage,
    Problems(Vec<String>),
}
impl From<sqlx::Error> for Stop {
    fn from(_: sqlx::Error) -> Self {
        Self::Storage
    }
}

pub(super) struct Settings {
    /// Changes with every stored change.
    pub state: String,
    doc: Value,
    /// The address that is shown, and whether the camera has a user name.
    sources: HashMap<String, (String, bool)>,
    styles: Value,
    groups: Value,
    layout: Value,
    images: Vec<(i64, String, Vec<u8>)>,
    users: Vec<(String, String, bool)>,
}

fn flatten(prefix: &str, value: &Value, out: &mut Row) {
    match value {
        Value::Object(fields) if !fields.is_empty() => {
            for (name, value) in fields {
                let path = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}.{name}")
                };
                flatten(&path, value, out);
            }
        }
        // Not set is the same as absent.
        Value::Null => {}
        _ => {
            out.insert(prefix.into(), value.clone());
        }
    }
}
fn unflatten(row: &Row) -> Map<String, Value> {
    let mut all = Map::new();
    for (path, value) in row {
        let mut at = &mut all;
        let mut parts = path.split('.').peekable();
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                at.entry(part).or_insert_with(|| value.clone());
                break;
            }
            let next = at.entry(part).or_insert_with(|| json!({}));
            if !next.is_object() {
                *next = json!({});
            }
            let Value::Object(fields) = next else { break };
            at = fields;
        }
    }
    all
}

fn text<'a>(row: &'a Row, name: &str) -> &'a str {
    row.get(name).and_then(Value::as_str).unwrap_or_default()
}
fn rows(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}
/// Splits a point such as `plc/tag` into two cells. One cell would become a date.
fn split(row: &mut Row, point: &Value) {
    if let Some((plc, tag)) = point.as_str().and_then(|p| p.split_once('/')) {
        row.insert("plc".into(), plc.into());
        row.insert("tag".into(), tag.into());
    }
}
fn join(row: &mut Row) -> Result<Option<String>, &'static str> {
    match (row.remove("plc"), row.remove("tag")) {
        (None, None) => Ok(None),
        (Some(Value::String(plc)), Some(Value::String(tag))) => {
            Ok(Some(format!("{}/{}", plc.trim(), tag.trim())))
        }
        _ => Err("PLC ID 與點位 ID 必須同時填寫"),
    }
}
fn single(key: &[&str], row: Row) -> Item {
    Item {
        key: key.iter().map(|k| (*k).to_owned()).collect(),
        line: 0,
        rows: vec![row],
    }
}
fn picture(id: i64, name: &str, data: &[u8]) -> Vec<Row> {
    let encoded = STANDARD.encode(data);
    encoded
        .as_bytes()
        .chunks(CHUNK)
        .enumerate()
        .map(|(n, part)| {
            let mut row = Row::new();
            row.insert("id".into(), id.into());
            row.insert("name".into(), name.into());
            row.insert("part".into(), (n + 1).into());
            row.insert("data".into(), String::from_utf8_lossy(part).into());
            row
        })
        .collect()
}

/// The checks elsewhere speak to developers. Say the common ones in the
/// language of the screen and keep the rest as it is.
fn explain(why: &str) -> String {
    let known = [
        (
            "invalid alarm video window",
            "警報攝影機需搭配門檻，且前後秒數為 0 到 3600，不可同時為 0",
        ),
        (
            "invalid alarm thresholds",
            "門檻只能用於數值點位，且必須符合 LOLO < LO < HI < HIHI",
        ),
        (
            "invalid discrete alarm",
            "離散警報只能用於 bool，遲滯不可為負，延時最多 86400000",
        ),
        (
            "invalid event",
            "事件的名稱、條件、比較值或秒數不符合規則：",
        ),
        ("too many or duplicate events", "事件超過 20 條或名稱重複"),
        (
            "invalid tag",
            "點位的位址、類型、字串長度、倍率或名稱不符合規則",
        ),
        (
            "invalid Modbus channel",
            "PLC 的連線、站號或數值範圍不符合規則",
        ),
        ("unknown alarm camera", "找不到關聯的攝影機："),
        ("invalid storage", "保存天數為 1 到 36500，配額必須大於 0"),
        ("invalid SCADA retention", "點位歷史保存天數為 1 到 36500"),
    ];
    for (start, meaning) in known {
        if let Some(rest) = why.strip_prefix(start) {
            return if meaning.ends_with('：') {
                format!("{meaning}{}", rest.trim())
            } else {
                meaning.into()
            };
        }
    }
    why.trim().replace('\n', " ")
}

/// The last line of an error, in the language of the screen where possible.
pub(in crate::web) fn reason(error: &crate::Failure) -> String {
    // The first lines of a TOML error quote the text.
    explain(error.to_string().trim().lines().last().unwrap_or_default())
}

/// A point as a row. Its events and templates go to tables of their own.
fn spread(all: &mut [Table], plc: &str, point: &Value) -> (String, Row) {
    let mut row = Row::new();
    flatten("", point, &mut row);
    row.remove("events");
    row.remove("templates");
    let id = text(&row, "id").to_owned();
    for event in rows(&point["events"]) {
        let mut row = Row::new();
        flatten("", event, &mut row);
        row.insert("plc".into(), plc.into());
        row.insert("tag".into(), id.as_str().into());
        let name = text(&row, "name").to_owned();
        all[EVENTS].push(single(&[plc, &id, &name], row));
    }
    for used in rows(&point["templates"]) {
        let mut base = Row::new();
        base.insert("template".into(), used["id"].clone());
        base.insert("plc".into(), plc.into());
        base.insert("tag".into(), id.as_str().into());
        let values = used["values"].as_object().into_iter().flatten();
        let mut list: Vec<Row> = values
            .map(|(title, value)| {
                let mut row = base.clone();
                row.insert("title".into(), title.as_str().into());
                row.insert("value".into(), value.clone());
                row
            })
            .collect();
        if list.is_empty() {
            list.push(base);
        }
        let template = used["id"].as_str().unwrap_or_default();
        all[USES].push(Item {
            key: vec![template.into(), plc.into(), id.clone()],
            line: 0,
            rows: list,
        });
    }
    (id, row)
}

/// The keys of all points: of the PLCs, the variables and the parameters.
fn points(all: &[Table]) -> HashSet<Vec<String>> {
    let internal = INTERNAL.iter().flat_map(|(i, _, plc)| {
        all[*i]
            .iter()
            .map(|item| vec![(*plc).to_owned(), item.key[0].clone()])
    });
    all[TAGS]
        .iter()
        .map(|item| item.key.clone())
        .chain(internal)
        .collect()
}

fn place(table: &Table, label: &str) -> String {
    match table.iter().find(|item| item.key.join("/") == label) {
        Some(item) if item.line > 0 => format!("第 {} 行（{label}）", item.line),
        _ => label.to_owned(),
    }
}

/// Gives numbers to new devices that came without an ID.
pub(super) async fn number(
    db: &mut SqliteConnection,
    settings: &Settings,
    found: &mut HashMap<usize, Vec<Entry>>,
) -> Result<(), Error> {
    for (i, kind) in [
        (CAMERAS, "camera"),
        (PLCS, "plc"),
        (TAGS, "tag"),
        (VARIABLES, "tag"),
        (PARAMETERS, "tag"),
    ] {
        let Some(entries) = found.get_mut(&i) else {
            continue;
        };
        let last = SECTIONS[i].keys - 1;
        let stored = rows(&settings.doc["cameras"]);
        let highest = entries
            .iter()
            .filter_map(|e| e.key[last].parse::<i64>().ok())
            .chain(
                stored
                    .iter()
                    .filter(|_| i == CAMERAS)
                    .filter_map(|c| c["id"].as_str()?.parse().ok()),
            )
            .max()
            .unwrap_or(0);
        if i != CAMERAS {
            sqlx::query("UPDATE scada_sequences SET last_id=max(last_id,?) WHERE kind=?")
                .bind(highest)
                .bind(kind)
                .execute(&mut *db)
                .await
                .map_err(|_| DB)?;
        }
        for entry in entries.iter_mut().filter(|e| e.key[last].starts_with('\0')) {
            let id = if i == CAMERAS {
                devices::next_camera(db, highest).await
            } else {
                devices::next_number(db, kind).await
            }
            .map_err(|_| DB)?;
            entry.key[last] = id.to_string();
        }
    }
    Ok(())
}

impl Settings {
    pub async fn load(db: &mut SqliteConnection, pictures: bool) -> Result<Self, Error> {
        let (doc, revision) = devices::read(db).await.map_err(|_| DB)?;
        #[allow(unused_mut)]
        let mut sources = HashMap::new();
        #[cfg(feature = "nvr")]
        {
            let text = toml::to_string(&doc).map_err(|_| DB)?;
            let mut cfg = Config::parse(&text).map_err(|_| DB)?;
            crate::storage::connections::load(db, &mut cfg, false)
                .await
                .map_err(|_| DB)?;
            for camera in cfg.cameras {
                if let Some(c) = camera.connection {
                    // A query can hold secrets, so only the rest is shown.
                    let shown = c.url.split('?').next().unwrap_or_default().to_owned();
                    sources.insert(camera.id, (shown, c.user.is_some()));
                }
            }
        }
        let styles = styles::load(db).await?;
        let groups = groups::load(db).await?;
        let layout = layout::load(db).await?;
        let users: Vec<(String, String, bool)> =
            sqlx::query_as("SELECT name,role,enabled FROM users ORDER BY name")
                .fetch_all(&mut *db)
                .await
                .map_err(|_| DB)?;
        let library: Vec<(i64, String)> =
            sqlx::query_as("SELECT id,name FROM scada_images ORDER BY id")
                .fetch_all(&mut *db)
                .await
                .map_err(|_| DB)?;
        let mut hasher = DefaultHasher::new();
        (
            revision,
            doc.to_string(),
            styles.to_string(),
            groups.to_string(),
        )
            .hash(&mut hasher);
        (layout.to_string(), &users, library).hash(&mut hasher);
        let images = if pictures {
            sqlx::query_as("SELECT id,name,data FROM scada_images ORDER BY id")
                .fetch_all(&mut *db)
                .await
                .map_err(|_| DB)?
        } else {
            Vec::new()
        };
        Ok(Self {
            state: format!("{:016x}", hasher.finish()),
            doc,
            sources,
            styles,
            groups,
            layout,
            images,
            users,
        })
    }

    /// Whether the pages were last saved by a version without separate pages.
    pub fn old_layout(&self) -> bool {
        !self.layout.is_null() && !self.layout["pages"].is_array()
    }

    pub fn tables(&self) -> Vec<Table> {
        let mut all: Vec<Table> = SECTIONS.iter().map(|_| Table::new()).collect();
        for (name, note) in COMMON {
            if name.starts_with("storage.") && !cfg!(feature = "nvr") {
                continue;
            }
            let (part, field) = name.split_once('.').unwrap_or_default();
            let mut row = Row::new();
            row.insert("name".into(), name.into());
            row.insert("note".into(), note.into());
            if !self.doc[part][field].is_null() {
                row.insert("value".into(), self.doc[part][field].clone());
            }
            all[GENERAL].push(single(&[name], row));
        }
        for camera in rows(&self.doc["cameras"]) {
            let mut row = Row::new();
            flatten("", camera, &mut row);
            let id = text(&row, "id").to_owned();
            if let Some((url, _)) = self.sources.get(&id) {
                row.insert("rtsp".into(), url.as_str().into());
            }
            all[CAMERAS].push(single(&[&id], row));
        }
        for plc in rows(&self.doc["scada"]["devices"]) {
            let mut row = Row::new();
            flatten("", plc, &mut row);
            row.remove("tags");
            let id = text(&row, "id").to_owned();
            for tag in rows(&plc["tags"]) {
                let (name, mut row) = spread(&mut all, &id, tag);
                row.insert("plc".into(), id.as_str().into());
                all[TAGS].push(single(&[&id, &name], row));
            }
            all[PLCS].push(single(&[&id], row));
        }
        for (i, list, plc) in INTERNAL {
            for point in rows(&self.doc["scada"][list]) {
                let (id, row) = spread(&mut all, plc, point);
                all[i].push(single(&[&id], row));
            }
        }
        for template in rows(&self.doc["scada"]["templates"]) {
            let mut row = Row::new();
            flatten("", template, &mut row);
            row.remove("events");
            let id = text(&row, "id").to_owned();
            all[TEMPLATES].push(single(&[&id], row));
            for event in rows(&template["events"]) {
                let mut row = Row::new();
                flatten("", event, &mut row);
                row.insert("template".into(), id.as_str().into());
                let name = text(&row, "name").to_owned();
                all[TEMPLATE_EVENTS].push(single(&[&id, &name], row));
            }
        }
        for (id, name, data) in &self.images {
            all[IMAGES].push(Item {
                key: vec![id.to_string()],
                line: 0,
                rows: picture(*id, name, data),
            });
        }
        for style in rows(&self.styles) {
            let states = [("normal", style), ("hover", style), ("press", style)];
            let events = rows(&style["conditions"]).iter().map(|e| ("event", e));
            let mut list = Vec::new();
            let mut n = 0;
            for (state, part) in states.into_iter().chain(events) {
                let look = match state {
                    "hover" | "press" if part[state].is_null() => continue,
                    "hover" | "press" => &part[state],
                    _ => &part["look"],
                };
                let mut row = Row::new();
                flatten("look", look, &mut row);
                // An empty look needs no cell of its own.
                row.remove("look");
                row.insert("id".into(), style["id"].clone());
                row.insert("name".into(), style["name"].clone());
                row.insert("state".into(), state.into());
                if state == "event" {
                    n += 1;
                    row.insert("condition".into(), n.into());
                    for field in ["when", "value", "any", "more"] {
                        if !part[field].is_null() {
                            row.insert(field.into(), part[field].clone());
                        }
                    }
                    split(&mut row, &part["point"]);
                }
                list.push(row);
            }
            all[STYLES].push(Item {
                key: vec![style["id"].as_str().unwrap_or_default().into()],
                line: 0,
                rows: list,
            });
        }
        for group in rows(&self.groups) {
            all[GROUPS].push(Item {
                key: vec![group["id"].as_str().unwrap_or_default().into()],
                line: 0,
                rows: rows(&group["points"])
                    .iter()
                    .map(|point| {
                        let mut row = Row::new();
                        row.insert("id".into(), group["id"].clone());
                        row.insert("name".into(), group["name"].clone());
                        split(&mut row, point);
                        row
                    })
                    .collect(),
            });
        }
        for page in rows(&self.layout["pages"]) {
            let id = page["id"].as_str().unwrap_or_default();
            let mut row = Row::new();
            flatten("", page, &mut row);
            row.remove("widgets");
            all[PAGES].push(single(&[id], row));
            for widget in rows(&page["widgets"]) {
                let mut row = Row::new();
                flatten("", widget, &mut row);
                row.remove("id");
                split(&mut row, &widget["id"]);
                row.insert("page".into(), id.into());
                let key = text(&row, "key").to_owned();
                all[WIDGETS].push(single(&[id, &key], row));
            }
        }
        for (name, role, enabled) in &self.users {
            let mut row = Row::new();
            row.insert("name".into(), name.as_str().into());
            row.insert("role".into(), role.as_str().into());
            row.insert("enabled".into(), (*enabled).into());
            all[USERS].push(single(&[name], row));
        }
        all
    }

    /// Builds the settings from the changed tables and checks them. Returns
    /// what the user should know. Entries whose parent is gone are left out.
    pub async fn rebuild(
        &mut self,
        db: &mut SqliteConnection,
        before: &[Table],
        after: &mut [Table],
        with_password: &HashSet<String>,
        me: &str,
    ) -> Result<Vec<String>, Stop> {
        let mut problems = Vec::new();
        let mut notes = Vec::new();
        for (child, parents, part, what) in [
            (TAGS, PLCS, 0..1, "PLC"),
            (TEMPLATE_EVENTS, TEMPLATES, 0..1, "事件模板"),
            (EVENTS, TAGS, 0..2, "點位"),
            (USES, TEMPLATES, 0..1, "事件模板"),
            (USES, TAGS, 1..3, "點位"),
            (WIDGETS, PAGES, 0..1, "頁面"),
        ] {
            let known: HashSet<Vec<String>> = if parents == TAGS {
                points(after)
            } else {
                after[parents].iter().map(|item| item.key.clone()).collect()
            };
            after[child].retain(|item| {
                let parent = &item.key[part.clone()];
                let found = known.contains(parent);
                if !found && item.line > 0 {
                    problems.push(format!(
                        "第 {} 行：找不到{what} {}",
                        item.line,
                        parent.join("/")
                    ));
                }
                found
            });
        }
        #[cfg(feature = "nvr")]
        let mut connections = HashMap::new();
        #[cfg(feature = "nvr")]
        for item in &mut after[CAMERAS] {
            let url = text(&item.rows[0], "rtsp").trim().to_owned();
            let known = self.sources.get(&item.key[0]);
            if known.is_some_and(|(shown, _)| *shown == url) {
                continue;
            }
            let mut connection = crate::nvr::Connection {
                url,
                user: None,
                password: None,
            };
            match connection.normalize() {
                Ok(ip) => {
                    if connection.user.is_none() && known.is_some_and(|k| k.1) {
                        notes.push(format!(
                            "攝影機 {} 的網址已變更但沒有帳密，原本的帳密會被清除",
                            item.key[0]
                        ));
                    }
                    item.rows[0].insert("allowed_ip".into(), json!(ip));
                    connections.insert(item.key[0].clone(), connection);
                }
                Err(_) => problems.push(format!(
                    "第 {} 行：請輸入含有效 IP 的 RTSP 網址，帳密中的特殊字元需使用百分比編碼",
                    item.line
                )),
            }
        }
        self.build_devices(after, &mut problems);
        for item in &mut after[USERS] {
            let name = &item.key[0];
            let row = &mut item.rows[0];
            row.entry("enabled").or_insert(true.into());
            let new = !self.users.iter().any(|u| u.0 == *name);
            if !crate::web::accounts::valid_name(name)
                || !matches!(text(row, "role"), "admin" | "operator" | "viewer")
            {
                problems.push(format!(
                    "第 {} 行：帳號限英數字與 _-.，角色為 admin、operator 或 viewer",
                    item.line
                ));
            } else if new && !with_password.contains(name) {
                problems.push(format!("第 {} 行：新帳號 {name} 必須填寫密碼", item.line));
            } else if name == me && (text(row, "role") != "admin" || row["enabled"] != true) {
                problems.push(format!("第 {} 行：不能停用或降級目前登入的帳號", item.line));
            }
        }
        if let Some(name) = with_password
            .iter()
            .find(|name| !after[USERS].iter().any(|u| u.key[0] == **name))
        {
            problems.push(format!("找不到帳號 {name}"));
        }
        self.build_images(&mut after[IMAGES], &mut problems);
        self.build_styles(&mut after[STYLES], &mut problems);
        self.build_groups(&mut after[GROUPS], &mut problems);
        let drawn = |t: &[Table]| t[PAGES].iter().chain(&t[WIDGETS]).any(|item| item.line > 0);
        if self.old_layout() && drawn(after) {
            problems.push("目前的圖控是舊格式，請先在設計模式儲存一次再匯入".into());
        } else if !self.old_layout() {
            self.build_pages(after, &mut problems);
        }
        if problems.is_empty() {
            self.check(after, &mut problems);
        }
        #[cfg(feature = "nvr")]
        if problems.is_empty() {
            let text = toml::to_string(&self.doc).map_err(|_| Stop::Storage)?;
            let mut cfg = Config::parse(&text).map_err(|_| Stop::Storage)?;
            for item in &before[CAMERAS] {
                if !after[CAMERAS].iter().any(|c| c.key == item.key) {
                    sqlx::query("DELETE FROM camera_connections WHERE camera_id=?")
                        .bind(&item.key[0])
                        .execute(&mut *db)
                        .await?;
                }
            }
            for camera in &mut cfg.cameras {
                camera.connection = connections.remove(&camera.id);
            }
            if crate::storage::connections::load(db, &mut cfg, false)
                .await
                .is_err()
            {
                problems.push("請確認 RTSP 來源沒有重複，且加密金鑰可用".into());
            }
        }
        #[cfg(not(feature = "nvr"))]
        let _ = (db, before);
        if !problems.is_empty() {
            problems.truncate(MAX_PROBLEMS);
            return Err(Stop::Problems(problems));
        }
        // These count at once, and nothing brings back what they delete.
        let limits = |tables: &[Table]| {
            ["storage.retention_days", "storage.quota_bytes"].map(|name| {
                let item = tables[GENERAL].iter().find(|item| item.key[0] == name);
                item.and_then(|item| item.rows[0].get("value").cloned())
            })
        };
        if std::iter::zip(limits(before), limits(after))
            .any(|(old, new)| new.is_some() && new != old)
        {
            notes.push("錄影的保存天數或配額有變更，匯入後會立即永久刪除超出的最舊錄影".into());
        }
        self.references(before, after, &mut notes);
        Ok(notes)
    }

    fn build_devices(&mut self, after: &[Table], problems: &mut Vec<String>) {
        for item in &after[GENERAL] {
            let row = &item.rows[0];
            let Some((part, field)) = COMMON
                .iter()
                .find(|c| c.0 == item.key[0])
                .and_then(|c| c.0.split_once('.'))
            else {
                problems.push(format!("第 {} 行：沒有設定 {}", item.line, item.key[0]));
                continue;
            };
            match row.get("value") {
                Some(value) => {
                    if !self.doc[part].is_object() {
                        self.doc[part] = json!({});
                    }
                    self.doc[part][field] = value.clone();
                }
                None => {
                    // Indexing would add the missing part as null.
                    if let Some(fields) = self.doc.get_mut(part).and_then(Value::as_object_mut) {
                        fields.remove(field);
                    }
                }
            }
        }
        let cameras: Vec<Value> = after[CAMERAS]
            .iter()
            .map(|item| {
                let mut camera = unflatten(&item.rows[0]);
                camera.remove("rtsp");
                camera.into()
            })
            .collect();
        if cameras.is_empty() && !cfg!(feature = "nvr") {
            if let Some(fields) = self.doc.as_object_mut() {
                fields.remove("cameras");
            }
        } else {
            self.doc["cameras"] = cameras.into();
        }
        // The text 5 looks like a number in a cell.
        let mend = |row: &mut Map<String, Value>| {
            if let Some(value) = row.get_mut("value").filter(|v| !v.is_string()) {
                *value = value.to_string().into();
            }
        };
        let texts = |i: usize| -> HashSet<&[String]> {
            after[i]
                .iter()
                .filter(|t| t.rows[0].get("kind").is_some_and(|k| k == "string"))
                .map(|t| t.key.as_slice())
                .collect()
        };
        let (tags, parameters, templates) = (texts(TAGS), texts(PARAMETERS), texts(TEMPLATES));
        let mut events: HashMap<&[String], Vec<Value>> = HashMap::new();
        for item in &after[EVENTS] {
            let mut event = unflatten(&item.rows[0]);
            event.remove("plc");
            event.remove("tag");
            if tags.contains(&item.key[..2])
                || item.key[0] == "par" && parameters.contains(&item.key[1..2])
            {
                mend(&mut event);
            }
            events.entry(&item.key[..2]).or_default().push(event.into());
        }
        let mut uses: HashMap<&[String], Vec<Value>> = HashMap::new();
        for item in &after[USES] {
            let values: Map<String, Value> = item
                .rows
                .iter()
                .filter(|row| row.contains_key("value"))
                .map(|row| (text(row, "title").to_owned(), row["value"].clone()))
                .collect();
            let mut used = json!({"id":item.key[0]});
            if !values.is_empty() {
                used["values"] = values.into();
            }
            uses.entry(&item.key[1..3]).or_default().push(used);
        }
        let mut join = |key: &[String], point: &mut Map<String, Value>| {
            for (field, lists) in [("events", &mut events), ("templates", &mut uses)] {
                if let Some(list) = lists.remove(key) {
                    point.insert(field.into(), list.into());
                }
            }
        };
        for (i, list, plc) in INTERNAL {
            let all: Vec<Value> = after[i]
                .iter()
                .map(|item| {
                    let mut point = unflatten(&item.rows[0]);
                    join(&[plc.to_owned(), item.key[0].clone()], &mut point);
                    if i == PARAMETERS && parameters.contains(item.key.as_slice()) {
                        mend(&mut point);
                    }
                    point.into()
                })
                .collect();
            self.list(list, all);
        }
        let all = after[TEMPLATES]
            .iter()
            .map(|item| {
                let mut template = unflatten(&item.rows[0]);
                let events: Vec<Value> = after[TEMPLATE_EVENTS]
                    .iter()
                    .filter(|e| e.key[0] == item.key[0])
                    .map(|e| {
                        let mut event = unflatten(&e.rows[0]);
                        event.remove("template");
                        if templates.contains(item.key.as_slice()) {
                            mend(&mut event);
                        }
                        event.into()
                    })
                    .collect();
                template.insert("events".into(), events.into());
                template.into()
            })
            .collect();
        self.list("templates", all);
        let mut tags: HashMap<&str, Vec<Value>> = HashMap::new();
        for item in &after[TAGS] {
            let mut tag = unflatten(&item.rows[0]);
            tag.remove("plc");
            join(&item.key, &mut tag);
            tags.entry(&item.key[0]).or_default().push(tag.into());
        }
        let mut plcs = Vec::new();
        for item in &after[PLCS] {
            let mut plc = unflatten(&item.rows[0]);
            if let Some(serial) = plc.get("serial").and_then(Value::as_str)
                && !devices::valid_serial(serial)
            {
                problems.push(format!(
                    "{}：請輸入有效的串列埠",
                    place(&after[PLCS], &item.key[0])
                ));
            }
            let list = tags.remove(item.key[0].as_str()).unwrap_or_default();
            plc.insert("tags".into(), list.into());
            plcs.push(plc.into());
        }
        if !self.doc["scada"].is_object() {
            self.doc["scada"] = json!({});
        }
        self.doc["scada"]["devices"] = Value::Array(plcs);
    }

    /// Stores a list of the SCADA settings. One that never existed stays absent.
    fn list(&mut self, name: &str, all: Vec<Value>) {
        if !all.is_empty() || !self.doc["scada"][name].is_null() {
            self.doc["scada"][name] = all.into();
        }
    }

    fn build_images(&mut self, table: &mut Table, problems: &mut Vec<String>) {
        let mut all = Vec::new();
        for item in table.iter_mut() {
            item.rows
                .sort_by_key(|r| r.get("part").and_then(Value::as_i64).unwrap_or(0));
            let encoded: String = item
                .rows
                .iter()
                .flat_map(|r| text(r, "data").chars().filter(|c| !c.is_whitespace()))
                .collect();
            let name = text(&item.rows[0], "name").to_owned();
            let id = item.key[0].parse().unwrap_or(0);
            match STANDARD.decode(encoded) {
                Ok(data) if id > 0 && images::acceptable(&name, &data) => {
                    item.rows = picture(id, &name, &data);
                    all.push((id, name, data));
                }
                _ => problems.push(format!(
                    "第 {} 行：圖片 {} 的編號、名稱或內容無效，格式限 PNG、JPG、GIF、WebP 或 SVG，最大 2 MB",
                    item.line, item.key[0]
                )),
            }
        }
        if all.len() > images::MAX_IMAGES as usize {
            problems.push(format!("圖片最多 {} 張", images::MAX_IMAGES));
        }
        self.images = all;
    }

    fn build_styles(&mut self, table: &mut Table, problems: &mut Vec<String>) {
        const STATES: [&str; 4] = ["normal", "hover", "press", "event"];
        let mut all = Vec::new();
        for item in table.iter_mut() {
            let name = item
                .rows
                .iter()
                .find_map(|r| r.get("name"))
                .cloned()
                .unwrap_or_default();
            let mut fail = |why: &str| {
                problems.push(format!(
                    "第 {} 行起的樣式 {}：{why}",
                    item.line, item.key[0]
                ));
            };
            for row in &mut item.rows {
                // Without a state, a row with a condition is an event.
                let event = row.contains_key("condition") || row.contains_key("when");
                let state = row
                    .entry("state")
                    .or_insert(if event { "event" } else { "normal" }.into());
                if !STATES.iter().any(|s| state == s) {
                    fail("狀態必須是 normal、hover、press 或 event");
                }
            }
            item.rows.sort_by_key(|row| {
                let state = STATES.iter().position(|s| row["state"] == *s);
                (state, row.get("condition").and_then(Value::as_i64))
            });
            let mut style = json!({"id":item.key[0],"name":name,"look":{}});
            let mut events = Vec::new();
            let mut seen = HashSet::new();
            if item.rows.first().is_none_or(|r| r["state"] != "normal") {
                let mut row = Row::new();
                row.insert("state".into(), "normal".into());
                item.rows.insert(0, row);
            }
            for row in &mut item.rows {
                row.insert("id".into(), item.key[0].as_str().into());
                row.insert("name".into(), name.clone());
                let state = text(row, "state").to_owned();
                let mut part = row.clone();
                for field in ["id", "name", "condition", "state"] {
                    part.remove(field);
                }
                let point = join(&mut part).unwrap_or_else(|why| {
                    fail(why);
                    None
                });
                let mut part = unflatten(&part);
                part.entry("look").or_insert_with(|| json!({}));
                if let Some(point) = point {
                    part.insert("point".into(), point.into());
                }
                if state == "event" {
                    events.push(Value::from(part));
                    row.insert("condition".into(), events.len().into());
                    continue;
                }
                row.remove("condition");
                if part.len() > 1 {
                    fail("只有 event 狀態可以設定條件");
                }
                if !seen.insert(state.clone()) {
                    fail("normal、hover、press 各只能有一列");
                }
                let field = if state == "normal" { "look" } else { &state };
                style[field] = part["look"].clone();
            }
            style["conditions"] = events.into();
            all.push(style);
        }
        self.styles = all.into();
    }

    fn build_groups(&mut self, table: &mut Table, problems: &mut Vec<String>) {
        let mut all = Vec::new();
        for item in table.iter_mut() {
            let name = item
                .rows
                .iter()
                .find_map(|r| r.get("name"))
                .cloned()
                .unwrap_or_default();
            let mut points = Vec::new();
            for row in &mut item.rows {
                row.insert("name".into(), name.clone());
                match join(&mut row.clone()) {
                    Ok(Some(point)) => points.push(point),
                    _ => problems.push(format!(
                        "第 {} 行起的群組 {}：每一列都要填 PLC ID 與點位 ID",
                        item.line, item.key[0]
                    )),
                }
            }
            all.push(json!({"id":item.key[0],"name":name,"points":points}));
        }
        self.groups = all.into();
    }

    fn build_pages(&mut self, after: &mut [Table], problems: &mut Vec<String>) {
        let mut widgets: HashMap<String, Vec<Value>> = HashMap::new();
        for item in &after[WIDGETS] {
            let mut row = item.rows[0].clone();
            row.remove("page");
            let point = join(&mut row).unwrap_or_else(|why| {
                problems.push(format!("第 {} 行：{why}", item.line));
                None
            });
            let mut widget = unflatten(&row);
            widget.insert("id".into(), point.unwrap_or_default().into());
            widget.entry("name").or_insert("".into());
            let kind = widget
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if matches!(kind, "trend" | "history" | "alarms" | "alarmlog" | "player") {
                let charts = matches!(kind, "trend" | "history");
                let panel = widget.entry("panel").or_insert_with(|| json!({}));
                if charts && panel["pens"].is_null() {
                    panel["pens"] = json!([]);
                }
            }
            widgets
                .entry(item.key[0].clone())
                .or_default()
                .push(widget.into());
        }
        let pages: Vec<Value> = after[PAGES]
            .iter()
            .map(|item| {
                let mut page = unflatten(&item.rows[0]);
                let list = widgets.remove(&item.key[0]).unwrap_or_default();
                page.insert("widgets".into(), list.into());
                page.into()
            })
            .collect();
        if !pages.is_empty() || !self.layout.is_null() {
            self.layout = json!({"pages":pages});
        }
    }

    /// Checks everything together, and then looks for the entries at fault.
    fn check(&self, after: &[Table], problems: &mut Vec<String>) {
        let parse = |doc: &Value| -> Result<(), String> {
            let text = toml::to_string(doc).map_err(|e| e.to_string())?;
            Config::parse(&text).map(|_| ()).map_err(|e| reason(&e))
        };
        // Some already name what is wrong, so there is nothing to look for.
        let clear = |why: &str| ["「", "不存在", "事件模板"].iter().any(|t| why.contains(t));
        if let Err(whole) = parse(&self.doc) {
            if clear(&whole) {
                problems.push(whole);
                return;
            }
            let cameras = &self.doc["cameras"];
            for camera in rows(cameras) {
                if let Err(why) = parse(&json!({"cameras":[camera]})) {
                    let at = place(&after[CAMERAS], camera["id"].as_str().unwrap_or_default());
                    problems.push(format!("攝影機 {at}：{why}"));
                }
            }
            'plcs: for plc in rows(&self.doc["scada"]["devices"]) {
                let id = plc["id"].as_str().unwrap_or_default();
                let mut alone = plc.clone();
                alone["tags"] = json!([]);
                let mut probe = json!({"scada":{"devices":[alone]}});
                if !cameras.is_null() && problems.is_empty() {
                    probe["cameras"] = cameras.clone();
                }
                if let Err(why) = parse(&probe) {
                    let at = place(&after[PLCS], id);
                    problems.push(format!("PLC {at}：{why}"));
                    continue;
                }
                for tag in rows(&plc["tags"]) {
                    let mut tag = tag.clone();
                    if let Some(fields) = tag.as_object_mut() {
                        fields.remove("templates");
                    }
                    probe["scada"]["devices"][0]["tags"] = json!([tag]);
                    // Points that the others would know are missing here.
                    if let Err(why) = parse(&probe)
                        && !clear(&why)
                    {
                        let label = format!("{id}/{}", tag["id"].as_str().unwrap_or_default());
                        let at = place(&after[TAGS], &label);
                        problems.push(format!("點位 {at}：{why}"));
                        if problems.len() >= MAX_PROBLEMS {
                            break 'plcs;
                        }
                    }
                }
            }
            for (i, list, what) in [
                (VARIABLES, "variables", "變數"),
                (PARAMETERS, "parameters", "參數"),
                (TEMPLATES, "templates", "事件模板"),
            ] {
                for part in rows(&self.doc["scada"][list]) {
                    let mut part = part.clone();
                    if let Some(fields) = part.as_object_mut() {
                        fields.remove("templates");
                    }
                    let id = part["id"].as_str().unwrap_or_default().to_owned();
                    if let Err(why) = parse(&json!({"scada":{list:[part]}}))
                        && !clear(&why)
                    {
                        let at = place(&after[i], &id);
                        problems.push(format!("{what} {at}：{why}"));
                    }
                }
            }
            if problems.is_empty() {
                problems.push(whole);
            }
        }
        if let Err((id, why)) = styles::check(&self.styles) {
            problems.push(format!("共用樣式 {}：{why}", place(&after[STYLES], &id)));
        }
        if let Err((id, why)) = groups::check(&self.groups) {
            problems.push(format!("點位群組 {}：{why}", place(&after[GROUPS], &id)));
        }
        if !self.layout.is_null()
            && !self.old_layout()
            && let Err((id, why)) = layout::check(&self.layout)
        {
            let table = if id.contains('/') { WIDGETS } else { PAGES };
            problems.push(format!("圖控 {}：{why}", place(&after[table], &id)));
        }
    }

    /// Mentions links to things that do not exist. They do no harm.
    fn references(&self, before: &[Table], after: &[Table], notes: &mut Vec<String>) {
        // A file from somewhere else can bring code that later runs here.
        let old: HashMap<_, _> = before[WIDGETS]
            .iter()
            .map(|item| (&item.key, item.rows[0].get("actions")))
            .collect();
        let code: Vec<String> = after[WIDGETS]
            .iter()
            .filter(|item| {
                let actions = item.rows[0].get("actions");
                layout::runs_code(&json!({"actions":actions}))
                    && old.get(&item.key).copied().flatten() != actions
            })
            .map(|item| item.key.join("/"))
            .collect();
        if !code.is_empty() {
            notes.push(format!(
                "{} 個圖元會執行前端函式或後端程式，請確認檔案來源可信：{}",
                code.len(),
                code.iter().take(5).cloned().collect::<Vec<_>>().join("、")
            ));
        }
        let points: HashSet<String> = points(after).iter().map(|key| key.join("/")).collect();
        let styles: HashSet<&str> = after[STYLES].iter().map(|s| s.key[0].as_str()).collect();
        let missing = |row: &Row| {
            let (plc, tag) = (text(row, "plc"), text(row, "tag"));
            let point = format!("{plc}/{tag}");
            (!tag.is_empty() && !points.contains(&point)).then_some(point)
        };
        for (i, what) in [
            (WIDGETS, "圖元"),
            (GROUPS, "點位群組"),
            (STYLES, "共用樣式"),
        ] {
            for item in after[i].iter().filter(|item| item.line > 0) {
                for point in item.rows.iter().filter_map(missing) {
                    notes.push(format!(
                        "{what} {} 使用不存在的點位 {point}",
                        item.key.join("/")
                    ));
                }
                for point in item.rows[0].get("points").into_iter().flat_map(rows) {
                    if !point.as_str().is_some_and(|p| points.contains(p)) {
                        notes.push(format!(
                            "{what} {} 使用不存在的點位 {point}",
                            item.key.join("/")
                        ));
                    }
                }
                let style = text(&item.rows[0], "style");
                if i == WIDGETS && !style.is_empty() && !styles.contains(style) {
                    notes.push(format!(
                        "{what} {} 使用不存在的樣式 {style}",
                        item.key.join("/")
                    ));
                }
            }
        }
        notes.truncate(MAX_PROBLEMS);
    }

    pub async fn store(
        &self,
        db: &mut SqliteConnection,
        before: &[Table],
        after: &[Table],
        devices: bool,
        digests: &HashMap<String, String>,
    ) -> Result<(), Error> {
        let differs = |i: usize| {
            before[i].len() != after[i].len()
                || before[i]
                    .iter()
                    .zip(&after[i])
                    .any(|(a, b)| a.key != b.key || a.rows != b.rows)
        };
        if devices {
            let text = toml::to_string(&self.doc).map_err(|_| DB)?;
            sqlx::query("UPDATE system_settings SET config_toml=? WHERE id=1")
                .bind(text)
                .execute(&mut *db)
                .await
                .map_err(|_| DB)?;
        }
        if differs(IMAGES) {
            images::replace(db, &self.images).await?;
        }
        if differs(STYLES) {
            styles::store(db, &self.styles).await?;
        }
        if differs(GROUPS) {
            groups::store(db, &self.groups).await?;
        }
        if differs(PAGES) || differs(WIDGETS) {
            layout::store(db, &self.layout).await?;
        }
        for user in &after[USERS] {
            let (name, row) = (&user.key[0], &user.rows[0]);
            let digest = digests.get(name);
            sqlx::query(
                "INSERT INTO users(name,role,enabled,password_hash) VALUES(?1,?2,?3,coalesce(?4,''))
                 ON CONFLICT(name) DO UPDATE SET role=?2,enabled=?3,password_hash=coalesce(?4,password_hash)",
            )
            .bind(name)
            .bind(text(row, "role"))
            .bind(row["enabled"] == true)
            .bind(digest)
            .execute(&mut *db)
            .await
            .map_err(|_| DB)?;
        }
        Ok(())
    }
}

#[test]
fn rows_rebuild_the_same_value() {
    let widget =
        json!({"key":"a","x":1.5,"design":{"size":5,"on_text":""},"links":["b"],"panel":{}});
    let mut row = Row::new();
    flatten("", &widget, &mut row);
    assert_eq!(row["design.size"], 5);
    assert_eq!(Value::from(unflatten(&row)), widget);
    // A new setting joins an object that was empty.
    row.insert("panel.title".into(), "T".into());
    assert_eq!(unflatten(&row)["panel"], json!({"title":"T"}));
}
