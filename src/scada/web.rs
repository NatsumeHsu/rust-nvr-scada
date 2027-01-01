pub(crate) mod groups;
pub(crate) mod images;
pub(crate) mod layout;
mod replay;
pub(crate) mod stream;
pub(crate) mod styles;
mod trend;
use super::{
    PARAMETER,
    alarm::{NAMES, TITLES},
    utc,
};
use axum::{
    Json, Router,
    extract::{Path, Query, Request, State},
    http::{
        HeaderMap, HeaderName, HeaderValue, StatusCode,
        header::{AUTHORIZATION, ETAG, IF_MATCH},
    },
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::SqlitePool;
use std::hash::{DefaultHasher, Hash, Hasher};

type Error = StatusCode;
const DB: Error = Error::SERVICE_UNAVAILABLE;

type Version = [(HeaderName, String); 1];
/// Names the content of the pages, styles or groups.
fn version(value: &Value) -> Version {
    let mut hasher = DefaultHasher::new();
    value.to_string().hash(&mut hasher);
    [(ETAG, format!("\"{:016x}\"", hasher.finish()))]
}
/// Several people can edit these. Nobody replaces content without having seen it.
fn agree(headers: &HeaderMap, stored: &Value) -> Result<(), Error> {
    match headers.get(IF_MATCH) {
        Some(seen) if seen.as_bytes() != version(stored)[0].1.as_bytes() => {
            Err(Error::PRECONDITION_FAILED)
        }
        _ => Ok(()),
    }
}

fn token(name: &str) -> Option<HeaderValue> {
    let secret = std::env::var(name).ok()?;
    if secret.len() < 32 || !secret.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    let mut token = HeaderValue::from_str(&format!("Bearer {secret}")).ok()?;
    token.set_sensitive(true);
    Some(token)
}
pub fn routes(db: SqlitePool) -> Router {
    let Some(read) = token("SCADA_READ_TOKEN") else {
        return Router::new();
    };
    let health = token("NVR_HEALTH_TOKEN");
    if health.as_ref() == Some(&read) {
        tracing::error!("use separate SCADA and NVR credentials");
        return Router::new();
    }
    let ack = token("SCADA_ACK_TOKEN").filter(|t| t != read && Some(t) != health.as_ref());
    let ws = stream::routes(db.clone(), Some(read.clone()), None);
    data_routes(db)
        .layer(middleware::from_fn_with_state((read, ack), auth))
        .merge(ws)
}
pub(crate) fn data_routes(db: SqlitePool) -> Router {
    Router::new()
        .route(
            "/api/scada/layout",
            get(layout::get)
                .post(layout::save)
                .layer(axum::extract::DefaultBodyLimit::max(images::MAX_BYTES)),
        )
        .route("/api/scada/styles", get(styles::list).post(styles::save))
        .route(
            "/api/scada/images",
            get(images::list)
                .post(images::add)
                .layer(axum::extract::DefaultBodyLimit::max(images::MAX_BYTES)),
        )
        .route(
            "/api/scada/images/{id}",
            get(images::show).delete(images::remove),
        )
        .route("/api/scada/groups", get(groups::list).post(groups::save))
        .route("/api/scada/names", get(names))
        .route("/api/scada/tags", get(tags))
        .route("/api/scada/history", get(history))
        .route("/api/scada/trend", get(trend::trend))
        .route("/api/scada/alarms", get(alarms))
        .route("/api/scada/alarm-log", get(alarm_log))
        .route("/api/scada/alarms/ack", post(acknowledge_all))
        .route("/api/scada/alarms/{id}/ack", post(acknowledge))
        .route("/api/scada/alarms/{id}/replay", get(replay::replay))
        .with_state(db)
}
async fn auth(
    State((read, ack)): State<(HeaderValue, Option<HeaderValue>)>,
    request: Request,
    next: Next,
) -> Result<Response, Error> {
    let supplied = request
        .headers()
        .get(AUTHORIZATION)
        .ok_or(Error::UNAUTHORIZED)?;
    if !request.method().is_safe() {
        if ack.as_ref() != Some(supplied) {
            return Err(Error::FORBIDDEN);
        }
    } else if supplied != read {
        return Err(Error::UNAUTHORIZED);
    }
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert("cache-control", HeaderValue::from_static("no-store"));
    Ok(response)
}
#[derive(Serialize, sqlx::FromRow)]
struct Sample {
    device: String,
    tag: String,
    utc_ms: i64,
    quality: String,
    #[sqlx(json(nullable))]
    value: Option<Value>,
}
#[derive(Deserialize)]
struct Filter {
    device: Option<String>,
    #[serde(default)]
    offset: u32,
}
async fn tags(
    State(db): State<SqlitePool>,
    Query(q): Query<Filter>,
) -> Result<Json<Vec<Sample>>, Error> {
    let now = utc().map_err(|_| DB)?;
    sqlx::query_as("SELECT device,tag,utc_ms,CASE WHEN quality='Good' AND stale_at<=?1 THEN 'Stale' ELSE quality END quality,
 CASE WHEN quality='Good' AND stale_at>?1 THEN value_json END AS value FROM tag_current
 WHERE (?2 IS NULL OR device=?2) ORDER BY device,tag LIMIT 2000 OFFSET ?3")
 .bind(now).bind(q.device).bind(q.offset).fetch_all(&db).await.map(Json).map_err(|_|DB)
}
#[derive(Deserialize)]
struct Window {
    device: String,
    tag: String,
    from: i64,
    to: i64,
}
async fn history(
    State(db): State<SqlitePool>,
    Query(w): Query<Window>,
) -> Result<Json<Vec<Sample>>, Error> {
    if w.from >= w.to {
        return Err(Error::BAD_REQUEST);
    }
    let rows=sqlx::query_as("SELECT device,tag,utc_ms,quality,value_json AS value FROM tag_history WHERE device=? AND tag=? AND utc_ms>=? AND utc_ms<? ORDER BY utc_ms,id LIMIT 2001")
 .bind(w.device).bind(w.tag).bind(w.from).bind(w.to).fetch_all(&db).await.map_err(|_|DB)?;
    if rows.len() > 2000 {
        return Err(Error::PAYLOAD_TOO_LARGE);
    }
    Ok(Json(rows))
}
#[derive(Serialize, sqlx::FromRow)]
struct Alarm {
    id: i64,
    device: String,
    tag: String,
    level: String,
    raised_ms: i64,
    camera_id: Option<String>,
    video_from_ms: Option<i64>,
    video_to_ms: Option<i64>,
    cleared_ms: Option<i64>,
    ack_ms: Option<i64>,
    record: bool,
    #[sqlx(json)]
    raised_value: Value,
}
async fn alarms(
    State(db): State<SqlitePool>,
    Query(q): Query<Filter>,
) -> Result<Json<Vec<Alarm>>, Error> {
    sqlx::query_as("SELECT * FROM alarms WHERE (?1 IS NULL OR device=?1) ORDER BY cleared_ms IS NULL DESC,id DESC LIMIT 2000 OFFSET ?2")
 .bind(q.device).bind(q.offset).fetch_all(&db).await.map(Json).map_err(|_|DB)
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum Which {
    #[default]
    All,
    Alarm,
    Open,
    Unack,
    Cleared,
    Record,
}
#[derive(Deserialize)]
struct LogFilter {
    device: Option<String>,
    from: i64,
    to: i64,
    #[serde(default)]
    state: Which,
    /// Part of the event name.
    #[serde(default)]
    event: String,
    /// Part of the PLC or Tag name.
    #[serde(default)]
    point: String,
    #[serde(default)]
    offset: u32,
}
/// Searches all events by time, newest first, 100 at once.
async fn alarm_log(
    State(db): State<SqlitePool>,
    Query(q): Query<LogFilter>,
) -> Result<Json<Vec<Alarm>>, Error> {
    let wanted = q.point.trim().to_lowercase();
    // Names live in the settings, so find the matching points there first.
    let points: Vec<String> = if wanted.is_empty() {
        Vec::new()
    } else {
        point_names(&configured(&db).await?)
            .filter(|(_, plc, tag)| format!("{plc} / {tag}").to_lowercase().contains(&wanted))
            .map(|(id, _, _)| id)
            .collect()
    };
    // The screens show other names for the limits than those that are stored.
    let event = q.event.trim().to_lowercase();
    let limits: Vec<&str> = std::iter::zip(NAMES, TITLES)
        .filter(|(_, title)| title.contains(&event))
        .map(|(name, _)| name)
        .collect();
    let state = match q.state {
        Which::All => "1",
        Which::Alarm => "record=0",
        Which::Open => "record=0 AND cleared_ms IS NULL",
        Which::Unack => "record=0 AND ack_ms IS NULL",
        Which::Cleared => "record=0 AND cleared_ms IS NOT NULL",
        Which::Record => "record=1",
    };
    // Only the fixed condition above is put into the text; all input is bound.
    let sql = format!(
        "SELECT * FROM alarms WHERE raised_ms>=?1 AND raised_ms<?2 AND (?3 IS NULL OR device=?3)
         AND (?4='' OR instr(lower(level),?4)>0 OR level IN (SELECT value FROM json_each(?8)))
         AND (?5='' OR device||'/'||tag IN (SELECT value FROM json_each(?6))
              OR instr(lower(device||'/'||tag),?5)>0)
         AND {state} ORDER BY raised_ms DESC,id DESC LIMIT 100 OFFSET ?7"
    );
    sqlx::query_as(&sql)
        .bind(q.from)
        .bind(q.to)
        .bind(q.device)
        .bind(event)
        .bind(wanted)
        .bind(sqlx::types::Json(points))
        .bind(q.offset)
        .bind(sqlx::types::Json(limits))
        .fetch_all(&db)
        .await
        .map(Json)
        .map_err(|_| DB)
}
async fn acknowledge(
    State(db): State<SqlitePool>,
    Path(id): Path<i64>,
) -> Result<StatusCode, Error> {
    let result =
        sqlx::query("UPDATE alarms SET ack_ms=? WHERE id=? AND ack_ms IS NULL AND record=0")
            .bind(utc().map_err(|_| DB)?)
            .bind(id)
            .execute(&db)
            .await
            .map_err(|_| DB)?;
    if result.rows_affected() == 0 {
        return Err(Error::CONFLICT);
    }
    tracing::info!(id, "local alarm acknowledged");
    Ok(StatusCode::NO_CONTENT)
}

async fn configured(db: &SqlitePool) -> Result<super::Config, Error> {
    let text: String = sqlx::query_scalar("SELECT config_toml FROM system_settings WHERE id=1")
        .fetch_one(db)
        .await
        .map_err(|_| DB)?;
    let config = crate::config::Config::parse(&text).map_err(|_| DB)?;
    Ok(config.scada)
}
/// Confirms the alarms that a screen showed. Others that were raised meanwhile stay.
async fn acknowledge_all(
    State(db): State<SqlitePool>,
    Json(ids): Json<Vec<i64>>,
) -> Result<Json<u64>, Error> {
    if ids.len() > 2000 {
        return Err(Error::BAD_REQUEST);
    }
    let result = sqlx::query(
        "UPDATE alarms SET ack_ms=? WHERE ack_ms IS NULL AND record=0
         AND id IN (SELECT value FROM json_each(?))",
    )
    .bind(utc().map_err(|_| DB)?)
    .bind(sqlx::types::Json(ids))
    .execute(&db)
    .await
    .map_err(|_| DB)?;
    Ok(Json(result.rows_affected()))
}

/// Every configured point as `plc/tag` with the names of its PLC and Tag.
fn point_names(config: &super::Config) -> impl Iterator<Item = (String, &str, &str)> {
    config.all().flat_map(|device| {
        device.tags.iter().map(|tag| {
            let name = tag.name.as_ref().unwrap_or(&tag.id);
            (
                format!("{}/{}", device.id, tag.id),
                device.title(),
                name.as_str(),
            )
        })
    })
}
async fn names(State(db): State<SqlitePool>) -> Result<Json<Value>, Error> {
    let config = configured(&db).await?;
    let mut names = serde_json::json!({});
    for (id, plc, tag) in point_names(&config) {
        names[id] = serde_json::json!({"plc": plc, "tag": tag});
    }
    // A screen can change these.
    for p in &config.parameters {
        names[format!("{PARAMETER}/{}", p.id)]["parameter"] =
            serde_json::json!({"kind": p.kind, "min": p.min, "max": p.max});
    }
    Ok(Json(names))
}
