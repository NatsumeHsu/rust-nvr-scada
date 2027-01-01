//! Every setting as CSV: export, preview of an import, and import.
//!
//! The stored settings become flat tables, whose columns are paths such as
//! `alarm.hi`. An import changes these tables and builds the settings again,
//! so anything that has no column stays as it is.
mod sheet;
mod tables;

use super::{
    accounts::{Accounts, Session, hash},
    *,
};
use crate::core::Control;
use axum::{Extension, http::header::CONTENT_TYPE};
use serde_json::{Value, json};
use sheet::{Row, SECTIONS, Type, section};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::atomic::Ordering,
};
pub(super) use tables::reason;
use tables::{Settings, Table};

/// Enough for a few hundred pages and most picture libraries.
const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_PROBLEMS: usize = 20;
const MAX_NAMES: usize = 30;

pub(super) struct Refusal(StatusCode, Vec<String>);
impl Refusal {
    fn bad(problem: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, vec![problem.into()])
    }
}
impl From<StatusCode> for Refusal {
    fn from(code: StatusCode) -> Self {
        Self(code, vec!["資料庫讀寫失敗，設定沒有變更".into()])
    }
}
impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"problems":self.1}))).into_response()
    }
}

pub(super) fn routes(accounts: Accounts) -> Router {
    Router::new()
        .route("/api/settings/csv", get(export).post(import))
        .layer(middleware::from_fn(finish))
        .layer(DefaultBodyLimit::max(MAX_BYTES))
        .with_state(accounts)
}

#[derive(Deserialize)]
struct Wanted {
    /// Names with commas. By default everything except pictures.
    sections: Option<String>,
}

async fn export(
    State(a): State<Accounts>,
    Query(wanted): Query<Wanted>,
) -> Result<Response, Refusal> {
    let mut chosen = BTreeSet::new();
    for name in wanted.sections.as_deref().unwrap_or_default().split(',') {
        if !name.is_empty() {
            chosen.insert(section(name).ok_or_else(|| Refusal::bad("沒有這個項目"))?);
        }
    }
    if chosen.is_empty() {
        chosen.extend((0..SECTIONS.len()).filter(|i| SECTIONS[*i].name != "images"));
    }
    let images = chosen.iter().any(|i| SECTIONS[*i].name == "images");
    let mut tx = a.db.begin().await.map_err(|_| DB)?;
    let settings = Settings::load(&mut tx, images).await?;
    tx.commit().await.map_err(|_| DB)?;
    if settings.old_layout()
        && chosen
            .iter()
            .any(|i| matches!(SECTIONS[*i].name, "pages" | "widgets"))
    {
        return Err(Refusal(
            StatusCode::CONFLICT,
            vec!["目前的圖控是舊格式，請先在設計模式儲存一次再匯出".into()],
        ));
    }
    let tables = settings.tables();
    // The mark makes spreadsheets read the text as UTF-8.
    let mut text = String::from("\u{feff}");
    for i in chosen {
        let s = &SECTIONS[i];
        sheet::line(&mut text, [format!("#{}", s.name).as_str(), s.title]);
        let titles: Vec<String> = s
            .columns
            .iter()
            .map(|(key, title, _)| format!("{title} ({key})"))
            .collect();
        sheet::line(&mut text, titles.iter().map(String::as_str));
        for row in tables[i].iter().flat_map(|item| &item.rows) {
            let cells: Vec<String> = s
                .columns
                .iter()
                .map(|(key, _, kind)| sheet::write(row.get(*key), *kind))
                .collect();
            sheet::line(&mut text, cells.iter().map(String::as_str));
        }
        text.push_str("\r\n");
    }
    Ok(([(CONTENT_TYPE, "text/csv; charset=utf-8")], text).into_response())
}

#[derive(Deserialize)]
struct Options {
    /// Delete the entries of each table in the file that the file lacks.
    #[serde(default)]
    remove: bool,
    /// The state that the preview was made from. Without it, nothing is saved.
    state: Option<String>,
}

