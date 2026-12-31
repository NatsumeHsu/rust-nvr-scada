#[cfg(feature = "nvr")]
pub mod live;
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
    build(pool, token, Router::new())
}
#[cfg(feature = "nvr")]
pub fn with_live(pool: SqlitePool, token: HeaderValue, live: live::Live) -> Router {
    build(pool, token, live::routes(live))
}
fn build(pool: SqlitePool, token: HeaderValue, extra: Router) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/api/recordings", get(list))
        .route("/api/recordings/{id}", get(file))
        .with_state(pool)
        .merge(extra)
        .layer(DefaultBodyLimit::max(65536))
        .layer(middleware::from_fn_with_state(token, authorize));
    Router::new()
        .route(
            "/",
            get(|| async { Html(include_str!("../../www/index.html")) }),
        )
        .merge(api)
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
async fn list(
    State(pool): State<SqlitePool>,
    Query(w): Query<Window>,
) -> Result<Json<Vec<Clip>>, Error> {
    if w.to <= w.from || w.to.saturating_sub(w.from) > 86400000 {
        return Err(Error::BAD_REQUEST);
    }
    let rows=sqlx::query_as("SELECT id,camera_id,start_utc_ms,end_utc_ms,codec,size_bytes FROM recordings WHERE status='complete' AND end_utc_ms>? AND start_utc_ms<? ORDER BY start_utc_ms,id LIMIT 2001")
 .bind(w.from).bind(w.to).fetch_all(&pool).await.map_err(|_|DB)?;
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
    let root = tokio::fs::canonicalize("recordings")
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
