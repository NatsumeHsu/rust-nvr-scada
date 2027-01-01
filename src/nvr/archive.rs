use super::{Camera, Failure, now};
use serde::Deserialize;
use sqlx::SqlitePool;
use std::{
    collections::HashSet,
    path::Path,
    time::{Duration, UNIX_EPOCH},
};
use tokio::{fs, sync::oneshot, task::JoinHandle};
use tracing::{info, warn};

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    retention_days: Option<u32>,
    quota_bytes: Option<i64>,
    low_space_bytes: u64,
    #[serde(skip)]
    pub guard_ms: i64,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            guard_ms: 0,
            retention_days: None,
            quota_bytes: None,
            low_space_bytes: 1_000_000_000,
        }
    }
}
impl Policy {
    pub fn check(&self) -> Result<(), Failure> {
        if self
            .retention_days
            .is_some_and(|d| !(1..=36500).contains(&d))
            || self.quota_bytes.is_some_and(|q| q <= 0)
        {
            return Err("invalid storage retention_days or quota_bytes".into());
        }
        Ok(())
    }
}
pub struct Archive {
    _lock: std::fs::File,
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
}
impl Archive {
    pub async fn close(self) -> Result<(), Failure> {
        let _ = self.stop.send(());
        self.task.await?;
        Ok(())
    }
}

pub async fn open(
    ready: &[(Camera, String)],
    db: SqlitePool,
    policy: Policy,
) -> Result<Option<Archive>, Failure> {
    if ready.is_empty() {
        return Ok(None);
    }
    let root = Path::new(crate::config::recording_dir());
    fs::create_dir_all(root).await?;
    if fs::symlink_metadata(root).await?.file_type().is_symlink() {
        return Err("recordings root cannot be a symlink".into());
    }
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join(".writer"))
        .await?
        .into_std()
        .await;
    lock.try_lock()
        .map_err(|_| "recordings directory already in use or cannot be locked")?;
    for (camera, _) in ready {
        let dir = root.join(&camera.id);
        fs::create_dir_all(&dir).await?;
        if fs::symlink_metadata(&dir).await?.file_type().is_symlink() {
            return Err("camera directory cannot be a symlink".into());
        }
        recover(&db, root, camera).await?;
    }
    let (stop, mut stopped) = oneshot::channel();
    let task = tokio::spawn(async move {
        loop {
            if let Err(error) = sweep(&db, root, &policy).await {
                warn!(%error,"storage maintenance failed")
            }
            tokio::select! {_= &mut stopped=>break,_=tokio::time::sleep(Duration::from_secs(60))=>{}}
        }
    });
    Ok(Some(Archive {
        _lock: lock,
        stop,
        task,
    }))
}

// Only files created by the recorder are eligible for automatic management.
fn managed(name: &str) -> bool {
    let Some((stamp, sequence)) = name.strip_suffix(".mp4").and_then(|s| s.split_once('-')) else {
        return false;
    };
    stamp.len() >= 16
        && sequence.len() >= 8
        && stamp
            .bytes()
            .chain(sequence.bytes())
            .all(|c| c.is_ascii_digit())
}

async fn probe(path: &Path) -> Result<(String, i64), Failure> {
    let output = tokio::time::timeout(
        Duration::from_secs(10),
        tokio::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-protocol_whitelist",
                "file",
                "-f",
                "mov",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=codec_name,duration",
                "-of",
                "csv=p=0",
            ])
            .arg(path)
            .kill_on_drop(true)
            .output(),
    )
    .await??;
    if !output.status.success() {
        return Err("unreadable MP4".into());
    }
    let row = std::str::from_utf8(&output.stdout)?.trim();
    let (codec, seconds) = row.split_once(',').ok_or("missing duration")?;
    let duration = (seconds.parse::<f64>()? * 1000.).round() as i64;
    if !(1..=86400000).contains(&duration) {
        return Err("invalid recording duration".into());
    }
    Ok((
        match codec {
            "h264" => "h264",
            "hevc" => "h265",
            _ => return Err("unsupported codec".into()),
        }
        .into(),
        duration,
    ))
}