/// An entry of the file: its key, and the cells of its rows with their columns.
struct Entry {
    key: Vec<String>,
    line: usize,
    rows: Vec<Vec<(&'static str, Option<Value>)>>,
}

fn label(key: &[String]) -> String {
    key.join("/")
}

/// Reads the text into the entries of each table that it contains.
fn read(text: &str) -> Result<HashMap<usize, Vec<Entry>>, Vec<String>> {
    let mut found: HashMap<usize, Vec<Entry>> = HashMap::new();
    let mut problems = Vec::new();
    let mut places: HashMap<Vec<String>, usize> = HashMap::new();
    let mut current: Option<usize> = None;
    let mut header: Option<Vec<Option<sheet::Column>>> = None;
    let mut blanks = 0;
    for (line, cells) in sheet::parse(text).map_err(|e| vec![e])? {
        if let Some(name) = cells[0].trim().strip_prefix('#') {
            let Some(i) = section(name.trim()) else {
                return Err(vec![format!("第 {line} 行：不認得的項目 #{name}")]);
            };
            if found.insert(i, Vec::new()).is_some() {
                return Err(vec![format!("第 {line} 行：#{name} 重複出現")]);
            }
            current = Some(i);
            header = None;
            places.clear();
            continue;
        }
        let Some(i) = current else {
            return Err(vec![
                "檔案開頭必須是項目列，例如 #tags。請以匯出的檔案為範本".into(),
            ]);
        };
        let s = &SECTIONS[i];
        let Some(columns) = &header else {
            let mut seen = HashSet::new();
            let mut columns = Vec::new();
            for cell in &cells {
                let cell = cell.trim();
                let key = cell
                    .strip_suffix(')')
                    .and_then(|c| c.rsplit_once('('))
                    .map_or(cell, |(_, key)| key.trim());
                let column = s.columns.iter().find(|c| c.0 == key);
                if column.is_none() && !cell.is_empty() {
                    return Err(vec![format!(
                        "第 {line} 行：「{}」沒有欄位 {cell}",
                        s.title
                    )]);
                }
                if column.is_some_and(|c| !seen.insert(c.0)) {
                    return Err(vec![format!("第 {line} 行：欄位 {cell} 重複")]);
                }
                columns.push(column.copied());
            }
            if let Some(key) = s.columns[..s.keys].iter().find(|c| !seen.contains(c.0)) {
                return Err(vec![format!(
                    "第 {line} 行：缺少欄位 {} ({})",
                    key.1, key.0
                )]);
            }
            header = Some(columns);
            continue;
        };
        let mut row = Vec::new();
        for (n, cell) in cells.iter().enumerate() {
            match columns.get(n).copied().flatten() {
                Some((_, _, Type::Note)) => {}
                Some((key, title, kind)) => match sheet::read(cell, kind) {
                    Ok(value) => row.push((key, value)),
                    Err(why) => problems.push(format!("第 {line} 行「{title}」{why}：{cell}")),
                },
                None if cell.trim().is_empty() => {}
                None => problems.push(format!("第 {line} 行：多出沒有標題的內容 {cell}")),
            }
        }
        let mut key: Vec<String> = s.columns[..s.keys]
            .iter()
            .map(|(name, ..)| {
                let value = row.iter().find(|c| c.0 == *name).and_then(|c| c.1.as_ref());
                match value {
                    Some(Value::String(text)) => text.trim().to_owned(),
                    Some(other) => other.to_string(),
                    None => String::new(),
                }
            })
            .collect();
        let last = s.keys - 1;
        if key[..last].iter().any(String::is_empty)
            || key[last].is_empty()
                && !matches!(
                    s.name,
                    "cameras" | "plcs" | "tags" | "variables" | "parameters"
                )
        {
            problems.push(format!("第 {line} 行：{}不可空白", s.columns[last].1));
        }
        if key[last].is_empty() {
            // The number comes later. Keep such rows apart until then.
            blanks += 1;
            key[last] = format!("\0{blanks}");
        }
        let entries = found.entry(i).or_default();
        match places.get(&key) {
            Some(at) if s.many => entries[*at].rows.push(row),
            Some(at) => problems.push(format!(
                "第 {line} 行：{} 與第 {} 行重複",
                label(&key),
                entries[*at].line
            )),
            None => {
                places.insert(key.clone(), entries.len());
                entries.push(Entry {
                    key,
                    line,
                    rows: vec![row],
                });
            }
        }
        if problems.len() >= MAX_PROBLEMS {
            break;
        }
    }
    if found.is_empty() {
        problems.push("檔案沒有內容".into());
    }
    if problems.is_empty() {
        Ok(found)
    } else {
        Err(problems)
    }
}

fn merge(table: &mut Table, entries: Vec<Entry>, i: usize, remove: bool) {
    let s = &SECTIONS[i];
    let mut old: HashMap<Vec<String>, usize> = HashMap::new();
    for (n, item) in table.iter().enumerate() {
        old.insert(item.key.clone(), n);
    }
    let named: HashSet<&Vec<String>> = entries.iter().map(|e| &e.key).collect();
    // A file with every entry also decides the order.
    let whole = remove || table.iter().all(|item| named.contains(&item.key));
    let mut next = if whole { Table::new() } else { table.clone() };
    for entry in entries {
        let before = old.get(&entry.key).copied();
        let rows = entry
            .rows
            .into_iter()
            .map(|cells| {
                let mut row = match before {
                    Some(n) if !s.many => table[n].rows[0].clone(),
                    _ => Row::new(),
                };
                for (key, value) in cells {
                    match value {
                        Some(value) => row.insert(key.into(), value),
                        None => row.remove(key),
                    };
                }
                for (column, part) in s.columns.iter().zip(&entry.key) {
                    let id = match column.2 {
                        Type::Int => part.parse::<i64>().map_or(Value::Null, Value::from),
                        _ => Value::from(part.as_str()),
                    };
                    row.insert(column.0.into(), id);
                }
                row
            })
            .collect();
        let item = tables::Item {
            key: entry.key,
            line: entry.line,
            rows,
        };
        match before {
            Some(n) if !whole => next[n] = item,
            _ => next.push(item),
        }
    }
    *table = next;
}

/// 80 and 80.0 are the same setting.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x == y || x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}
fn equal(a: &[Row], b: &[Row]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        })
}

