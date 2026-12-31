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
    pub camera_id: Option<String>,
    pre_seconds: Option<u32>,
    post_seconds: Option<u32>,
}

#[derive(Default, Clone, Copy)]
pub struct State {
    pub active: bool,
    pending: Option<Instant>,
}

pub const NAMES: [&str; 5] = ["HIHI", "HI", "LO", "LOLO", "DISCRETE"];
impl Limits {
    pub fn window(&self, at: i64) -> (Option<i64>, Option<i64>) {
        if self.camera_id.is_none() {
            return (None, None);
        }
        (
            Some(at - i64::from(self.pre_seconds.unwrap_or(30)) * 1000),
            Some(at + i64::from(self.post_seconds.unwrap_or(60)) * 1000),
        )
    }
    pub fn check(&self, kind: Kind) -> Result<(), Failure> {
        if self.camera_id.is_none() && (self.pre_seconds.is_some() || self.post_seconds.is_some())
            || self.pre_seconds.is_some_and(|v| v > 3600)
            || self.post_seconds.is_some_and(|v| v > 3600)
            || (self.pre_seconds == Some(0) && self.post_seconds == Some(0))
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
