use super::*;
use crate::{config::Config, core::Control};
use axum::Extension;
use serde_json::{Map, Value, json};
use std::{borrow::Cow, collections::HashMap};

pub(super) type Problem = (StatusCode, Cow<'static, str>);
const INVALID: Problem = (
    StatusCode::BAD_REQUEST,
    Cow::Borrowed("請檢查設備 ID、連線、Tag 格式與警報關聯"),
);
pub(super) const STORAGE: Problem = (DB, Cow::Borrowed("資料庫讀寫失敗"));
const CONFLICT: Problem = (
    StatusCode::CONFLICT,
    Cow::Borrowed("資料已變更，請重新整理後再試"),
);

pub fn routes(db: SqlitePool) -> Router {
    Router::new()
        .route("/api/devices", get(list).post(save))
        .layer(middleware::from_fn(finish))
        .with_state(db)
}

pub(super) async fn read(db: &mut sqlx::SqliteConnection) -> Result<(Value, i64), Problem> {
    let (text, revision): (String, i64) =
        sqlx::query_as("SELECT config_toml,revision FROM system_settings WHERE id=1")
            .fetch_one(db)
            .await
            .map_err(|_| STORAGE)?;
    let mut doc: Value = toml::from_str(&text).map_err(|_| STORAGE)?;
    let single = doc.as_object_mut().ok_or(STORAGE)?.remove("camera");
    if doc["cameras"].is_null() {
        doc["cameras"] = json!([]);
    }
    if let Some(camera) = single {
        doc["cameras"]
            .as_array_mut()
            .ok_or(STORAGE)?
            .insert(0, camera);
    }
    if doc["scada"]["devices"].is_null() {
        doc["scada"]["devices"] = json!([]);
    }
    Ok((doc, revision))
}

/// Checks and stores the settings.
pub(super) async fn write(
    db: &mut sqlx::SqliteConnection,
    doc: &mut Value,
) -> Result<Config, Problem> {
    if !cfg!(feature = "nvr") {
        doc.as_object_mut().ok_or(INVALID)?.remove("cameras");
    }
    let text = toml::to_string(doc).map_err(|_| INVALID)?;
    let cfg = Config::parse(&text).map_err(|e| {
        // What only developers understand is of no use here.
        let why = super::transfer::reason(&e);
        if why.is_ascii() {
            INVALID
        } else {
            (StatusCode::BAD_REQUEST, why.into())
        }
    })?;
    sqlx::query("UPDATE system_settings SET config_toml=? WHERE id=1")
        .bind(text)
        .execute(db)
        .await
        .map_err(|_| STORAGE)?;
    Ok(cfg)
}

pub(super) async fn names(State(db): State<SqlitePool>) -> Result<Json<Value>, Problem> {
    let mut conn = db.acquire().await.map_err(|_| STORAGE)?;
    let (doc, _) = read(&mut conn).await?;
    let mut names = json!({});
    for camera in doc["cameras"].as_array().ok_or(STORAGE)? {
        if let Some(name) = camera["name"].as_str() {
            names[camera["id"].as_str().ok_or(STORAGE)?] = json!(name);
        }
    }
    Ok(Json(names))
}

async fn list(
    State(db): State<SqlitePool>,
    control: Option<Extension<Control>>,
) -> Result<Json<Value>, Problem> {
    let mut conn = db.begin().await.map_err(|_| STORAGE)?;
    let (doc, revision) = read(&mut conn).await?;
    let (applying, problem) = control.map_or((false, None), |Extension(c)| c.state());
    #[cfg(feature = "nvr")]
    let doc = {
        let mut doc = doc;
        let mut cfg =
            Config::parse(&toml::to_string(&doc).map_err(|_| STORAGE)?).map_err(|_| STORAGE)?;
        crate::storage::connections::load(&mut conn, &mut cfg, false)
            .await
            .map_err(|_| STORAGE)?;
        for (row, camera) in doc["cameras"]
            .as_array_mut()
            .ok_or(STORAGE)?
            .iter_mut()
            .zip(cfg.cameras)
        {
            if let Some(connection) = camera.connection {
                row["rtsp"] = json!(connection.url.split('?').next().unwrap_or_default());
            }
        }
        doc
    };
    // The sweep counts the same rows against the quota, including protected ones.
    let used: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(size_bytes),0) FROM recordings WHERE status='complete'",
    )
    .fetch_one(&mut *conn)
    .await
    .map_err(|_| STORAGE)?;
    conn.commit().await.map_err(|_| STORAGE)?;
    let list = |name: &str| match &doc["scada"][name] {
        Value::Null => json!([]),
        rows => rows.clone(),
    };
    Ok(Json(
        json!({"revision":revision,"applying":applying,"problem":problem,"storage":{"retention_days":doc["storage"]["retention_days"],"quota_bytes":doc["storage"]["quota_bytes"],"used_bytes":used},"cameras":doc["cameras"],"plcs":doc["scada"]["devices"],
            "variables":list("variables"),"parameters":list("parameters"),"templates":list("templates"),"nvr":cfg!(feature="nvr")}),
    ))
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Camera,
    Plc,
    Tag,
    Variable,
    Parameter,
    Template,
    Storage,
}
#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Action {
    Add,
    Edit,
    Delete,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    revision: i64,
    kind: Kind,
    action: Action,
    #[serde(default)]
    id: String,
    plc: Option<String>,
    #[serde(default)]
    fields: Map<String, Value>,
    /// All points that use the template. Without this, they stay as they are.
    points: Option<Vec<Applied>>,
    #[cfg(feature = "nvr")]
    connection: Option<crate::nvr::Connection>,
}