fn summary(i: usize, before: &Table, after: &Table) -> Value {
    let old: HashMap<_, _> = before.iter().map(|item| (&item.key, &item.rows)).collect();
    let new: HashSet<_> = after.iter().map(|item| &item.key).collect();
    let (mut added, mut changed) = (Vec::new(), Vec::new());
    for item in after {
        match old.get(&item.key) {
            None => added.push(label(&item.key)),
            Some(rows) if !equal(rows, &item.rows) => changed.push(label(&item.key)),
            _ => {}
        }
    }
    let removed: Vec<String> = before
        .iter()
        .filter(|item| !new.contains(&item.key))
        .map(|item| label(&item.key))
        .collect();
    let moved = removed.is_empty()
        && added.is_empty()
        && before.iter().zip(after).any(|(a, b)| a.key != b.key);
    let same = after.len() - added.len() - changed.len();
    let list = |mut names: Vec<String>| {
        let count = names.len();
        names.truncate(MAX_NAMES);
        json!({"count":count,"names":names})
    };
    json!({
        "name":SECTIONS[i].name,"title":SECTIONS[i].title,"same":same,"moved":moved,
        "added":list(added),"changed":list(changed),"removed":list(removed)
    })
}
fn touched(part: &Value) -> bool {
    part["moved"] == true
        || ["added", "changed", "removed"]
            .iter()
            .any(|k| part[*k]["count"] != 0)
}

