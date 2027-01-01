mod alarm;
mod driver;
mod historian;
mod tag;
pub mod web;
use crate::Failure;
use serde::Deserialize;
use sqlx::SqlitePool;
use std::{
    collections::HashSet,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tag::{Table, Tag};
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
    time::timeout,
};
use tokio_modbus::client::Context;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    devices: Vec<Device>,
    retention_days: Option<u32>,
}
#[derive(Default, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Parity {
    #[default]
    None,
    Even,
    Odd,
}
impl From<Parity> for tokio_serial::Parity {
    fn from(p: Parity) -> Self {
        match p {
            Parity::None => Self::None,
            Parity::Even => Self::Even,
            Parity::Odd => Self::Odd,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Device {
    id: String,
    name: Option<String>,
    #[serde(default = "one")]
    unit: u8,
    tcp: Option<SocketAddr>,
    serial: Option<String>,
    #[serde(default = "baud")]
    baud: u32,
    #[serde(default)]
    parity: Parity,
    #[serde(default = "one")]
    stop_bits: u8,
    #[serde(default = "second")]
    period_ms: u64,
    #[serde(default = "second")]
    timeout_ms: u64,
    #[serde(default)]
    max_gap: u16,
    #[serde(default = "registers")]
    max_registers: u16,
    #[serde(default = "bits")]
    max_bits: u16,
    tags: Vec<Tag>,
}
fn one() -> u8 {
    1
}
fn second() -> u64 {
    1000
}
fn baud() -> u32 {
    9600
}
fn registers() -> u16 {
    125
}
fn bits() -> u16 {
    2000
}
fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 100 && !name.chars().any(char::is_control)
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}
fn utc() -> Result<i64, Failure> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}
impl Device {
    fn max(&self, t: Table) -> u16 {
        if t.bits() {
            self.max_bits
        } else {
            self.max_registers
        }
    }
}
impl Config {
    pub(crate) fn highest_ids(&self) -> [(&'static str, i64); 2] {
        let plc = self
            .devices
            .iter()
            .filter_map(|d| d.id.parse::<i64>().ok())
            .max()
            .unwrap_or(0);
        let tag = self
            .devices
            .iter()
            .flat_map(|d| &d.tags)
            .filter_map(|t| t.id.parse::<i64>().ok())
            .max()
            .unwrap_or(0);
        [("plc", plc), ("tag", tag)]
    }
    pub fn video_links(&self) -> impl Iterator<Item = (&str, i64)> {
        self.devices.iter().flat_map(|d| &d.tags).flat_map(|t| {
            std::iter::once((&t.alarm.camera_id, t.alarm.window(0)))
                .chain(t.events.iter().map(|e| (&e.camera_id, e.window(0))))
                .filter_map(|(camera, window)| Some((camera.as_deref()?, -window.0.unwrap_or(0))))
        })
    }
    pub fn check(&self) -> Result<(), Failure> {
        if self
            .retention_days
            .is_some_and(|d| !(1..=36500).contains(&d))
        {
            return Err("invalid SCADA retention".into());
        }
        let mut ids = HashSet::new();
        let mut serial = HashSet::new();
        for d in &self.devices {
            if !valid_id(&d.id)
                || d.name.as_ref().is_some_and(|name| !valid_name(name))
                || d.unit == 0
                || (d.serial.is_some() && d.unit > 247)
                || !ids.insert(&d.id)
                || d.tcp.is_some() == d.serial.is_some()
                || d.tcp.is_some_and(|a| {
                    a.port() == 0 || a.ip().is_unspecified() || a.ip().is_multicast()
                })
                || d.serial
                    .as_ref()
                    .is_some_and(|s| s.trim().is_empty() || !serial.insert(s))
                || d.baud == 0
                || !(1..=2).contains(&d.stop_bits)
                || !(20..=86400000).contains(&d.period_ms)
                || !(10..=60000).contains(&d.timeout_ms)
                || !(1..=125).contains(&d.max_registers)
                || !(1..=2000).contains(&d.max_bits)
            {
                return Err(format!("invalid Modbus channel {}", d.id).into());
            }
            let mut tags = HashSet::new();
            for t in &d.tags {
                if !tags.insert(&t.id) {
                    return Err("duplicate Tag ID in device".into());
                }
                t.check(d.max(t.table))?;
            }
        }
        Ok(())
    }
}

struct Batch {
    device: String,
    at: i64,
    instant: Instant,
    stale_ms: i64,
    samples: Vec<(Arc<Tag>, Option<serde_json::Value>)>,
}
pub struct Service {
    stop: watch::Sender<bool>,
    workers: Vec<JoinHandle<()>>,
    writer: JoinHandle<()>,
}
impl Service {
    pub async fn shutdown(self) -> Result<(), Failure> {
        let _ = self.stop.send(true);
        for task in self.workers {
            task.await?;
        }
        self.writer.await?;
        Ok(())
    }
}

pub async fn start(config: Config, db: SqlitePool) -> Result<Service, Failure> {
    config.check()?;
    // Drop only obsolete live samples when a saved configuration takes effect.
    let configured: HashSet<_> = config
        .devices
        .iter()
        .flat_map(|d| d.tags.iter().map(|t| (&d.id, &t.id)))
        .collect();
    let mut tx = db.begin().await?;
    let current: Vec<(String, String)> = sqlx::query_as("SELECT device,tag FROM tag_current")
        .fetch_all(&mut *tx)
        .await?;
    for (device, tag) in current {
        if !configured.contains(&(&device, &tag)) {
            sqlx::query("DELETE FROM tag_current WHERE device=? AND tag=?")
                .bind(device)
                .bind(tag)
                .execute(&mut *tx)
                .await?;
        }
    }
    // Nothing would ever end an event whose Tag or condition was removed.
    let open: Vec<(i64, String, String, String)> =
        sqlx::query_as("SELECT id,device,tag,level FROM alarms WHERE cleared_ms IS NULL")
            .fetch_all(&mut *tx)
            .await?;
    for (id, device, tag, level) in open {
        let known = config
            .devices
            .iter()
            .filter(|d| d.id == device)
            .flat_map(|d| &d.tags)
            .any(|t| {
                t.id == tag
                    && (t.alarm.configured(&level) || t.events.iter().any(|e| e.name == level))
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
    let (stop, rx) = watch::channel(false);
    let (tx, queue) = mpsc::channel(128);
    let writer = historian::start(db, config.retention_days, queue).await?;
    let mut workers = Vec::new();
    for device in config
        .devices
        .into_iter()
        .filter(|device| !device.tags.is_empty())
    {
        let mut signal = rx.clone();
        let output = tx.clone();
        workers.push(tokio::spawn(async move {
            tokio::select! {
                _ = signal.changed() => {},
                result = poll(device,output) => {
                    if let Err(error)=result{tracing::error!(%error,"poller stopped")}
                }
            }
        }));
    }
    Ok(Service {
        stop,
        workers,
        writer,
    })
}

async fn poll(mut d: Device, tx: mpsc::Sender<Batch>) -> Result<(), Failure> {
    let blocks = driver::plan(&mut d);
    let mut due = vec![Instant::now(); blocks.len()];
    let mut connection = None;
    let mut failing = vec![false; blocks.len()];
    loop {
        let Some((idx, &next)) = due.iter().enumerate().min_by_key(|(_, time)| *time) else {
            return Ok(());
        };
        tokio::time::sleep_until(next.into()).await;
        let b = &blocks[idx];
        let started = Instant::now();
        let result = read_block(&d, b, &mut connection).await;
        let bad = result.iter().any(Option::is_none);
        if bad != failing[idx] {
            if bad {
                tracing::warn!(device=%d.id,unit=b.unit,start=b.start,"Modbus data unavailable")
            } else {
                tracing::info!(device=%d.id,unit=b.unit,start=b.start,"Modbus data restored")
            }
            failing[idx] = bad;
        }
        let batch = Batch {
            device: d.id.clone(),
            at: utc()?,
            instant: Instant::now(),
            stale_ms: (b.period.as_millis() * 3 + u128::from(d.timeout_ms)) as i64,
            samples: b.tags.iter().cloned().zip(result).collect(),
        };
        tx.send(batch).await.map_err(|_| "historian unavailable")?;
        due[idx] = (started + b.period).max(Instant::now());
    }
}

async fn request(
    d: &Device,
    b: &driver::Block,
    ctx: &mut Option<Context>,
    start: u16,
    len: u16,
) -> Result<Option<Vec<u16>>, Failure> {
    if d.serial.is_some() {
        // Leave at least 3.5 character times between RTU frames.
        let gap = if d.baud > 19200 {
            1750
        } else {
            42_000_000_u64.div_ceil(u64::from(d.baud))
        };
        tokio::time::sleep(Duration::from_micros(gap)).await;
    }
    let result = timeout(Duration::from_millis(d.timeout_ms), async {
        if ctx.is_none() {
            *ctx = Some(driver::connect(d).await?)
        }
        driver::read(
            ctx.as_mut().ok_or("connection unavailable")?,
            b.unit,
            b.table,
            start,
            len,
        )
        .await
    })
    .await;
    match result {
        Ok(Ok(data)) => Ok(data),
        other => {
            *ctx = None;
            other?
        }
    }
}

async fn read_block(
    d: &Device,
    b: &driver::Block,
    ctx: &mut Option<Context>,
) -> Vec<Option<serde_json::Value>> {
    let mut values = vec![None; b.tags.len()];
    match request(d, b, ctx, b.start, b.len).await {
        Ok(Some(data)) => {
            for (value, t) in values.iter_mut().zip(&b.tags) {
                let pos = usize::from(t.address - b.start);
                *value = data
                    .get(pos..pos + usize::from(t.width()))
                    .and_then(|slice| t.decode(slice));
            }
        }
        // Diagnose small rejected batches only. Never retry a timed-out transaction.
        Ok(None) if (2..=8).contains(&b.tags.len()) => {
            for (value, t) in values.iter_mut().zip(&b.tags) {
                match request(d, b, ctx, t.address, t.width()).await {
                    Ok(Some(data)) => *value = t.decode(&data),
                    Ok(None) => {}
                    Err(_) => break,
                }
            }
        }
        _ => {}
    }
    values
}

#[cfg(test)]
mod tests;
