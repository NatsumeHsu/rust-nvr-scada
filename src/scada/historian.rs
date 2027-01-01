use super::{
    Batch, Message,
    alarm::{NAMES, Rule, RuleState, State, When},
    tag::Tag,
    utc,
    variable::Board,
};
use crate::Failure;
use serde_json::Value;
use sqlx::SqlitePool;
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{sync::mpsc, task::JoinHandle};

#[derive(Default, Clone)]
struct Memory {
    /// The settings that the states below belong to.
    tag: Option<Arc<Tag>>,
    alarms: [State; 5],
    rules: Vec<RuleState>,
    /// Events still open from before a restart.
    open: Vec<String>,
    last: Option<(Instant, Option<Value>)>,
}
impl Memory {
    /// Goes on with the settings of this Tag. What was seen so far stays with
    /// the conditions that stay, so that no event gets lost or comes twice.
    fn follow(&mut self, tag: &Arc<Tag>) {
        if self.tag.as_ref().is_some_and(|t| Arc::ptr_eq(t, tag)) {
            return;
        }
        let old = self.tag.replace(tag.clone());
        if old.as_ref().is_none_or(|t| t.alarm != tag.alarm) {
            for (name, state) in NAMES.iter().zip(&mut self.alarms) {
                *state = State::resumed(state.active && tag.alarm.configured(name));
            }
        }
        let rules = old.iter().flat_map(|t| &t.events);
        let mut before: HashMap<&str, (&Rule, RuleState)> = rules
            .zip(std::mem::take(&mut self.rules))
            .map(|(rule, state)| (rule.name.as_str(), (rule, state)))
            .collect();
        let open = std::mem::take(&mut self.open);
        self.rules = tag
            .events
            .iter()
            .map(|rule| match before.remove(rule.name.as_str()) {
                Some((same, state)) if same == rule => state,
                Some((_, state)) => RuleState::resumed(state.state.active),
                None => RuleState::resumed(open.contains(&rule.name)),
            })
            .collect();
    }
}
struct Transition<'a> {
    level: &'a str,
    raised: bool,
    momentary: bool,
    record: bool,
    camera: Option<&'a str>,
    window: (Option<i64>, Option<i64>),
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

/// Ends every open event whose Tag or condition is gone, because nothing else ever
/// would, and drops the current values of such Tags. Without a device, all count.
pub async fn tidy(
    db: &SqlitePool,
    device: Option<&str>,
    configured: &HashMap<(&str, &str), &Tag>,
) -> Result<(), Failure> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let current: Vec<(String, String)> =
        sqlx::query_as("SELECT device,tag FROM tag_current WHERE ?1 IS NULL OR device=?1")
            .bind(device)
            .fetch_all(&mut *tx)
            .await?;
    for (device, tag) in current {
        if !configured.contains_key(&(device.as_str(), tag.as_str())) {
            sqlx::query("DELETE FROM tag_current WHERE device=? AND tag=?")
                .bind(device)
                .bind(tag)
                .execute(&mut *tx)
                .await?;
        }
    }
    let open: Vec<(i64, String, String, String)> = sqlx::query_as(
        "SELECT id,device,tag,level FROM alarms WHERE cleared_ms IS NULL AND (?1 IS NULL OR device=?1)",
    )
    .bind(device)
    .fetch_all(&mut *tx)
    .await?;
    for (id, device, tag, level) in open {
        let known = configured
            .get(&(device.as_str(), tag.as_str()))
            .is_some_and(|t| {
                t.alarm.configured(&level) || t.events.iter().any(|e| e.name == level)
            });
        if !known {
            sqlx::query("UPDATE alarms SET cleared_ms=? WHERE id=?")
                .bind(utc()?)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            tracing::info!(id, "closed event without a configured condition");
        }
    }
    tx.commit().await?;
    Ok(())
}

/// The points of a PLC have changed, or some of them are gone.
async fn settle(db: &SqlitePool, cache: &mut Cache, device: String, tags: &[Arc<Tag>]) {
    let mut kept = Cache::new();
    for tag in tags {
        let key = (device.clone(), tag.id.clone());
        let mut memory = cache.remove(&key).unwrap_or_default();
        memory.follow(tag);
        kept.insert(key, memory);
    }
    cache.retain(|key, _| key.0 != device);
    cache.extend(kept);
    let configured = tags
        .iter()
        .map(|t| ((device.as_str(), t.id.as_str()), t.as_ref()))
        .collect();
    // What still fails here waits for the next change or start.
    for _ in 0..3 {
        match tidy(db, Some(&device), &configured).await {
            Ok(()) => break,
            Err(error) => tracing::error!(%error, %device, "events of former points still open"),
        }
    }
}

