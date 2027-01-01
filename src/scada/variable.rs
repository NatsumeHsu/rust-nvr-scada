//! Points that the service makes itself: variables, which a formula computes
//! from other points, and parameters, whose value people set.
use super::{
    Batch, Message,
    formula::Formula,
    tag::{Kind, Table, Tag},
    template::{Class, Use},
    utc, valid_name,
};
use crate::{Failure, scada::alarm::Rule};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, PoisonError, RwLock},
    time::{Duration, Instant},
};
use tokio::{
    sync::{Notify, mpsc},
    time::MissedTickBehavior,
};

/// They stand in for the PLC in the names of these points.
pub const VARIABLE: &str = "var";
pub const PARAMETER: &str = "par";
const PERIOD: Duration = Duration::from_secs(1);
const LASTING: Duration = Duration::from_secs(5);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variable {
    pub id: String,
    pub name: String,
    pub kind: Class,
    pub formula: String,
    #[serde(default)]
    deadband: f64,
    history_ms: Option<u64>,
    #[serde(default)]
    events: Vec<Rule>,
    #[serde(default)]
    templates: Vec<Use>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub id: String,
    pub name: String,
    pub kind: Class,
    pub value: Value,
    pub min: Option<f64>,
    pub max: Option<f64>,
    #[serde(default)]
    deadband: f64,
    history_ms: Option<u64>,
    #[serde(default)]
    events: Vec<Rule>,
    #[serde(default)]
    templates: Vec<Use>,
}

/// The point that history, events and the web pages see. It takes over the events.
macro_rules! point {
    ($from:expr) => {
        Tag {
            id: $from.id.clone(),
            table: Table::Holding,
            address: 0,
            kind: $from.kind.kind(),
            name: Some($from.name.clone()),
            words: ($from.kind == Class::String).then_some(125),
            swap_bytes: false,
            reverse_words: false,
            scale: 1.,
            offset: 0.,
            deadband: $from.deadband,
            history_ms: $from.history_ms,
            alarm: Default::default(),
            events: std::mem::take(&mut $from.events),
            templates: std::mem::take(&mut $from.templates),
        }
    };
}
impl Variable {
    pub fn point(&mut self) -> Tag {
        point!(self)
    }
}
impl Parameter {
    pub fn point(&mut self) -> Tag {
        point!(self)
    }
    pub fn check(&self) -> Result<(), Failure> {
        let fault = |why: &str| -> Failure { format!("參數「{}」{why}", self.name).into() };
        let (low, high) = (
            self.min.unwrap_or(f64::NEG_INFINITY),
            self.max.unwrap_or(f64::INFINITY),
        );
        if !valid_name(&self.name) {
            return Err("參數的名稱不可空白，最多 100 個字".into());
        }
        if (self.min.is_some() || self.max.is_some()) && self.kind != Class::Number {
            return Err(fault("不是數值，不能設定範圍"));
        }
        if low.is_nan() || high.is_nan() || low > high {
            return Err(fault("的最小值必須小於最大值"));
        }
        let fits = match (&self.value, self.kind) {
            (Value::Number(n), Class::Number) => {
                let n = n.as_f64().unwrap_or(f64::NAN);
                if n.is_finite() && !(low..=high).contains(&n) {
                    return Err(fault(&match (self.min, self.max) {
                        (Some(a), Some(b)) => format!("必須介於 {a} 到 {b}"),
                        (Some(a), _) => format!("不可小於 {a}"),
                        (_, b) => format!("不可大於 {}", b.unwrap_or(high)),
                    }));
                }
                n.is_finite()
            }
            (Value::Bool(_), Class::Bool) => true,
            (Value::String(text), Class::String) => text.chars().count() <= 250,
            _ => false,
        };
        if fits {
            Ok(())
        } else {
            Err(fault(&format!("的值必須是{}", self.kind.title())))
        }
    }
}

