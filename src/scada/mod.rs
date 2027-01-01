mod alarm;
mod driver;
mod formula;
mod historian;
mod tag;
mod template;
mod variable;
pub mod web;
use crate::Failure;
use serde::Deserialize;
use sqlx::SqlitePool;
use std::{
    collections::{HashMap, HashSet},
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tag::{Table, Tag};
use template::{Class, Template};
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
    time::timeout,
};
use tokio_modbus::client::Context;
pub use variable::Board;
use variable::{PARAMETER, Parameter, VARIABLE, Variable};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    devices: Vec<Device>,
    retention_days: Option<u32>,
    templates: Vec<Template>,
    variables: Vec<Variable>,
    parameters: Vec<Parameter>,
    /// The variables and parameters in the form of points, made by `prepare`.
    #[serde(skip)]
    internal: Vec<Device>,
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
/// Whether this is a point as `plc/tag`.
pub(crate) fn valid_point(id: &str) -> bool {
    id.split_once('/')
        .is_some_and(|(plc, tag)| valid_id(plc) && valid_id(tag))
}
fn utc() -> Result<i64, Failure> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}
impl Device {
    /// Holds points that the service makes itself, without any connection.
    fn internal(id: &str, name: &str, tags: Vec<Tag>) -> Self {
        Self {
            id: id.into(),
            name: Some(name.into()),
            unit: 1,
            tcp: None,
            serial: None,
            baud: baud(),
            parity: Parity::None,
            stop_bits: 1,
            period_ms: second(),
            timeout_ms: second(),
            max_gap: 0,
            max_registers: registers(),
            max_bits: bits(),
            tags,
        }
    }
    fn title(&self) -> &str {
        self.name.as_ref().unwrap_or(&self.id)
    }
    fn max(&self, t: Table) -> u16 {
        if t.bits() {
            self.max_bits
        } else {
            self.max_registers
        }
    }
}
impl Config {
    /// The PLCs, and the variables and parameters in the form of two more.
    fn all(&self) -> impl Iterator<Item = &Device> {
        self.devices.iter().chain(&self.internal)
    }

    /// Makes points of the variables and parameters, puts the events of the
    /// templates on their points, and checks everything.
    pub fn prepare(&mut self) -> Result<(), Failure> {
        let variables = self.variables.iter_mut().map(Variable::point).collect();
        let parameters = self.parameters.iter_mut().map(Parameter::point).collect();
        self.internal = vec![
            Device::internal(VARIABLE, "變數", variables),
            Device::internal(PARAMETER, "參數", parameters),
        ];
        let templates = std::mem::take(&mut self.templates);
        let (mut ids, mut names) = (HashSet::new(), HashSet::new());
        for template in &templates {
            template.check()?;
            if !ids.insert(&template.id) || !names.insert(&template.name) {
                return Err(format!("事件模板「{}」重複", template.name).into());
            }
        }
        for device in self.devices.iter_mut().chain(&mut self.internal) {
            let title = device.title().to_owned();
            for tag in &mut device.tags {
                for used in std::mem::take(&mut tag.templates) {
                    let template = templates
                        .iter()
                        .find(|t| t.id == used.id)
                        .ok_or_else(|| format!("找不到事件模板 {}", used.id))?;
                    template.apply(&used, &title, tag)?;
                }
            }
        }
        self.check()
    }

    /// Whether the points exist that formulas and events mention.
    fn check_references(&self) -> Result<(), Failure> {
        let known: HashMap<String, Class> = self
            .all()
            .flat_map(|d| {
                d.tags
                    .iter()
                    .map(|t| (format!("{}/{}", d.id, t.id), t.kind.into()))
            })
            .collect();
        for (v, formula) in variable::plan(&self.variables)? {
            let mut points = formula.points().into_iter();
            if let Some(id) =
                points.find(|id| known.get(*id).is_none_or(|class| *class == Class::String))
            {
                let owner = self.variables.iter().find(|x| x.id == v);
                let name = owner.map_or(v.as_str(), |x| x.name.as_str());
                return Err(
                    format!("變數「{name}」的公式使用的點位 {id} 不存在，或不是數值").into(),
                );
            }
        }
        for device in self.all() {
            for tag in &device.tags {
                let own = Class::from(tag.kind);
                for event in &tag.events {
                    let other = event.value.as_ref().and_then(alarm::reference);
                    if other.is_some_and(|id| known.get(id) != Some(&own)) {
                        return Err(format!(
                            "點位「{} / {}」的事件「{}」所比較的點位 {} 不存在，或類型不同",
                            device.title(),
                            tag.name.as_ref().unwrap_or(&tag.id),
                            event.name,
                            other.unwrap_or_default()
                        )
                        .into());
                    }
                }
            }
        }
        Ok(())
    }

