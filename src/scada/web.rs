mod layout;
mod replay;
pub(crate) mod stream;
mod styles;
use super::utc;
use axum::{
    Json, Router,
    extract::{Path, Query, Request, State},
    http::{HeaderValue, StatusCode, header::AUTHORIZATION},
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::SqlitePool;

type Error = StatusCode;
const DB: Error = Error::SERVICE_UNAVAILABLE;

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
        .route("/api/scada/layout", get(layout::get).post(layout::save))
        .route("/api/scada/styles", get(styles::list).post(styles::save))
        .route("/api/scada/names", get(names))
        .route("/api/scada/tags", get(tags))
        .route("/api/scada/history", get(history))
        .route("/api/scada/alarms", get(alarms))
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
    if request.method() == axum::http::Method::POST {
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

async fn names(State(db): State<SqlitePool>) -> Result<Json<Value>, Error> {
    let text: String = sqlx::query_scalar("SELECT config_toml FROM system_settings WHERE id=1")
        .fetch_one(&db)
        .await
        .map_err(|_| DB)?;
    let config = crate::config::Config::parse(&text).map_err(|_| DB)?;
    let mut names = serde_json::json!({});
    for device in config.scada.devices {
        let plc = device.name.as_ref().unwrap_or(&device.id);
        for tag in device.tags {
            names[format!("{}/{}", device.id, tag.id)] =
                serde_json::json!({"plc":plc,"tag":tag.name.as_ref().unwrap_or(&tag.id)});
        }
    }
    Ok(Json(names))
}
