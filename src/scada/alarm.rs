use super::{formula::equal, tag::Kind, valid_point, variable::Board};
use crate::Failure;
use serde::Deserialize;
use serde_json::Value;
use std::time::{Duration, Instant};

#[derive(Default, Clone, Deserialize, PartialEq, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    hihi: Option<f64>,
    hi: Option<f64>,
    lo: Option<f64>,
    lolo: Option<f64>,
    discrete: Option<bool>,
    hysteresis: f64,
    delay_ms: u64,
    pub camera_id: Option<String>,
    pre_seconds: Option<u32>,
    post_seconds: Option<u32>,
}

#[derive(Default, Clone, Copy)]
pub struct State {
    pub active: bool,
    pending: Option<Instant>,
}
impl State {
    /// Of an event that may have begun before these settings.
    pub fn resumed(active: bool) -> Self {
        Self {
            active,
            pending: None,
        }
    }
    /// Returns whether the state changed. Only raising waits for the delay.
    fn step(&mut self, triggered: bool, delay_ms: u64, time: Instant) -> bool {
        if triggered == self.active {
            self.pending = None;
            return false;
        }
        if triggered
            && time.saturating_duration_since(*self.pending.get_or_insert(time))
                < Duration::from_millis(delay_ms)
        {
            return false;
        }
        self.active = triggered;
        self.pending = None;
        true
    }
}

fn video_window(
    camera: Option<&String>,
    pre: Option<u32>,
    post: Option<u32>,
    at: i64,
) -> (Option<i64>, Option<i64>) {
    if camera.is_none() {
        return (None, None);
    }
    (
        Some(at - i64::from(pre.unwrap_or(30)) * 1000),
        Some(at + i64::from(post.unwrap_or(60)) * 1000),
    )
}
fn valid_window(camera: Option<&String>, pre: Option<u32>, post: Option<u32>) -> bool {
    (camera.is_some() || pre.is_none() && post.is_none())
        && pre.is_none_or(|v| v <= 3600)
        && post.is_none_or(|v| v <= 3600)
        && (pre != Some(0) || post != Some(0))
}

