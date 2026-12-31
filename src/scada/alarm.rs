use super::tag::Kind;
use crate::Failure;
use serde::Deserialize;
use serde_json::Value;
use std::time::{Duration, Instant};

#[derive(Default, Deserialize, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    hihi: Option<f64>,
    hi: Option<f64>,
    lo: Option<f64>,
    lolo: Option<f64>,
    discrete: Option<bool>,
    hysteresis: f64,
    delay_ms: u64,
}

#[derive(Default, Clone, Copy)]
pub struct State {
    pub active: bool,
    pending: Option<Instant>,
}

pub const NAMES: [&str; 5] = ["HIHI", "HI", "LO", "LOLO", "DISCRETE"];
impl Limits {
    pub fn check(&self, kind: Kind) -> Result<(), Failure> {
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
        if triggered == s.active {
            s.pending = None;
            return false;
        }
        if triggered
            && time.saturating_duration_since(*s.pending.get_or_insert(time))
                < Duration::from_millis(self.delay_ms)
        {
            return false;
        }
        s.active = triggered;
        s.pending = None;
        true
    }
}
