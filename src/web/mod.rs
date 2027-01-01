pub mod accounts;
mod clip;
mod devices;
#[cfg(feature = "nvr")]
pub mod live;
mod parameters;
pub(crate) mod programs;
mod transfer;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{
        HeaderValue, StatusCode,
        header::{AUTHORIZATION, CACHE_CONTROL},
    },
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tower_http::services::ServeFile;
type Error = StatusCode;
const DB: Error = Error::SERVICE_UNAVAILABLE;
const MISSING: Error = Error::NOT_FOUND;

pub fn router(pool: SqlitePool, token: HeaderValue) -> Router {
    build(
        pool,
        token,
        Router::new().route("/api/cameras", get(|| async { Json(Vec::<String>::new()) })),
    )
}
#[cfg(feature = "nvr")]
pub fn with_live(pool: SqlitePool, token: HeaderValue, live: live::Streams) -> Router {
    build(pool, token, live::routes(live))
}
fn build(pool: SqlitePool, token: HeaderValue, extra: Router) -> Router {
    let scada = crate::scada::web::routes(pool.clone());
    public()
        .route(
            "/accounts.js",
            get(|| async { ([("content-type", "text/javascript")], "") }),
        )
        .merge(media(pool, extra).layer(middleware::from_fn_with_state(token, authorize)))
        .merge(scada)
}
fn media(pool: SqlitePool, extra: Router) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/api/camera-names", get(devices::names))
        .route("/api/archive-cameras", get(archive_cameras))
        .route("/api/recordings", get(list))
        .route("/api/events/{id}/recordings", get(event_clips))
        .route("/api/events/{id}/clips/{recording}", get(clip::event_clip))
        .route("/api/recordings/{id}", get(file))
        .with_state(pool)
        .merge(extra)
        .layer(DefaultBodyLimit::max(65536))
}
fn public() -> Router {
    Router::new()
        .route(
            "/",
            get(|| async { Html(include_str!("../../www/index.html")) }),
        )
        .route(
            "/replay",
            get(|| async { Html(include_str!("../../www/replay.html")) }),
        )
        .route(
            "/replay.js",
            get(|| async {
                (
                    [("Content-Type", "text/javascript; charset=utf-8")],
                    include_str!("../../www/replay.js"),
                )
            }),
        )
        .route(
            "/mimic.js",
            get(|| async {
                (
                    [("Content-Type", "text/javascript; charset=utf-8")],
                    include_str!("../../www/mimic.js"),
                )
            }),
        )
        .route(
            "/pickers.js",
            get(|| async {
                (
                    [("Content-Type", "text/javascript; charset=utf-8")],
                    include_str!("../../www/pickers.js"),
                )
            }),
        )
        .route(
            "/panels.js",
            get(|| async {
                (
                    [("Content-Type", "text/javascript; charset=utf-8")],
                    include_str!("../../www/panels.js"),
                )
            }),
        )
        .route(
            "/groups.js",
            get(|| async {
                (
                    [("Content-Type", "text/javascript; charset=utf-8")],
                    include_str!("../../www/groups.js"),
                )
            }),
        )
        .route(
            "/transfer.js",
            get(|| async {
                (
                    [("Content-Type", "text/javascript; charset=utf-8")],
                    include_str!("../../www/transfer.js"),
                )
            }),
        )
        .route(
            "/join.js",
            get(|| async {
                (
                    [("Content-Type", "text/javascript; charset=utf-8")],
                    include_str!("../../www/join.js"),
                )
            }),
        )
        .route(
            "/actions.js",
            get(|| async {
                (
                    [("Content-Type", "text/javascript; charset=utf-8")],
                    include_str!("../../www/actions.js"),
                )
            }),
        )
        .route(
            "/event-film.js",
            get(|| async {
                (
                    [("Content-Type", "text/javascript; charset=utf-8")],
                    include_str!("../../www/event-film.js"),
                )
            }),
        )
        .route(
            "/recordings.js",
            get(|| async {
                (
                    [("Content-Type", "text/javascript; charset=utf-8")],
                    include_str!("../../www/recordings.js"),
                )
            }),
        )
        .route(
            "/styles.js",
            get(|| async {
                (
                    [("Content-Type", "text/javascript; charset=utf-8")],
                    include_str!("../../www/styles.js"),
                )
            }),
        )
        .route(
            "/video-layer.js",
            get(|| async {
                (
                    [("Content-Type", "text/javascript; charset=utf-8")],
                    include_str!("../../www/video-layer.js"),
                )
            }),
        )
        .route(
            "/designer.js",
            get(|| async {
                (
                    [("Content-Type", "text/javascript; charset=utf-8")],
                    include_str!("../../www/designer.js"),
                )
            }),
        )
        .route(
            "/scada.js",
            get(|| async {
                (
                    [("Content-Type", "text/javascript; charset=utf-8")],
                    include_str!("../../www/scada.js"),
                )
            }),
        )
        .route(
            "/scada.css",
            get(|| async {
                (
                    [("Content-Type", "text/css; charset=utf-8")],
                    include_str!("../../www/scada.css"),
                )
            }),
        )
}
/// Finishes a change even when the page that asked for it is closed meanwhile.
/// Otherwise something could be stored that never gets applied.
async fn finish(req: Request, next: Next) -> Result<Response, Error> {
    tokio::spawn(next.run(req)).await.map_err(|_| DB)
}
async fn authorize(
    State(token): State<HeaderValue>,
    req: Request,
    next: Next,
) -> Result<Response, Error> {
    if req.headers().get(AUTHORIZATION) != Some(&token) {
        return Err(Error::UNAUTHORIZED);
    }
    let mut response = next.run(req).await;
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    Ok(response)
}
async fn archive_cameras(State(pool): State<SqlitePool>) -> Result<Json<Vec<String>>, Error> {
    sqlx::query_scalar(
        "SELECT DISTINCT camera_id FROM recordings WHERE status='complete' ORDER BY camera_id",
    )
    .fetch_all(&pool)
    .await
    .map(Json)
    .map_err(|_| DB)
}
async fn health(State(pool): State<SqlitePool>) -> Result<&'static str, Error> {
    sqlx::query("SELECT id FROM recordings LIMIT 1")
        .fetch_optional(&pool)
        .await
        .map_err(|_| DB)?;
    Ok("ok")
}