pub const NAMES: [&str; 5] = ["HIHI", "HI", "LO", "LOLO", "DISCRETE"];
/// What the screens show in place of these names.
pub const TITLES: [&str; 5] = ["高高限", "高限", "低限", "低低限", "狀態異常"];
impl Limits {
    pub fn window(&self, at: i64) -> (Option<i64>, Option<i64>) {
        video_window(
            self.camera_id.as_ref(),
            self.pre_seconds,
            self.post_seconds,
            at,
        )
    }
    pub fn configured(&self, level: &str) -> bool {
        match level {
            "HIHI" => self.hihi.is_some(),
            "HI" => self.hi.is_some(),
            "LO" => self.lo.is_some(),
            "LOLO" => self.lolo.is_some(),
            "DISCRETE" => self.discrete.is_some(),
            _ => false,
        }
    }
    pub fn check(&self, kind: Kind) -> Result<(), Failure> {
        if !valid_window(self.camera_id.as_ref(), self.pre_seconds, self.post_seconds)
            || self.camera_id.is_some()
                && self.discrete.is_none()
                && [self.hi, self.hihi, self.lo, self.lolo]
                    .iter()
                    .all(Option::is_none)
        {
            return Err("invalid alarm video window or missing threshold".into());
        }
        let mut prev = None;
        for limit in [self.lolo, self.lo, self.hi, self.hihi]
            .into_iter()
            .flatten()
        {
            if !limit.is_finite()
                || prev.is_some_and(|v| v >= limit)
                || matches!(kind, Kind::Bool | Kind::String)
            {
                return Err("invalid alarm thresholds".into());
            }
            prev = Some(limit);
        }
        if self.discrete.is_some() && kind != Kind::Bool
            || !self.hysteresis.is_finite()
            || self.hysteresis < 0.
            || self.delay_ms > 86400000
        {
            return Err("invalid discrete alarm, hysteresis or delay".into());
        }
        Ok(())
    }
    pub fn evaluate(
        &self,
        level: usize,
        s: &mut State,
        value: Option<&Value>,
        time: Instant,
    ) -> bool {
        let Some(value) = value else {
            s.pending = None;
            return false;
        };
        let triggered = if level == 4 {
            self.discrete.is_some() && self.discrete == value.as_bool()
        } else if let (Some(v), Some(limit)) = (
            value.as_f64(),
            [self.hihi, self.hi, self.lo, self.lolo][level],
        ) {
            match (level < 2, s.active) {
                (true, false) => v >= limit,
                (true, true) => v >= limit - self.hysteresis,
                (false, false) => v <= limit,
                (false, true) => v <= limit + self.hysteresis,
            }
        } else {
            false
        };
        s.step(triggered, self.delay_ms, time)
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum When {
    Ge,
    Le,
    Eq,
    Ne,
    /// From 0 or false to anything else, until it is back.
    Rise,
    /// From anything else to 0 or false, until it is back.
    Fall,
    Change,
    Bad,
}

/// The point whose current value a setting such as `{1/2}` stands for.
pub fn reference(value: &Value) -> Option<&str> {
    value
        .as_str()?
        .strip_prefix('{')?
        .strip_suffix('}')
        .filter(|id| valid_point(id))
}

/// A named event on any kind of Tag. Its name is stored as the alarm level.
#[derive(Clone, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub name: String,
    pub when: When,
    /// The value or point to compare with, or the smallest change for `change`.
    pub value: Option<Value>,
    #[serde(default)]
    hysteresis: f64,
    #[serde(default)]
    delay_ms: u64,
    /// Keep a record only, without raising an alarm.
    #[serde(default)]
    pub record: bool,
    pub camera_id: Option<String>,
    pre_seconds: Option<u32>,
    post_seconds: Option<u32>,
}

#[derive(Default, Clone)]
pub struct RuleState {
    pub state: State,
    reference: Option<Value>,
    /// Whether the last change went in the direction that the rule waits for.
    edge: bool,
}
impl RuleState {
    pub fn resumed(active: bool) -> Self {
        Self {
            state: State::resumed(active),
            ..Self::default()
        }
    }
}

impl Rule {
    pub fn window(&self, at: i64) -> (Option<i64>, Option<i64>) {
        video_window(
            self.camera_id.as_ref(),
            self.pre_seconds,
            self.post_seconds,
            at,
        )
    }
    pub fn check(&self, kind: Kind) -> Result<(), Failure> {
        let scalar = !matches!(kind, Kind::Bool | Kind::String);
        let number = self.value.as_ref().and_then(Value::as_f64);
        let linked = self.value.as_ref().is_some_and(|v| reference(v).is_some());
        let comparable = match (self.when, &self.value) {
            // Whether that point suits is checked where all points are known.
            (When::Ge | When::Le, _) if linked => scalar,
            (When::Eq | When::Ne, _) if linked => true,
            (When::Rise | When::Fall, value) => kind != Kind::String && value.is_none(),
            (When::Ge | When::Le, _) => scalar && number.is_some_and(f64::is_finite),
            (When::Change, None) => !scalar,
            (When::Change, _) => scalar && number.is_some_and(|n| n.is_finite() && n > 0.),
            (When::Bad, value) => value.is_none(),
            (When::Eq | When::Ne, Some(Value::Bool(_))) => kind == Kind::Bool,
            (When::Eq | When::Ne, Some(Value::String(text))) => {
                kind == Kind::String && text.chars().count() <= 250
            }
            (When::Eq | When::Ne, _) => scalar && number.is_some_and(f64::is_finite),
        };
        let edge = matches!(self.when, When::Ge | When::Le);
        if !super::valid_name(&self.name)
            || self.name.chars().count() > 40
            || NAMES.iter().any(|n| n.eq_ignore_ascii_case(&self.name))
            || !comparable
            || !self.hysteresis.is_finite()
            || self.hysteresis < 0.
            || !edge && self.hysteresis != 0.
            || self.delay_ms > 86400000
            // A change is over as soon as it happens.
            || self.when == When::Change && (!self.record || self.delay_ms != 0)
            || !valid_window(self.camera_id.as_ref(), self.pre_seconds, self.post_seconds)
        {
            return Err(format!("invalid event {}", self.name).into());
        }
        Ok(())
    }
    /// Returns whether the event started or ended, as told by `s.state.active`.
    pub fn evaluate(
        &self,
        s: &mut RuleState,
        value: Option<&Value>,
        board: &Board,
        time: Instant,
    ) -> bool {
        if self.when == When::Bad {
            return s.state.step(value.is_none(), self.delay_ms, time);
        }
        let Some(value) = value else {
            s.state.pending = None;
            return false;
        };
        let other = self.value.as_ref().and_then(reference);
        let target = match other {
            Some(id) => board.get(id),
            None => self.value.clone(),
        };
        if other.is_some() && target.is_none() {
            // Nobody can tell without the other point.
            s.state.pending = None;
            return false;
        }
        let limit = target.as_ref().and_then(Value::as_f64);
        let triggered = match (self.when, value.as_f64(), limit) {
            (When::Rise | When::Fall, number, _) => {
                let on = number.map_or(*value == Value::Bool(true), |n| n != 0.);
                let wanted = on == (self.when == When::Rise);
                let before = s.reference.replace(Value::Bool(on));
                // The state that is found at the start is not a change.
                let moved = before == Some(Value::Bool(!on));
                s.edge = wanted && (s.edge || s.state.active || moved);
                s.edge
            }
            (When::Change, now, step) => {
                let Some(before) = &s.reference else {
                    s.reference = Some(value.clone());
                    return false;
                };
                let changed = match (before.as_f64(), now, step) {
                    (Some(a), Some(b), Some(step)) => (a - b).abs() >= step,
                    _ => before != value,
                };
                if changed {
                    s.reference = Some(value.clone());
                }
                return changed;
            }
            (When::Ge, Some(v), Some(limit)) => {
                v >= if s.state.active {
                    limit - self.hysteresis
                } else {
                    limit
                }
            }
            (When::Le, Some(v), Some(limit)) => {
                v <= if s.state.active {
                    limit + self.hysteresis
                } else {
                    limit
                }
            }
            (when, v, limit) => {
                let equal = match (v, limit) {
                    (Some(a), Some(b)) => equal(a, b),
                    _ => target.as_ref() == Some(value),
                };
                equal == (when == When::Eq)
            }
        };
        s.state.step(triggered, self.delay_ms, time)
    }
}
