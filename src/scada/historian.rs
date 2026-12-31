use super::{
    Batch,
    alarm::{NAMES, State},
    utc,
};
use crate::Failure;
use serde_json::Value;
use sqlx::SqlitePool;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use tokio::{sync::mpsc, task::JoinHandle};

#[derive(Default, Clone)]
struct Memory {
    alarms: [State; 5],
    last: Option<(Instant, Option<Value>)>,
}
type Key = (String, String);
type Cache = HashMap<Key, Memory>;

fn changed(previous: &Option<Value>, value: &Option<Value>, deadband: f64) -> bool {
    match (
        previous.as_ref().and_then(Value::as_f64),
        value.as_ref().and_then(Value::as_f64),
    ) {
        (Some(a), Some(b)) => a != b && (a - b).abs() >= deadband,
        _ => previous != value,
    }
}

pub async fn start(
    db: SqlitePool,
    days: Option<u32>,
    mut queue: mpsc::Receiver<Batch>,
) -> Result<JoinHandle<()>, Failure> {
    let mut cache = Cache::new();
    let open: Vec<(String, String, String)> =
        sqlx::query_as("SELECT device,tag,level FROM alarms WHERE cleared_ms IS NULL")
            .fetch_all(&db)
            .await?;
    for (device, tag, level) in open {
        if let Some(i) = NAMES.iter().position(|name| *name == level) {
            cache.entry((device, tag)).or_default().alarms[i].active = true
        }
    }
    sqlx::query("UPDATE tag_current SET quality='Stale',value_json=NULL WHERE quality='Good'")
        .execute(&db)
        .await?;
    Ok(tokio::spawn(async move {
        let mut next_cleanup = Instant::now();
        while let Some(batch) = queue.recv().await {
            if let Err(error) = store(&db, &batch, &mut cache).await {
                tracing::error!(%error,device=%batch.device,"history batch not committed");
            }
            if let Some(days) = days
                && Instant::now() >= next_cleanup
            {
                if let Err(error) = expire(&db, days).await {
                    tracing::error!(%error,"history retention failed")
                }
                next_cleanup = Instant::now() + Duration::from_secs(60);
            }
        }
    }))
}

async fn expire(db: &SqlitePool, days: u32) -> Result<(), Failure> {
    let cutoff = utc()? - i64::from(days) * 86_400_000;
    sqlx::query("DELETE FROM tag_history WHERE id IN (SELECT id FROM tag_history WHERE utc_ms<? ORDER BY utc_ms LIMIT 10000)").bind(cutoff).execute(db).await?;
    Ok(())
}

async fn store(db: &SqlitePool, b: &Batch, cache: &mut Cache) -> Result<(), Failure> {
    let mut tx = db.begin().await?;
    let mut staged = Vec::with_capacity(b.samples.len());
    for (tag, value) in &b.samples {
        let key = (b.device.clone(), tag.id.clone());
        let mut state = cache.get(&key).cloned().unwrap_or_default();
        let json = value.as_ref().map(Value::to_string);
        let quality = if value.is_some() { "Good" } else { "Bad" };
        sqlx::query("INSERT INTO tag_current(device,tag,utc_ms,value_json,quality,stale_at) VALUES(?,?,?,?,?,?)
 ON CONFLICT(device,tag) DO UPDATE SET utc_ms=excluded.utc_ms,value_json=excluded.value_json,quality=excluded.quality,stale_at=excluded.stale_at")
 .bind(&b.device).bind(&tag.id).bind(b.at).bind(&json).bind(quality).bind(b.at+b.stale_ms).execute(&mut *tx).await?;
        let save = state.last.as_ref().is_none_or(|(time, prev)| {
            changed(prev, value, tag.deadband)
                || b.instant.saturating_duration_since(*time)
                    >= Duration::from_millis(tag.history_ms.unwrap_or(60000))
        });
        if save {
            sqlx::query(
                "INSERT INTO tag_history(device,tag,utc_ms,value_json,quality) VALUES(?,?,?,?,?)",
            )
            .bind(&b.device)
            .bind(&tag.id)
            .bind(b.at)
            .bind(&json)
            .bind(quality)
            .execute(&mut *tx)
            .await?;
            state.last = Some((b.instant, value.clone()));
        }
        for (i, alarm) in state.alarms.iter_mut().enumerate() {
            if !tag.alarm.evaluate(i, alarm, value.as_ref(), b.instant) {
                continue;
            }
            if alarm.active {
                let (from, to) = tag.alarm.window(b.at);
                sqlx::query(
                    "INSERT INTO alarms(device,tag,level,raised_ms,raised_value,camera_id,video_from_ms,video_to_ms) VALUES(?,?,?,?,?,?,?,?)",
                )
                .bind(&b.device)
                .bind(&tag.id)
                .bind(NAMES[i])
                .bind(b.at)
                .bind(&json)
                .bind(&tag.alarm.camera_id).bind(from).bind(to)
                .execute(&mut *tx)
                .await?;
            } else {
                sqlx::query("UPDATE alarms SET cleared_ms=? WHERE device=? AND tag=? AND level=? AND cleared_ms IS NULL")
 .bind(b.at).bind(&b.device).bind(&tag.id).bind(NAMES[i]).execute(&mut *tx).await?;
            }
        }
        staged.push((key, state));
    }
    tx.commit().await?;
    cache.extend(staged);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    #[tokio::test]
    async fn period_deadband_quality_and_retention() -> Result<(), Failure> {
        let tmp = tempfile::tempdir()?;
        let db = crate::storage::open(tmp.path().join("test.db").to_str().ok_or("path")?).await?;
        let mut memory = Cache::new();
        let t = Arc::new(toml::from_str(
            "id='temp'\nunit=1\ntable='holding'\naddress=0\nkind='u16'\ndeadband=2.0\nhistory_ms=1000",
        )?);
        let instant = Instant::now();
        for (ms, v) in [
            (0, Some(10)),
            (100, Some(11)),
            (200, Some(12)),
            (1200, Some(12)),
            (1300, None),
            (1400, None),
            (1500, Some(12)),
        ] {
            let batch = Batch {
                device: "test".into(),
                at: ms,
                instant: instant + Duration::from_millis(ms as u64),
                stale_ms: 5000,
                samples: vec![(Arc::clone(&t), v.map(Value::from))],
            };
            store(&db, &batch, &mut memory).await?;
        }
        let saved: Vec<i64> = sqlx::query_scalar("SELECT utc_ms FROM tag_history ORDER BY id")
            .fetch_all(&db)
            .await?;
        assert_eq!(saved, [0, 200, 1200, 1300, 1500]);
        expire(&db, 1).await?;
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM tag_history")
            .fetch_one(&db)
            .await?;
        assert_eq!(count, 0);
        db.close().await;
        Ok(())
    }
}