/// A point that uses a template, with the values that it fills in.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Applied {
    point: String,
    #[serde(default)]
    values: Map<String, Value>,
}

type Holder<'a> = (String, &'a mut Map<String, Value>);
fn named<'a>(plc: &str, rows: &'a mut Value) -> Vec<Holder<'a>> {
    let rows = rows.as_array_mut().into_iter().flatten();
    rows.filter_map(Value::as_object_mut)
        .map(|row| {
            let id = row.get("id").and_then(Value::as_str).unwrap_or_default();
            (format!("{plc}/{id}"), row)
        })
        .collect()
}
/// Every point as `plc/tag` with its settings, variables and parameters included.
fn holders(doc: &mut Value) -> Vec<Holder<'_>> {
    let mut all = Vec::new();
    for (part, rows) in doc["scada"].as_object_mut().into_iter().flatten() {
        match part.as_str() {
            "variables" => all.extend(named("var", rows)),
            "parameters" => all.extend(named("par", rows)),
            "devices" => {
                for device in rows.as_array_mut().into_iter().flatten() {
                    let plc = device["id"].as_str().unwrap_or_default().to_owned();
                    all.extend(named(&plc, &mut device["tags"]));
                }
            }
            _ => {}
        }
    }
    all
}
/// Puts a template on exactly these points.
fn assign(doc: &mut Value, id: &str, points: Vec<Applied>) -> Result<(), Problem> {
    let mut wanted: HashMap<String, Map<String, Value>> =
        points.into_iter().map(|p| (p.point, p.values)).collect();
    for (point, row) in holders(doc) {
        let mut list = match row.remove("templates") {
            Some(Value::Array(list)) => list,
            _ => Vec::new(),
        };
        let at = list.iter().position(|used| used["id"] == id);
        if let Some(values) = wanted.remove(&point) {
            let mut used = json!({"id":id});
            if !values.is_empty() {
                used["values"] = values.into();
            }
            match at {
                Some(at) => list[at] = used,
                None => list.push(used),
            }
        } else if let Some(at) = at {
            list.remove(at);
        }
        if !list.is_empty() {
            row.insert("templates".into(), list.into());
        }
    }
    match wanted.into_keys().next() {
        Some(point) => Err((
            StatusCode::BAD_REQUEST,
            format!("找不到點位 {point}").into(),
        )),
        None => Ok(()),
    }
}

