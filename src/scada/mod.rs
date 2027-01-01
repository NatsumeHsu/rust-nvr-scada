mod alarm;
mod driver;
mod formula;
mod historian;
mod poller;
mod tag;
mod template;
mod variable;
pub mod web;
use crate::Failure;
use poller::Poller;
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
use tokio::{sync::mpsc, task::JoinHandle};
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
#[derive(Default, Clone, Copy, Deserialize, PartialEq)]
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

#[derive(Clone, Deserialize, PartialEq)]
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
    /// Whether both are reached through the same connection.
    fn shares_line(&self, other: &Self) -> bool {
        (
            self.tcp,
            &self.serial,
            self.baud,
            self.parity,
            self.stop_bits,
        ) == (
            other.tcp,
            &other.serial,
            other.baud,
            other.parity,
            other.stop_bits,
        )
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
/// What the writer of the history receives, in this order.
enum Message {
    Batch(Batch),
    /// From here on, these are all points of this PLC.
    Points(String, Vec<Arc<Tag>>),
    Retention(Option<u32>),
}

/// The variables and parameters, as the running service computes and reports them.
#[derive(Default, PartialEq)]
struct Made {
    points: Vec<Device>,
    formulas: Vec<(String, String)>,
}

pub struct Service {
    pollers: HashMap<String, Poller>,
    made: Made,
    maker: Option<JoinHandle<()>>,
    retention: Option<u32>,
    queue: mpsc::Sender<Message>,
    writer: JoinHandle<()>,
    board: Board,
}

/// Those of the old points that are gone or have other settings now.
fn outdated<'a>(old: impl Iterator<Item = &'a Tag>, new: &[Arc<Tag>]) -> Vec<&'a Tag> {
    let new: HashMap<&str, &Tag> = new.iter().map(|t| (t.id.as_str(), t.as_ref())).collect();
    old.filter(|t| new.get(t.id.as_str()) != Some(t)).collect()
}

/// Ends a task at once and waits until everything it used is free again.
async fn end(task: JoinHandle<()>) {
    task.abort();
    if let Err(error) = task.await
        && !error.is_cancelled()
    {
        tracing::error!(%error, "SCADA task failed");
    }
}

impl Service {
    pub async fn shutdown(self) -> Result<(), Failure> {
        for poller in self.pollers.into_values() {
            poller.end().await;
        }
        if let Some(task) = self.maker {
            end(task).await;
        }
        // The writer ends with its last sender, after it has stored the rest.
        drop(self.queue);
        self.writer.await?;
        Ok(())
    }

    /// Takes over new values of parameters. They count at once.
    pub fn set(&self, config: &Config) {
        for p in &config.parameters {
            self.board.set(&p.id, &p.value);
        }
    }

    /// Changes over to other settings. Everything that stays the same goes on
    /// without a break: a PLC keeps its connection when only its points differ.
    pub async fn apply(&mut self, mut config: Config) -> Result<(), Failure> {
        let gone = || "historian unavailable";
        if config.retention_days != self.retention {
            self.retention = config.retention_days;
            let message = Message::Retention(self.retention);
            self.queue.send(message).await.map_err(|_| gone())?;
        }

        // A line has to be free before anybody else can use it.
        let devices = std::mem::take(&mut config.devices);
        let mut serial = false;
        let ended: Vec<String> = self
            .pollers
            .iter()
            .filter(|(id, poller)| {
                !devices
                    .iter()
                    .any(|d| d.id == **id && d.shares_line(&poller.device))
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in ended {
            let Some(poller) = self.pollers.remove(&id) else {
                continue;
            };
            serial |= poller.device.serial.is_some();
            let old = poller.end().await;
            self.board.forget(&id, &old.tags);
            if !devices.iter().any(|d| d.id == id) {
                tracing::info!(device = %id, "PLC removed");
                let message = Message::Points(id, Vec::new());
                self.queue.send(message).await.map_err(|_| gone())?;
            }
        }
        if serial {
            // Windows needs a moment after closing a serial port.
            tokio::time::sleep(Duration::from_millis(200)).await;
        }

        let mut waiting = Vec::new();
        for device in devices {
            match self.pollers.get_mut(&device.id) {
                Some(poller) if poller.device == device => {}
                Some(poller) => waiting.push((poller.device.clone(), poller.change(device))),
                None => {
                    let poller = Poller::start(device, self.queue.clone(), self.board.clone());
                    self.pollers.insert(poller.device.id.clone(), poller);
                }
            }
        }
        // All of them finish what they are reading at the same time.
        let limit = tokio::time::Instant::now() + Duration::from_secs(2);
        for (old, taken) in waiting {
            if matches!(tokio::time::timeout_at(limit, taken).await, Ok(Ok(()))) {
                continue;
            }
            // It waits for a PLC that does not answer. Start again with the new settings.
            let id = old.id;
            if let Some(poller) = self.pollers.remove(&id) {
                let device = poller.end().await;
                self.board.forget(&id, old.tags.iter().chain(&device.tags));
                let poller = Poller::start(device, self.queue.clone(), self.board.clone());
                self.pollers.insert(id, poller);
            }
        }

        let made = Made {
            points: std::mem::take(&mut config.internal),
            formulas: config
                .variables
                .iter()
                .map(|v| (v.id.clone(), v.formula.clone()))
                .collect(),
        };
        if made == self.made {
            self.set(&config);
            return Ok(());
        }
        if let Some(task) = self.maker.take() {
            end(task).await;
        }
        let mut points = HashMap::new();
        for device in &made.points {
            let tags: Vec<_> = device.tags.iter().cloned().map(Arc::new).collect();
            let old = self.made.points.iter().filter(|d| d.id == device.id);
            let changed = outdated(old.flat_map(|d| &d.tags), &tags);
            self.board.forget(&device.id, changed);
            for tag in &tags {
                points.insert(format!("{}/{}", device.id, tag.id), tag.clone());
            }
            let message = Message::Points(device.id.clone(), tags);
            self.queue.send(message).await.map_err(|_| gone())?;
        }
        self.set(&config);
        if !points.is_empty() {
            let variables = variable::plan(&config.variables)?
                .into_iter()
                .filter_map(|(id, formula)| {
                    Some((points.remove(&format!("{VARIABLE}/{id}"))?, formula))
                })
                .collect();
            let parameters = config
                .parameters
                .iter()
                .filter_map(|p| points.remove(&format!("{PARAMETER}/{}", p.id)))
                .collect();
            let work = variable::run(
                variables,
                parameters,
                self.board.clone(),
                self.queue.clone(),
            );
            self.maker = Some(tokio::spawn(async move {
                if let Err(error) = work.await {
                    tracing::error!(%error, "variables stopped")
                }
            }));
        }
        self.made = made;
        Ok(())
    }
}

pub async fn start(config: Config, db: SqlitePool) -> Result<Service, Failure> {
    config.check()?;
    // Settings can change while the service does not run, as with a settings file.
    let tags = config.all().flat_map(|d| d.tags.iter().map(|t| (&d.id, t)));
    let configured = tags.map(|(device, t)| ((device.as_str(), t.id.as_str()), t));
    historian::tidy(&db, None, &configured.collect()).await?;
    let (queue, messages) = mpsc::channel(128);
    let board = Board::default();
    let mut service = Service {
        pollers: HashMap::new(),
        made: Made::default(),
        maker: None,
        retention: None,
        writer: historian::start(db, messages, board.clone()).await?,
        queue,
        board,
    };
    service.apply(config).await?;
    Ok(service)
}

#[cfg(test)]
mod tests;