#[derive(Deserialize)]
struct Window {
    from: i64,
    to: i64,
    camera: Option<String>,
}
#[derive(Serialize, sqlx::FromRow)]
struct Clip {
    id: i64,
    camera_id: String,
    start_utc_ms: i64,
    end_utc_ms: i64,
    codec: String,
    size_bytes: i64,
}
async fn event_clips(
    State(pool): State<SqlitePool>,
    Path(id): Path<i64>,
) -> Result<Json<Vec<Clip>>, Error> {
    sqlx::query_as(
        "SELECT r.id,r.camera_id,r.start_utc_ms,r.end_utc_ms,r.codec,r.size_bytes
    FROM recordings r JOIN recording_events e ON e.recording_id=r.id
    WHERE e.event_id=? AND r.status='complete' ORDER BY r.start_utc_ms,r.id",
    )
    .bind(format!("alarm:{id}"))
    .fetch_all(&pool)
    .await
    .map(Json)
    .map_err(|_| DB)
}
async fn list(
    State(pool): State<SqlitePool>,
    Query(w): Query<Window>,
) -> Result<Json<Vec<Clip>>, Error> {
    if w.to <= w.from || w.to.saturating_sub(w.from) > 86400000 {
        return Err(Error::BAD_REQUEST);
    }
    let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT id,camera_id,start_utc_ms,end_utc_ms,codec,size_bytes FROM recordings WHERE status='complete' AND end_utc_ms>",
    );
    query
        .push_bind(w.from)
        .push(" AND start_utc_ms<")
        .push_bind(w.to);
    if let Some(id) = w.camera {
        query.push(" AND camera_id=").push_bind(id);
    }
    let rows = query
        .push(" ORDER BY start_utc_ms,id LIMIT 2001")
        .build_query_as::<Clip>()
        .fetch_all(&pool)
        .await
        .map_err(|_| DB)?;
    if rows.len() > 2000 {
        return Err(Error::PAYLOAD_TOO_LARGE);
    }
    Ok(Json(rows))
}

#[derive(Deserialize)]
struct Playback {
    #[serde(default)]
    h264: bool,
}
async fn file(
    State(pool): State<SqlitePool>,
    Path(id): Path<i64>,
    Query(play): Query<Playback>,
    req: Request,
) -> Result<Response, Error> {
    let (path, codec): (String, String) =
        sqlx::query_as("SELECT path,codec FROM recordings WHERE id=? AND status='complete'")
            .bind(id)
            .fetch_optional(&pool)
            .await
            .map_err(|_| DB)?
            .ok_or(MISSING)?;
    let root = tokio::fs::canonicalize(crate::config::recording_dir())
        .await
        .map_err(|_| MISSING)?;
    let path = tokio::fs::canonicalize(path).await.map_err(|_| MISSING)?;
    if !path.starts_with(root) || path.extension().is_none_or(|x| x != "mp4") {
        return Err(MISSING);
    }
    if play.h264 && codec == "h265" {
        return transcode(path).await;
    }
    let result = ServeFile::new(path)
        .try_call(req)
        .await
        .map_err(|_| MISSING)?;
    Ok(result.into_response())
}

async fn transcode(path: std::path::PathBuf) -> Result<Response, Error> {
    use std::process::Stdio;
    static LIMIT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let _permit = LIMIT.try_acquire().map_err(|_| Error::TOO_MANY_REQUESTS)?;
    let mut child = tokio::process::Command::new("ffmpeg")
        .kill_on_drop(true)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-f",
            "mov",
            "-i",
        ])
        .arg(path)
        .args([
            "-an",
            "-c:v",
            "libx264",
            "-threads",
            "2",
            "-preset",
            "veryfast",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "frag_keyframe+empty_moov",
            "-f",
            "mp4",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| DB)?;
    let stdout = child.stdout.take().ok_or(DB)?;
    let stream = tokio_util::io::ReaderStream::new(stdout);
    let body = async_stream::stream! {
    let _guard=_permit;
    use futures_util::StreamExt;
    let mut stream=stream;
    while let Some(chunk)=stream.next().await{yield chunk;}
    if !child.wait().await.is_ok_and(|s|s.success()){yield Err(std::io::Error::other("transcode failed"));}
    };
    Ok((
        [("content-type", "video/mp4")],
        axum::body::Body::from_stream(body),
    )
        .into_response())
}