fn apply_storage(doc: &mut Value, change: &Change) -> Result<(), Problem> {
    if change.action != Action::Edit {
        return Err(INVALID);
    }
    if doc["storage"].is_null() {
        doc["storage"] = json!({});
    }
    let policy = doc["storage"].as_object_mut().ok_or(INVALID)?;
    for (name, value) in &change.fields {
        if !matches!(name.as_str(), "retention_days" | "quota_bytes") {
            return Err(INVALID);
        }
        if value.is_null() {
            policy.remove(name);
        } else {
            policy.insert(name.clone(), value.clone());
        }
    }
    Ok(())
}

pub(super) fn valid_serial(name: &str) -> bool {
    #[cfg(windows)]
    let valid = name
        .to_ascii_uppercase()
        .strip_prefix("COM")
        .is_some_and(|n| n.parse::<u16>().is_ok_and(|v| v > 0));
    #[cfg(not(windows))]
    let valid = name.starts_with("/dev/tty") && !name[5..].contains('/');
    valid
}

/// The next free number for a PLC or Tag.
pub(super) async fn next_number(
    db: &mut sqlx::SqliteConnection,
    kind: &str,
) -> Result<i64, Problem> {
    sqlx::query_scalar(
        "UPDATE scada_sequences SET last_id=last_id+1 WHERE kind=? RETURNING last_id",
    )
    .bind(kind)
    .fetch_one(db)
    .await
    .map_err(|_| STORAGE)
}

/// The next free camera number above `highest` and every recorded camera.
pub(super) async fn next_camera(
    db: &mut sqlx::SqliteConnection,
    highest: i64,
) -> Result<i64, Problem> {
    sqlx::query_scalar("UPDATE system_settings SET last_camera_number=max(last_camera_number,?,coalesce((SELECT max(CAST(camera_id AS INTEGER)) FROM recordings WHERE camera_id NOT GLOB '*[^0-9]*'),0))+1 WHERE id=1 RETURNING last_camera_number")
        .bind(highest)
        .fetch_one(db)
        .await
        .map_err(|_| STORAGE)
}

fn apply(doc: &mut Value, change: &Change) -> Result<(), Problem> {
    if change.kind == Kind::Storage {
        return apply_storage(doc, change);
    }
    let rows = match change.kind {
        Kind::Camera => &mut doc["cameras"],
        Kind::Plc => &mut doc["scada"]["devices"],
        Kind::Tag => {
            let parent = change.plc.as_deref().ok_or(INVALID)?;
            let plc = doc["scada"]["devices"]
                .as_array_mut()
                .ok_or(INVALID)?
                .iter_mut()
                .find(|p| p["id"] == parent)
                .ok_or(CONFLICT)?;
            &mut plc["tags"]
        }
        Kind::Variable => &mut doc["scada"]["variables"],
        Kind::Parameter => &mut doc["scada"]["parameters"],
        Kind::Template => &mut doc["scada"]["templates"],
        Kind::Storage => return Err(INVALID),
    };
    if rows.is_null() {
        *rows = json!([]);
    }
    let rows = rows.as_array_mut().ok_or(INVALID)?;
    let index = rows.iter().position(|r| r["id"] == change.id);
    let row = match change.action {
        Action::Add => {
            if index.is_some() {
                return Err((StatusCode::CONFLICT, "此 ID 已存在".into()));
            }
            let mut row = json!({"id":change.id});
            if change.kind == Kind::Plc {
                row["tags"] = json!([]);
            }
            rows.push(row);
            rows.last_mut().ok_or(INVALID)?
        }
        Action::Edit => &mut rows[index.ok_or(CONFLICT)?],
        Action::Delete => {
            rows.remove(index.ok_or(CONFLICT)?);
            return Ok(());
        }
    };
    let fields = row.as_object_mut().ok_or(INVALID)?;
    for (name, value) in &change.fields {
        if matches!(name.as_str(), "id" | "tags" | "env_prefix" | "connection") {
            return Err(INVALID);
        }
        if value.is_null() {
            fields.remove(name);
        } else {
            fields.insert(name.clone(), value.clone());
        }
    }
    if change.kind == Kind::Plc
        && let Some(serial) = fields.get("serial").and_then(Value::as_str)
        && !valid_serial(serial)
    {
        return Err((StatusCode::BAD_REQUEST, "請輸入有效的串列埠".into()));
    }
    Ok(())
}

