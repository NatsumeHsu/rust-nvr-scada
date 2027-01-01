//! Seekable H.264 copies of event video for browsers that cannot decode H.265.
use super::{DB, Error, MISSING};
use axum::{
    extract::{Path, Request, State},
    response::{IntoResponse, Response},
};
use sqlx::SqlitePool;
use std::{path::Path as File, process::Stdio, time::Duration};
use tokio::{fs, process::Command, sync::Mutex, time::timeout};
use tower_http::services::ServeFile;

const KEPT: usize = 50;
// One conversion at a time. It also keeps two requests from writing the same copy.
static CONVERTING: Mutex<()> = Mutex::const_new(());

pub async fn event_clip(
    State(db): State<SqlitePool>,
    Path((event, recording)): Path<(i64, i64)>,
    req: Request,
) -> Result<Response, Error> {
    let (path, start, end, from, to): (String, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT r.path,r.start_utc_ms,r.end_utc_ms,a.video_from_ms,a.video_to_ms
         FROM recording_events e JOIN recordings r ON r.id=e.recording_id
         JOIN alarms a ON e.event_id='alarm:'||a.id
         WHERE a.id=? AND r.id=? AND r.status='complete' AND a.video_from_ms IS NOT NULL",
    )
    .bind(event)
    .bind(recording)
    .fetch_optional(&db)
    .await
    .map_err(|_| DB)?
    .ok_or(MISSING)?;
    let root = fs::canonicalize(crate::config::recording_dir())
        .await
        .map_err(|_| MISSING)?;
    let source = fs::canonicalize(path).await.map_err(|_| MISSING)?;
    if !source.starts_with(&root) || source.extension().is_none_or(|x| x != "mp4") {
        return Err(MISSING);
    }
    let dir = root.join(".clips");
    let target = dir.join(format!("{event}-{recording}.mp4"));
    if !fs::try_exists(&target).await.unwrap_or(false) {
        let _turn = CONVERTING.lock().await;
        if !fs::try_exists(&target).await.unwrap_or(false) {
            let first = from.max(start);
            let part = target.with_extension("part");
            fs::create_dir_all(&dir).await.map_err(|_| DB)?;
            let done = convert(&source, &part, first - start, to.min(end) - first).await;
            if !done {
                let _ = fs::remove_file(&part).await;
                tracing::warn!(event, recording, "event clip conversion failed");
                return Err(DB);
            }
            fs::rename(&part, &target).await.map_err(|_| DB)?;
            prune(&dir).await;
        }
    }
    let response = ServeFile::new(target)
        .try_call(req)
        .await
        .map_err(|_| MISSING)?;
    Ok(response.into_response())
}

async fn convert(source: &File, part: &File, skip_ms: i64, length_ms: i64) -> bool {
    let seconds = |ms: i64| format!("{}.{:03}", ms / 1000, ms % 1000);
    let mut command = Command::new("ffmpeg");
    command
        .kill_on_drop(true)
        .args(["-nostdin", "-v", "error", "-y"])
        .args(["-protocol_whitelist", "file", "-f", "mov"])
        .args(["-ss", &seconds(skip_ms), "-i"])
        .arg(source)
        .args(["-t", &seconds(length_ms), "-an", "-c:v", "libx264"])
        .args(["-threads", "2", "-preset", "veryfast", "-g", "15"])
        .args(["-pix_fmt", "yuv420p", "-movflags", "+faststart"])
        .args(["-f", "mp4"])
        .arg(part)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    matches!(timeout(Duration::from_secs(300), command.status()).await, Ok(Ok(s)) if s.success())
}

/// The copies can be made again, so only the newest are kept.
async fn prune(dir: &File) {
    let Ok(mut entries) = fs::read_dir(dir).await else {
        return;
    };
    let mut files = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        if entry.path().extension().is_some_and(|x| x == "mp4")
            && let Ok(modified) = entry.metadata().await.and_then(|m| m.modified())
        {
            files.push((modified, entry.path()));
        }
    }
    files.sort_by(|a, b| b.cmp(a));
    for (_, path) in files.into_iter().skip(KEPT) {
        let _ = fs::remove_file(path).await;
    }
}