    pub(crate) fn highest_ids(&self) -> [(&'static str, i64); 2] {
        let plc = self
            .devices
            .iter()
            .filter_map(|d| d.id.parse::<i64>().ok())
            .max()
            .unwrap_or(0);
        let tag = self
            .all()
            .flat_map(|d| &d.tags)
            .filter_map(|t| t.id.parse::<i64>().ok())
            .max()
            .unwrap_or(0);
        [("plc", plc), ("tag", tag)]
    }
    pub fn video_links(&self) -> impl Iterator<Item = (&str, i64)> {
        self.all().flat_map(|d| &d.tags).flat_map(|t| {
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
            if [VARIABLE, PARAMETER].contains(&d.id.as_str()) {
                return Err(format!("PLC ID 不可使用 {}", d.id).into());
            }
        }
        for d in self.all() {
            let mut tags = HashSet::new();
            for t in &d.tags {
                if !tags.insert(&t.id) {
                    return Err("duplicate Tag ID in device".into());
                }
                t.check(d.max(t.table))?;
            }
        }
        for p in &self.parameters {
            p.check()?;
        }
        self.check_references()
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
    board: Board,
}
impl Service {
    /// Takes new values for parameters while the service runs.
    pub fn board(&self) -> Board {
        self.board.clone()
    }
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
        .all()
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
            .all()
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
    let board = Board::default();
    for p in &config.parameters {
        let id = format!("{PARAMETER}/{}", p.id);
        board.put(id, Some(p.value.clone()), None);
    }
    let writer = historian::start(db, config.retention_days, queue, board.clone()).await?;
    let mut workers = Vec::new();
    let mut made: HashMap<String, Arc<Tag>> = HashMap::new();
    for device in config.internal {
        for tag in device.tags {
            made.insert(format!("{}/{}", device.id, tag.id), Arc::new(tag));
        }
    }
    if !made.is_empty() {
        let variables = variable::plan(&config.variables)?
            .into_iter()
            .filter_map(|(id, formula)| Some((made.remove(&format!("{VARIABLE}/{id}"))?, formula)))
            .collect();
        let parameters = config
            .parameters
            .iter()
            .filter_map(|p| made.remove(&format!("{PARAMETER}/{}", p.id)))
            .collect();
        let mut signal = rx.clone();
        let work = variable::run(variables, parameters, board.clone(), tx.clone());
        workers.push(tokio::spawn(async move {
            tokio::select! {
                _ = signal.changed() => {},
                result = work => {
                    if let Err(error)=result{tracing::error!(%error,"variables stopped")}
                }
            }
        }));
    }
    for device in config
        .devices
        .into_iter()
        .filter(|device| !device.tags.is_empty())
    {
        let mut signal = rx.clone();
        let output = tx.clone();
        let board = board.clone();
        workers.push(tokio::spawn(async move {
            tokio::select! {
                _ = signal.changed() => {},
                result = poll(device,output,board) => {
                    if let Err(error)=result{tracing::error!(%error,"poller stopped")}
                }
            }
        }));
    }
    Ok(Service {
        stop,
        workers,
        writer,
        board,
    })
}

async fn poll(mut d: Device, tx: mpsc::Sender<Batch>, board: Board) -> Result<(), Failure> {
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
        let lasting = b.period * 3 + Duration::from_millis(d.timeout_ms);
        let instant = Instant::now();
        for (tag, value) in b.tags.iter().zip(&result) {
            let id = format!("{}/{}", d.id, tag.id);
            board.put(id, value.clone(), Some(instant + lasting));
        }
        let batch = Batch {
            device: d.id.clone(),
            at: utc()?,
            instant,
            stale_ms: lasting.as_millis() as i64,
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
