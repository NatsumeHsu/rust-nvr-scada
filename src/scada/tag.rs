use super::alarm::Limits;
use crate::Failure;
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Table {
    Coil,
    Discrete,
    Holding,
    Input,
}
impl Table {
    pub fn bits(self) -> bool {
        matches!(self, Self::Coil | Self::Discrete)
    }
}
#[derive(Clone, Copy, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Bool,
    U16,
    I16,
    U32,
    I32,
    F32,
    F64,
    String,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Tag {
    pub id: String,
    pub unit: u8,
    pub table: Table,
    pub address: u16,
    pub kind: Kind,
    pub period_ms: Option<u64>,
    pub words: Option<u16>,
    #[serde(default)]
    pub swap_bytes: bool,
    #[serde(default)]
    pub reverse_words: bool,
    #[serde(default = "one")]
    pub scale: f64,
    #[serde(default)]
    pub offset: f64,
    #[serde(default)]
    pub deadband: f64,
    pub history_ms: Option<u64>,
    #[serde(default)]
    pub alarm: Limits,
}
fn one() -> f64 {
    1.0
}

impl Tag {
    pub fn width(&self) -> u16 {
        match self.kind {
            Kind::String => self.words.unwrap_or(0),
            Kind::F64 => 4,
            Kind::U32 | Kind::I32 | Kind::F32 => 2,
            _ => 1,
        }
    }
    pub fn check(&self, max: u16, rtu: bool) -> Result<(), Failure> {
        let scalar = !matches!(self.kind, Kind::Bool | Kind::String);
        if !super::valid_id(&self.id)
            || self.unit == 0
            || (rtu && self.unit > 247)
            || self.width() == 0
            || self.width() > max
            || self.address.checked_add(self.width() - 1).is_none()
            || (self.kind == Kind::String) != self.words.is_some()
            || self.table.bits() && self.kind != Kind::Bool
            || self
                .period_ms
                .is_some_and(|n| !(20..=86400000).contains(&n))
            || self
                .history_ms
                .is_some_and(|n| !(1..=86400000).contains(&n))
            || !self.scale.is_finite()
            || !self.offset.is_finite()
            || !self.deadband.is_finite()
            || self.deadband < 0.
            || !scalar && (self.scale != 1. || self.offset != 0. || self.deadband != 0.)
        {
            return Err(format!("invalid tag {}", self.id).into());
        }
        self.alarm.check(self.kind)
    }
    pub fn decode(&self, words: &[u16]) -> Option<Value> {
        if words.len() != self.width() as usize {
            return None;
        }
        let mut data = Vec::with_capacity(words.len() * 2);
        for i in 0..words.len() {
            let word = words[if self.reverse_words {
                words.len() - 1 - i
            } else {
                i
            }];
            data.extend(if self.swap_bytes {
                word.to_le_bytes()
            } else {
                word.to_be_bytes()
            });
        }
        let raw = match self.kind {
            Kind::Bool => return Some(Value::Bool(*words.first()? != 0)),
            Kind::String => {
                return Some(Value::String(
                    String::from_utf8(data).ok()?.trim_end_matches('\0').into(),
                ));
            }
            Kind::I16 => i16::from_be_bytes(data.try_into().ok()?) as f64,
            Kind::U16 => u16::from_be_bytes(data.try_into().ok()?) as f64,
            Kind::I32 => i32::from_be_bytes(data.try_into().ok()?) as f64,
            Kind::U32 => u32::from_be_bytes(data.try_into().ok()?) as f64,
            Kind::F32 => f32::from_be_bytes(data.try_into().ok()?) as f64,
            Kind::F64 => f64::from_be_bytes(data.try_into().ok()?),
        };
        serde_json::Number::from_f64(raw * self.scale + self.offset).map(Value::Number)
    }
}