/// Puts the formulas into an order in which each finds its variables computed.
pub fn plan(variables: &[Variable]) -> Result<Vec<(String, Formula)>, Failure> {
    let mut left = Vec::new();
    for v in variables {
        if !valid_name(&v.name) {
            return Err("變數的名稱不可空白，最多 100 個字".into());
        }
        if v.kind == Class::String {
            return Err(format!("變數「{}」只能是數值或開關", v.name).into());
        }
        let formula = Formula::parse(&v.formula).map_err(|e| format!("變數「{}」的{e}", v.name))?;
        left.push((v, formula));
    }
    let (mut done, mut order) = (HashSet::new(), Vec::new());
    while !left.is_empty() {
        let (ready, waiting): (Vec<_>, Vec<_>) = left.into_iter().partition(|(_, formula)| {
            formula.points().iter().all(|id| match id.split_once('/') {
                // Whether the variable exists at all is checked with all points.
                Some((VARIABLE, other)) => {
                    done.contains(other) || !variables.iter().any(|v| v.id == other)
                }
                _ => true,
            })
        });
        if ready.is_empty() {
            let names: Vec<&str> = waiting.iter().map(|w| w.0.name.as_str()).collect();
            return Err(format!("變數「{}」的公式互相引用", names.join("、")).into());
        }
        for (v, formula) in ready {
            done.insert(v.id.as_str());
            order.push((v.id.clone(), formula));
        }
        left = waiting;
    }
    Ok(order)
}

struct Reading {
    value: Option<Value>,
    /// Without an end, the value stays valid.
    until: Option<Instant>,
}
#[derive(Default)]
struct Shared {
    readings: RwLock<HashMap<String, Reading>>,
    changed: Notify,
}
/// The newest value of every point, for formulas and for events that compare
/// one point with another.
#[derive(Clone, Default)]
pub struct Board(Arc<Shared>);
impl Board {
    pub(super) fn put(&self, id: String, value: Option<Value>, until: Option<Instant>) {
        let mut all = self
            .0
            .readings
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        all.insert(id, Reading { value, until });
    }
    /// Nothing while the value is bad or too old.
    pub(super) fn get(&self, id: &str) -> Option<Value> {
        let all = self
            .0
            .readings
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let found = all.get(id)?;
        let fresh = found.until.is_none_or(|t| Instant::now() < t);
        found.value.clone().filter(|_| fresh)
    }
    fn number(&self, id: &str) -> Option<f64> {
        match self.get(id)? {
            Value::Bool(on) => Some(f64::from(u8::from(on))),
            other => other.as_f64(),
        }
    }
    /// Whether there was any reading yet, good or bad.
    fn known(&self, id: &str) -> bool {
        self.0
            .readings
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(id)
    }
    /// Drops readings that say nothing about the points any more.
    pub(super) fn forget<'a>(&self, device: &str, tags: impl IntoIterator<Item = &'a Tag>) {
        let mut all = self
            .0
            .readings
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        for tag in tags {
            all.remove(&format!("{device}/{}", tag.id));
        }
    }
    /// Gives a parameter its value, which counts at once.
    pub(super) fn set(&self, id: &str, value: &Value) {
        let id = format!("{PARAMETER}/{id}");
        if self.get(&id).as_ref() != Some(value) {
            self.put(id, Some(value.clone()), None);
            self.0.changed.notify_one();
        }
    }
}

/// Computes the variables and reports them like a PLC reports its points.
pub(super) async fn run(
    variables: Vec<(Arc<Tag>, Formula)>,
    parameters: Vec<Arc<Tag>>,
    board: Board,
    queue: mpsc::Sender<Message>,
) -> Result<(), Failure> {
    let mut clock = tokio::time::interval(PERIOD);
    clock.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = clock.tick() => {}
            () = board.0.changed.notified() => {}
        }
        let (at, instant) = (utc()?, Instant::now());
        let set = parameters
            .iter()
            .map(|tag| (tag.clone(), board.get(&format!("{PARAMETER}/{}", tag.id))))
            .collect();
        let mut computed = Vec::new();
        for (tag, formula) in &variables {
            // After the start, wait for the first reading of everything it needs.
            if !formula.points().iter().all(|id| board.known(id)) {
                continue;
            }
            let value = formula
                .value(&|id| board.number(id))
                .map(|n| match tag.kind {
                    Kind::Bool => Value::Bool(n != 0.),
                    _ => Value::from(n),
                });
            let id = format!("{VARIABLE}/{}", tag.id);
            board.put(id, value.clone(), Some(instant + LASTING));
            computed.push((tag.clone(), value));
        }
        for (device, samples) in [(PARAMETER, set), (VARIABLE, computed)] {
            if samples.is_empty() {
                continue;
            }
            let batch = Batch {
                device: device.into(),
                at,
                instant,
                stale_ms: LASTING.as_millis() as i64,
                samples,
            };
            queue
                .send(Message::Batch(batch))
                .await
                .map_err(|_| "historian unavailable")?;
        }
    }
}