async fn import(
    State(a): State<Accounts>,
    Extension(session): Extension<Session>,
    control: Option<Extension<Control>>,
    Query(options): Query<Options>,
    text: String,
) -> Result<Json<Value>, Refusal> {
    let refuse = |problems| Refusal(StatusCode::BAD_REQUEST, problems);
    let mut found = read(&text).map_err(refuse)?;
    drop(text);
    let images = found.keys().any(|i| SECTIONS[*i].name == "images");
    // Passwords leave the tables before anything else sees them.
    let mut passwords = HashMap::new();
    for entry in section("users")
        .and_then(|i| found.get_mut(&i))
        .into_iter()
        .flatten()
    {
        for cells in &mut entry.rows {
            if let Some(at) = cells.iter().position(|c| c.0 == "password")
                && let Some(Value::String(text)) = cells.swap_remove(at).1
            {
                if !(12..=256).contains(&text.len()) {
                    return Err(Refusal::bad(format!(
                        "第 {} 行：密碼長度必須是 12 到 256 個位元組",
                        entry.line
                    )));
                }
                passwords.insert(entry.key[0].clone(), text);
            }
        }
    }
    let saving = options.state.is_some();
    let mut digests = HashMap::new();
    if saving {
        for (name, text) in std::mem::take(&mut passwords) {
            digests.insert(name, hash(text).await?);
        }
    }
    let with_password: HashSet<String> = digests.keys().chain(passwords.keys()).cloned().collect();

    // Held until the end, so that no old session survives a changed account.
    let mut sessions = a.sessions.lock().await;
    if !session.valid() {
        return Err(Refusal(StatusCode::UNAUTHORIZED, vec!["請重新登入".into()]));
    }
    let mut tx = a.db.begin_with("BEGIN IMMEDIATE").await.map_err(|_| DB)?;
    let mut settings = Settings::load(&mut tx, images).await?;
    if options.state.as_ref().is_some_and(|s| *s != settings.state) {
        return Err(Refusal(
            StatusCode::CONFLICT,
            vec!["預覽之後設定已有變更，請重新預覽".into()],
        ));
    }
    tables::number(&mut tx, &settings, &mut found).await?;
    let before = settings.tables();
    let mut after = before.clone();
    let named: HashSet<&str> = found.keys().map(|i| SECTIONS[*i].name).collect();
    for (i, entries) in found {
        // General settings always exist, and accounts are only ever disabled.
        let remove = options.remove && !matches!(SECTIONS[i].name, "general" | "users");
        merge(&mut after[i], entries, i, remove);
    }
    let notes = settings
        .rebuild(&mut tx, &before, &mut after, &with_password, &session.name)
        .await
        .map_err(|e| match e {
            tables::Stop::Storage => DB.into(),
            tables::Stop::Problems(p) => refuse(p),
        })?;
    let mut parts: Vec<Value> = (0..SECTIONS.len())
        .map(|i| summary(i, &before[i], &after[i]))
        .collect();
    for part in &mut parts {
        if part["name"] == "users" && !with_password.is_empty() {
            part["passwords"] = with_password.len().into();
        }
    }
    let changed = |names: &[&str]| {
        parts
            .iter()
            .any(|p| names.contains(&p["name"].as_str().unwrap_or_default()) && touched(p))
    };
    let devices = changed(&[
        "general",
        "cameras",
        "plcs",
        "templates",
        "template_events",
        "tags",
        "variables",
        "parameters",
        "events",
        "uses",
    ]);
    let reload = changed(&["images", "styles", "groups", "pages", "widgets"]);
    let (mut applying, mut problem) = (false, None);
    if saving {
        settings
            .store(&mut tx, &before, &after, devices, &digests)
            .await?;
        let action = parts
            .iter()
            .filter(|p| touched(p) || p["passwords"].is_number())
            .map(|p| {
                format!(
                    " {}+{}~{}-{}",
                    p["name"].as_str().unwrap_or_default(),
                    p["added"]["count"],
                    p["changed"]["count"],
                    p["removed"]["count"]
                )
            })
            .collect::<String>();
        sqlx::query("INSERT INTO audit(actor,action,status) VALUES(?,?,200)")
            .bind(&session.name)
            .bind(format!("settings imported:{action}"))
            .execute(&mut *tx)
            .await
            .map_err(|_| DB)?;
        tx.commit().await.map_err(|_| DB)?;
        let users = section("users").unwrap_or(0);
        let old: HashMap<_, _> = before[users].iter().map(|u| (&u.key, &u.rows)).collect();
        for user in &after[users] {
            if with_password.contains(&user.key[0])
                || old
                    .get(&user.key)
                    .is_some_and(|rows| !equal(rows, &user.rows))
            {
                for s in sessions.values_mut().filter(|s| s.name == user.key[0]) {
                    s.active.store(false, Ordering::Release);
                }
            }
        }
        // Everybody else goes on working while the devices change over.
        drop(sessions);
        if devices && let Some(Extension(control)) = control {
            control.apply().await;
            (applying, problem) = control.state();
        }
    }
    // Without a commit, the transaction takes back the numbers it handed out.
    parts.retain(|p| touched(p) || p["name"].as_str().is_some_and(|name| named.contains(name)));
    Ok(Json(
        json!({"saved":saving,"state":settings.state,"sections":parts,"notes":notes,"devices":devices,"applying":applying,"problem":problem,"reload":reload}),
    ))
}