async fn recover(db: &SqlitePool, root: &Path, c: &Camera) -> Result<(), Failure> {
    super::quarantine(db, &c.id).await?;
    let dir = root.join(&c.id);
    let mut known: HashSet<String> = sqlx::query_scalar::<_, String>(
        "SELECT path FROM recordings WHERE camera_id=? AND status='complete'",
    )
    .bind(&c.id)
    .fetch_all(db)
    .await?
    .into_iter()
    .collect();
    let mut files = fs::read_dir(&dir).await?;
    while let Some(file) = files.next_entry().await? {
        let name = file.file_name().to_string_lossy().into_owned();
        if !file.file_type().await?.is_file() {
            continue;
        }
        let base = name.strip_suffix(".part").unwrap_or(&name);
        if !managed(base) {
            continue;
        }
        let path = format!("{}/{}/{}", root.display(), c.id, name);
        if known.remove(&path) {
            continue;
        }
        let meta = file.metadata().await?;
        let size = i64::try_from(meta.len())?;
        let end = i64::try_from(meta.modified()?.duration_since(UNIX_EPOCH)?.as_millis())?;
        if name.ends_with(".part") {
            sqlx::query("INSERT OR IGNORE INTO recordings(camera_id,start_utc_ms,codec,path,size_bytes,status,locked) VALUES(?,?,?,?,?,'quarantined',1)").bind(&c.id).bind(end).bind(c.codec()).bind(path).bind(size).execute(db).await?;
            continue;
        }
        let (codec, duration) = match probe(&file.path()).await {
            Ok(result) => result,
            Err(error) => {
                warn!(%path,%error,"unindexed file retained, check ffprobe");
                continue;
            }
        };
        // A power failure may have occurred between the rename and the SQLite update.
        let fixed=sqlx::query("UPDATE recordings SET path=?,end_utc_ms=start_utc_ms+?,size_bytes=?,status='complete',locked=1,codec=? WHERE path=? AND camera_id=? AND status='quarantined'")
 .bind(&path).bind(duration).bind(size).bind(&codec).bind(format!("{path}.part")).bind(&c.id).execute(db).await?;
        if fixed.rows_affected() == 0 {
            sqlx::query("INSERT INTO recordings(camera_id,start_utc_ms,end_utc_ms,codec,path,size_bytes,status,locked)
                   VALUES(?,?,?,?,?,?,'complete',1)
                   ON CONFLICT(path) DO UPDATE SET status='complete', locked=1, size_bytes=excluded.size_bytes,
                       end_utc_ms=recordings.start_utc_ms+?, codec=excluded.codec
                   WHERE recordings.status='quarantined' AND recordings.camera_id=excluded.camera_id")
                .bind(&c.id).bind(end-duration).bind(end).bind(codec).bind(&path).bind(size).bind(duration).execute(db).await?;
        }
        info!(%path,"recovered protected recording");
    }
    for missing in known {
        sqlx::query(
            "UPDATE recordings SET status='quarantined' WHERE path=? AND status='complete'",
        )
        .bind(&missing)
        .execute(db)
        .await?;
        warn!(path=%missing,"missing recording");
    }
    Ok(())
}

async fn sweep(db: &SqlitePool, root: &Path, p: &Policy) -> Result<(), Failure> {
    let dir = root.to_owned();
    let available = tokio::task::spawn_blocking(move || fs2::available_space(dir)).await??;
    if available < p.low_space_bytes {
        warn!(available, "low disk space")
    }
    if p.retention_days.is_none() && p.quota_bytes.is_none() {
        return Ok(());
    }
    let cutoff = p
        .retention_days
        .map(|days| i64::from(days) * 86400000)
        .map(|age| now().map(|t| t - age))
        .transpose()?
        .unwrap_or(i64::MIN);
    let mut total: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(size_bytes),0) FROM recordings WHERE status='complete'",
    )
    .fetch_one(db)
    .await?;
    let quota = p.quota_bytes.unwrap_or(i64::MAX);
    let rows:Vec<(i64,String,String,i64,i64)>=sqlx::query_as("SELECT id,camera_id,path,size_bytes,end_utc_ms FROM recordings WHERE status='complete' AND locked=0 AND NOT EXISTS(SELECT 1 FROM recording_events WHERE recording_id=recordings.id) ORDER BY end_utc_ms,id LIMIT 256").fetch_all(db).await?;
    // Always keep enough recent material for the longest configured pre-alarm window.
    let guard_start = now()? - p.guard_ms;
    for (id, camera, path, size, end) in rows {
        if p.guard_ms > 0 && end >= guard_start {
            break;
        }
        if total <= quota && end >= cutoff {
            break;
        }
        let file = Path::new(&path);
        if camera.is_empty()
            || !camera
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            || file.parent() != Some(root.join(&camera).as_path())
            || !file
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(managed)
        {
            continue;
        }
        if !fs::symlink_metadata(root.join(&camera))
            .await
            .is_ok_and(|m| m.is_dir())
        {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(file).await else {
            continue;
        };
        if !meta.is_file() || i64::try_from(meta.len())? != size {
            continue;
        }
        // Hold SQLite's write lock through unlink so a concurrent lock cannot be lost.
        let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
        let deleted=sqlx::query("DELETE FROM recordings WHERE id=? AND path=? AND status='complete' AND locked=0 AND NOT EXISTS(SELECT 1 FROM recording_events WHERE recording_id=?)").bind(id).bind(&path).bind(id).execute(&mut *tx).await?;
        if deleted.rows_affected() == 1 {
            if let Err(error) = fs::remove_file(file).await {
                tx.rollback().await?;
                warn!(%error,%path,"retention skipped");
                continue;
            }
            total -= size;
            info!(%path,size,"expired recording removed");
        }
        tx.commit().await?;
    }
    if total > quota {
        warn!(total, quota, "recording quota still exceeded")
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn oldest_first_and_protected_files() -> Result<(), Failure> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let db = crate::storage::open(root.join("index.db").to_str().ok_or("path")?).await?;
        fs::create_dir(root.join("a")).await?;
        let mut paths = vec![];
        for i in 0..6 {
            let path = root
                .join("a")
                .join(format!("1798724374718014128-{i:08}.mp4"));
            fs::write(&path, b"1234").await?;
            let status = match i {
                0 => "writing",
                1 => "quarantined",
                _ => "complete",
            };
            sqlx::query("INSERT INTO recordings(camera_id,start_utc_ms,end_utc_ms,codec,path,size_bytes,status,locked) VALUES('a',0,?,'h264',?,4,?,?)").bind(i).bind(path.to_str().ok_or("path")?).bind(status).bind(i==2).execute(&db).await?;
            paths.push(path);
        }
        sqlx::query("INSERT INTO recording_events VALUES(4,'alarm')")
            .execute(&db)
            .await?;
        sweep(&db, root, &Policy::default()).await?;
        assert!(paths.iter().all(|p| p.exists()));
        sweep(
            &db,
            root,
            &Policy {
                quota_bytes: Some(12),
                ..Default::default()
            },
        )
        .await?;
        assert!(!paths[4].exists() && paths[5].exists());
        sweep(
            &db,
            root,
            &Policy {
                retention_days: Some(1),
                ..Default::default()
            },
        )
        .await?;
        assert!(!paths[5].exists());
        assert!(paths[..4].iter().all(|p| p.exists()));
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM recordings")
            .fetch_one(&db)
            .await?;
        assert_eq!(count, 4);
        db.close().await;
        Ok(())
    }
}