pub async fn start(
    db: SqlitePool,
    mut queue: mpsc::Receiver<Message>,
    board: Board,
) -> Result<JoinHandle<()>, Failure> {
    let mut cache = Cache::new();
    let open: Vec<(String, String, String)> =
        sqlx::query_as("SELECT device,tag,level FROM alarms WHERE cleared_ms IS NULL")
            .fetch_all(&db)
            .await?;
    for (device, tag, level) in open {
        if let Some(i) = NAMES.iter().position(|name| *name == level) {
            cache.entry((device, tag)).or_default().alarms[i].active = true
        } else {
            cache.entry((device, tag)).or_default().open.push(level)
        }
    }
    sqlx::query("UPDATE tag_current SET quality='Stale',value_json=NULL WHERE quality='Good'")
        .execute(&db)
        .await?;
    Ok(tokio::spawn(async move {
        let mut days = None;
        let mut next_cleanup = Instant::now();
        while let Some(message) = queue.recv().await {
            match message {
                Message::Batch(batch) => {
                    if let Err(error) = store(&db, &batch, &mut cache, &board).await {
                        tracing::error!(%error,device=%batch.device,"history batch not committed");
                    }
                }
                Message::Points(device, tags) => settle(&db, &mut cache, device, &tags).await,
                Message::Retention(wanted) => {
                    days = wanted;
                    next_cleanup = Instant::now();
                }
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

async fn store(
    db: &SqlitePool,
    b: &Batch,
    cache: &mut Cache,
    board: &Board,
) -> Result<(), Failure> {
    let mut tx = db.begin().await?;
    let mut staged = Vec::with_capacity(b.samples.len());
    for (tag, value) in &b.samples {
        let key = (b.device.clone(), tag.id.clone());
        let mut state = cache.get(&key).cloned().unwrap_or_default();
        state.follow(tag);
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
        let mut changes = Vec::new();
        for (i, alarm) in state.alarms.iter_mut().enumerate() {
            if tag.alarm.evaluate(i, alarm, value.as_ref(), b.instant) {
                changes.push(Transition {
                    level: NAMES[i],
                    raised: alarm.active,
                    momentary: false,
                    record: false,
                    camera: tag.alarm.camera_id.as_deref(),
                    window: tag.alarm.window(b.at),
                });
            }
        }
        for (rule, s) in tag.events.iter().zip(&mut state.rules) {
            if rule.evaluate(s, value.as_ref(), board, b.instant) {
                let momentary = rule.when == When::Change;
                changes.push(Transition {
                    level: &rule.name,
                    raised: momentary || s.state.active,
                    momentary,
                    record: rule.record,
                    camera: rule.camera_id.as_deref(),
                    window: rule.window(b.at),
                });
            }
        }
        for change in changes {
            if change.raised {
                sqlx::query(
                    "INSERT INTO alarms(device,tag,level,raised_ms,raised_value,cleared_ms,record,camera_id,video_from_ms,video_to_ms) VALUES(?,?,?,?,?,?,?,?,?,?)",
                )
                .bind(&b.device)
                .bind(&tag.id)
                .bind(change.level)
                .bind(b.at)
                .bind(json.as_deref().unwrap_or("null"))
                .bind(change.momentary.then_some(b.at))
                .bind(change.record)
                .bind(change.camera)
                .bind(change.window.0)
                .bind(change.window.1)
                .execute(&mut *tx)
                .await?;
            } else {
                sqlx::query("UPDATE alarms SET cleared_ms=? WHERE device=? AND tag=? AND level=? AND cleared_ms IS NULL")
                    .bind(b.at)
                    .bind(&b.device)
                    .bind(&tag.id)
                    .bind(change.level)
                    .execute(&mut *tx)
                    .await?;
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
    #[tokio::test]
    async fn period_deadband_quality_and_retention() -> Result<(), Failure> {
        let tmp = tempfile::tempdir()?;
        let db = crate::storage::open(tmp.path().join("test.db").to_str().ok_or("path")?).await?;
        let mut memory = Cache::new();
        let t = Arc::new(toml::from_str(
            "id='temp'\ntable='holding'\naddress=0\nkind='u16'\ndeadband=2.0\nhistory_ms=1000",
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
            store(&db, &batch, &mut memory, &Board::default()).await?;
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

    #[tokio::test]
    async fn a_rule_remembers_what_it_saw_before_other_settings() -> Result<(), Failure> {
        let tmp = tempfile::tempdir()?;
        let db = crate::storage::open(tmp.path().join("test.db").to_str().ok_or("path")?).await?;
        let tag = |more: &str| -> Result<Arc<Tag>, Failure> {
            let rules = format!("{{name='on',when='rise'}},{{name='off',when='fall'}}{more}");
            Ok(Arc::new(toml::from_str(&format!(
                "id='pump'\ntable='coil'\naddress=0\nkind='bool'\nevents=[{rules}]"
            ))?))
        };
        let mut cache = Cache::new();
        let board = Board::default();
        for (at, tag, value) in [
            (1, tag("")?, false),
            // Switched on just while somebody added a rule, and off while it was changed.
            (2, tag(",{name='lost',when='bad'}")?, true),
            (3, tag(",{name='lost',when='bad',delay_ms=5}")?, false),
        ] {
            settle(&db, &mut cache, "plc".into(), std::slice::from_ref(&tag)).await;
            let batch = Batch {
                device: "plc".into(),
                at,
                instant: Instant::now(),
                stale_ms: 5000,
                samples: vec![(tag, Some(Value::Bool(value)))],
            };
            store(&db, &batch, &mut cache, &board).await?;
        }
        let found: Vec<(String, i64, Option<i64>)> =
            sqlx::query_as("SELECT level,raised_ms,cleared_ms FROM alarms ORDER BY id")
                .fetch_all(&db)
                .await?;
        assert_eq!(found, [("on".into(), 2, Some(3)), ("off".into(), 3, None)]);
        settle(&db, &mut cache, "plc".into(), &[]).await;
        assert!(cache.is_empty());
        let open: i64 = sqlx::query_scalar(
            "SELECT (SELECT count(*) FROM alarms WHERE cleared_ms IS NULL)+(SELECT count(*) FROM tag_current)",
        )
        .fetch_one(&db)
        .await?;
        assert_eq!(open, 0);
        db.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn events_survive_a_restart_and_end_with_their_condition() -> Result<(), Failure> {
        let tmp = tempfile::tempdir()?;
        let db = crate::storage::open(tmp.path().join("test.db").to_str().ok_or("path")?).await?;
        let config = |events: &str| -> Result<crate::scada::Config, Failure> {
            Ok(toml::from_str(&format!(
                "[[devices]]\nid='plc'\ntcp='127.0.0.1:1'\nperiod_ms=60000\ntimeout_ms=100\n[[devices.tags]]\nid='door'\ntable='coil'\naddress=0\nkind='bool'\nevents=[{events}]"
            ))?)
        };
        let lost = "{name='lost',when='bad'}";
        let opened = "{name='opened',when='change',record=true}";
        type Row = (String, Option<i64>, bool, String);
        let rows = "SELECT level,cleared_ms,record,raised_value FROM alarms ORDER BY id";
        // Nothing listens on this port, so the event stays open across restarts.
        for _ in 0..2 {
            let service =
                crate::scada::start(config(&format!("{lost},{opened}"))?, db.clone()).await?;
            for _ in 0..50 {
                tokio::time::sleep(Duration::from_millis(50)).await;
                let n: i64 = sqlx::query_scalar("SELECT count(*) FROM tag_history")
                    .fetch_one(&db)
                    .await?;
                if n > 0 {
                    break;
                }
            }
            service.shutdown().await?;
            sqlx::query("DELETE FROM tag_history").execute(&db).await?;
            let found: Vec<Row> = sqlx::query_as(rows).fetch_all(&db).await?;
            assert_eq!(found, [("lost".into(), None, false, "null".into())]);
        }
        let tag: Arc<crate::scada::tag::Tag> = Arc::new(toml::from_str(&format!(
            "id='door'\ntable='coil'\naddress=0\nkind='bool'\nevents=[{lost},{opened}]"
        ))?);
        let mut cache = Cache::new();
        cache.entry(("plc".into(), "door".into())).or_default().open = vec!["lost".into()];
        for (at, value) in [(1, false), (2, true)] {
            let batch = Batch {
                device: "plc".into(),
                at,
                instant: Instant::now(),
                stale_ms: 5000,
                samples: vec![(tag.clone(), Some(Value::Bool(value)))],
            };
            store(&db, &batch, &mut cache, &Board::default()).await?;
        }
        let found: Vec<Row> = sqlx::query_as(rows).fetch_all(&db).await?;
        assert_eq!(found[0].1, Some(1));
        assert_eq!(found[1], ("opened".into(), Some(2), true, "true".into()));
        // An event without a configured condition must not stay open for ever.
        sqlx::query("UPDATE alarms SET cleared_ms=NULL WHERE level='lost'")
            .execute(&db)
            .await?;
        crate::scada::start(config(opened)?, db.clone())
            .await?
            .shutdown()
            .await?;
        let open: i64 = sqlx::query_scalar("SELECT count(*) FROM alarms WHERE cleared_ms IS NULL")
            .fetch_one(&db)
            .await?;
        assert_eq!(open, 0);
        db.close().await;
        Ok(())
    }
}