async fn save(
    State(db): State<SqlitePool>,
    control: Option<Extension<Control>>,
    Json(mut change): Json<Change>,
) -> Result<StatusCode, Problem> {
    let mut tx = db
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|_| STORAGE)?;
    let (mut doc, revision) = read(&mut tx).await?;
    if revision != change.revision {
        return Err(CONFLICT);
    }
    if change.action == Action::Add && change.kind == Kind::Template && change.id.is_empty() {
        let used = doc["scada"]["templates"].as_array().into_iter().flatten();
        let highest = used
            .filter_map(|t| t["id"].as_str()?.parse::<i64>().ok())
            .max();
        change.id = (highest.unwrap_or(0) + 1).to_string();
    }
    // Variables and parameters have a history too, so their numbers are never used again.
    if change.action == Action::Add
        && matches!(
            change.kind,
            Kind::Plc | Kind::Tag | Kind::Variable | Kind::Parameter
        )
    {
        let kind = if change.kind == Kind::Plc {
            "plc"
        } else {
            "tag"
        };
        if change.id.is_empty() {
            change.id = next_number(&mut tx, kind).await?.to_string();
        } else if let Ok(number) = change.id.parse::<i64>() {
            sqlx::query("UPDATE scada_sequences SET last_id=max(last_id,?) WHERE kind=?")
                .bind(number)
                .bind(kind)
                .execute(&mut *tx)
                .await
                .map_err(|_| STORAGE)?;
        }
    }
    #[cfg(feature = "nvr")]
    {
        if change.kind == Kind::Camera && change.action == Action::Add && change.id.is_empty() {
            let highest = doc["cameras"]
                .as_array()
                .ok_or(INVALID)?
                .iter()
                .filter_map(|row| row["id"].as_str()?.parse::<i64>().ok())
                .max()
                .unwrap_or(0);
            change.id = next_camera(&mut tx, highest).await?.to_string();
        }
        if change.kind == Kind::Camera && change.action != Action::Delete {
            if let Some(connection) = &mut change.connection {
                let ip = connection.normalize().map_err(|_| {
                    (
                        StatusCode::BAD_REQUEST,
                        "請輸入含有效 IP 的 RTSP 網址，帳密中的特殊字元需使用百分比編碼".into(),
                    )
                })?;
                change.fields.insert("allowed_ip".into(), json!(ip));
            } else if change.action == Action::Add || change.fields.contains_key("allowed_ip") {
                return Err((StatusCode::BAD_REQUEST, "請填寫 RTSP 網址".into()));
            }
        }
    }
    apply(&mut doc, &change)?;
    if change.kind == Kind::Template
        && let Some(points) = match change.action {
            Action::Delete => Some(Vec::new()),
            _ => change.points.take(),
        }
    {
        assign(&mut doc, &change.id, points)?;
    }
    #[cfg(not(feature = "nvr"))]
    if matches!(change.kind, Kind::Camera | Kind::Storage) {
        return Err(INVALID);
    }
    let cfg = write(&mut tx, &mut doc).await?;
    #[cfg(not(feature = "nvr"))]
    let _ = cfg;
    #[cfg(feature = "nvr")]
    if change.kind == Kind::Camera {
        let mut cfg = cfg;
        if change.action == Action::Delete {
            sqlx::query("DELETE FROM camera_connections WHERE camera_id=?")
                .bind(&change.id)
                .execute(&mut *tx)
                .await
                .map_err(|_| STORAGE)?;
        } else {
            let camera = cfg
                .cameras
                .iter_mut()
                .find(|c| c.id == change.id)
                .ok_or(INVALID)?;
            camera.connection = change.connection;
        }
        crate::storage::connections::load(&mut tx, &mut cfg, false)
            .await
            .map_err(|_| {
                (
                    StatusCode::BAD_REQUEST,
                    "請確認 RTSP 來源未重複且金鑰可用".into(),
                )
            })?;
    }
    tx.commit().await.map_err(|_| STORAGE)?;
    if let Some(Extension(control)) = control {
        control.apply().await;
    }
    Ok(StatusCode::NO_CONTENT)
}
