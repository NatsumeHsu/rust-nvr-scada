//! Events that many points share, each point with values of its own.
use super::{
    alarm::{Rule, reference},
    tag::{Kind, Tag},
    valid_id, valid_name,
};
use crate::Failure;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};

/// What a value is, whatever the PLC stores it in.
#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Class {
    Number,
    Bool,
    String,
}
impl From<Kind> for Class {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Bool => Self::Bool,
            Kind::String => Self::String,
            _ => Self::Number,
        }
    }
}
impl Class {
    pub fn kind(self) -> Kind {
        match self {
            Self::Number => Kind::F64,
            Self::Bool => Kind::Bool,
            Self::String => Kind::String,
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Number => "數值",
            Self::Bool => "開關",
            Self::String => "文字",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub id: String,
    pub name: String,
    kind: Class,
    /// Like the events of a point. Where the points differ, the name, the value
    /// and the camera hold `{title}` or `{title=default}`.
    #[serde(default)]
    events: Vec<Map<String, Value>>,
}

/// A template on a point.
#[derive(Clone, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Use {
    pub id: String,
    #[serde(default)]
    values: BTreeMap<String, Value>,
}

/// The text before the first braces, the title and default in them, and the rest.
fn slot(text: &str) -> Option<(&str, &str, Option<&str>, &str)> {
    let (before, rest) = text.split_once('{')?;
    let (inner, after) = rest.split_once('}')?;
    let (title, default) = match inner.split_once('=') {
        Some((title, default)) => (title, Some(default.trim())),
        None => (inner, None),
    };
    Some((before, title.trim(), default, after))
}
fn typed(text: &str) -> Value {
    let number = text.parse::<i64>().map(Value::from);
    match text {
        "true" => true.into(),
        "false" => false.into(),
        _ => number
            .or_else(|_| text.parse::<f64>().map(Value::from))
            .ok()
            .filter(Value::is_number)
            .unwrap_or_else(|| text.into()),
    }
}
fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}
/// Finds the value for a title, given the default.
type Find<'a> = &'a dyn Fn(&str, Option<Value>) -> Option<Value>;
/// The same for a title in a field of an event.
type FindIn<'a> = &'a dyn Fn(&str, &str, Option<Value>) -> Option<Value>;
/// Puts the values into a text. The error is the title without a value.
fn fill(text: &str, find: Find) -> Result<Value, String> {
    if let Some(("", title, default, "")) = slot(text) {
        return find(title, default.map(typed)).ok_or_else(|| title.to_owned());
    }
    let (mut done, mut rest) = (String::new(), text);
    while let Some((before, title, default, after)) = slot(rest) {
        let value = find(title, default.map(Value::from));
        done.push_str(before);
        done.push_str(&plain(&value.ok_or(title)?));
        rest = after;
    }
    done.push_str(rest);
    Ok(done.into())
}

impl Template {
    fn rules(&self, find: FindIn) -> Result<Vec<Rule>, Failure> {
        let mut rules = Vec::new();
        for event in &self.events {
            let mut event = event.clone();
            for field in ["name", "value", "camera_id"] {
                let Some(Value::String(text)) = event.get(field) else {
                    continue;
                };
                // A point in braces stays as it is.
                if reference(&event[field]).is_some() {
                    continue;
                }
                let mut value = match fill(text, &|title, default| find(field, title, default)) {
                    Ok(value) => value,
                    // Not every point needs a camera.
                    Err(_) if field == "camera_id" => "".into(),
                    Err(title) => return Err(format!("沒有填寫「{title}」").into()),
                };
                if field != "value" || self.kind == Class::String {
                    value = plain(&value).into();
                }
                event.insert(field.into(), value);
            }
            if event.get("camera_id").is_some_and(|c| c == "") {
                for field in ["camera_id", "pre_seconds", "post_seconds"] {
                    event.remove(field);
                }
            }
            rules.push(serde_json::from_value(event.into())?);
        }
        Ok(rules)
    }

    pub fn check(&self) -> Result<(), Failure> {
        let fault =
            |why: String| -> Failure { format!("事件模板「{}」{why}", self.name).into() };
        if !valid_id(&self.id) || !valid_name(&self.name) || self.name.chars().count() > 40 {
            return Err(fault("的名稱不可空白，最多 40 個字".into()));
        }
        // Without a default, any value of the right type will do here.
        let rules = self
            .rules(&|field, _, default| match (default, field, self.kind) {
                (Some(default), _, _) => Some(default),
                (_, "camera_id", _) => None,
                (_, "value", Class::Number) => Some(1.into()),
                (_, "value", Class::Bool) => Some(true.into()),
                _ => Some("x".into()),
            })
            .map_err(|e| fault(format!("：{e}")))?;
        let mut names = HashSet::new();
        if rules.len() > 20 || !rules.iter().all(|r| names.insert(&r.name)) {
            return Err(fault("的事件超過 20 條或名稱重複".into()));
        }
        for rule in &rules {
            rule.check(self.kind.kind()).map_err(|_| {
                fault(format!(
                    "的事件「{}」不符合規則，請檢查名稱、條件與比較值",
                    rule.name
                ))
            })?;
        }
        Ok(())
    }

    /// Adds the events to a point.
    pub fn apply(&self, used: &Use, plc: &str, tag: &mut Tag) -> Result<(), Failure> {
        let name = tag.name.clone().unwrap_or_else(|| tag.id.clone());
        let fault = |why: String| -> Failure {
            format!("點位「{plc} / {name}」套用模板「{}」：{why}", self.name).into()
        };
        if self.kind != Class::from(tag.kind) {
            return Err(fault(format!("只能用於{}點位", self.kind.title())));
        }
        let rules = self
            .rules(&|_, title, default| match (used.values.get(title), title) {
                (Some(value), _) => Some(value.clone()),
                (None, "點位") => Some(name.as_str().into()),
                (None, "PLC") => Some(plc.into()),
                _ => default,
            })
            .map_err(|e| fault(e.to_string()))?;
        for rule in &rules {
            rule.check(tag.kind).map_err(|_| {
                fault(format!(
                    "事件「{}」的名稱、比較值或秒數不符合規則",
                    rule.name
                ))
            })?;
        }
        tag.events.extend(rules);
        Ok(())
    }
}

#[test]
fn templates_fill_in_the_values_of_each_point() -> Result<(), Failure> {
    let template = |kind: &str, events: &str| -> Result<Template, Failure> {
        Ok(toml::from_str(&format!(
            "id='1'\nname='Motor'\nkind='{kind}'\nevents=[{events}]"
        ))?)
    };
    let motor = template(
        "number",
        "{name='{點位}過熱',when='ge',value='{上限=80}',hysteresis=2,camera_id='{攝影機}',pre_seconds=5},
         {name='低於{設備}設定',when='le',value='{下限}'},{name='比設定高',when='ge',value='{par/3}'}",
    )?;
    motor.check()?;
    let mut tag: Tag = toml::from_str("id='5'\nname='T1'\ntable='holding'\naddress=0\nkind='u16'")?;
    let used: Use =
        toml::from_str("id='1'\nvalues={'下限'='{par/1}','設備'='幫浦','攝影機'='gate'}")?;
    motor.apply(&used, "Line", &mut tag)?;
    tag.check(125)?;
    let found = serde_json::json!(
        tag.events
            .iter()
            .map(|e| (&e.name, &e.value, &e.camera_id))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        found,
        serde_json::json!([
            ["T1過熱", 80, "gate"],
            ["低於幫浦設定", "{par/1}", null],
            ["比設定高", "{par/3}", null]
        ])
    );
    // The camera is left out together with its seconds.
    let used: Use = toml::from_str("id='1'\nvalues={'上限'=60.5,'下限'=1,'設備'='x'}")?;
    tag.events.clear();
    motor.apply(&used, "Line", &mut tag)?;
    assert_eq!(tag.events[0].value, Some(60.5.into()));
    assert_eq!(tag.events[0].window(0), (None, None));
    tag.check(125)?;
    for (values, why) in [
        ("{'設備'='x'}", "沒有填寫「下限」"),
        ("{'設備'='x','下限'='low'}", "不符合規則"),
    ] {
        let used: Use = toml::from_str(&format!("id='1'\nvalues={values}"))?;
        let error = motor.apply(&used, "Line", &mut tag).unwrap_err();
        assert!(error.to_string().contains(why), "{error}");
    }
    tag.kind = Kind::Bool;
    let used: Use = toml::from_str("id='1'")?;
    let error = motor.apply(&used, "Line", &mut tag).unwrap_err();
    assert!(error.to_string().contains("只能用於數值點位"), "{error}");
    template(
        "bool",
        "{name='a',when='eq',value='{狀態=true}'},{name='b',when='rise'}",
    )?
    .check()?;
    template("string", "{name='a',when='ne',value='{文字=5}'}")?.check()?;
    for bad in [
        "{name='a',when='ge',value='{上限'}",
        "{name='a',when='ge',value='{上限=high}'}",
        "{name='a',when='bad'},{name='a',when='rise'}",
        "{name='a',when='ge',value=1,hysteresis='{x}'}",
        "{name='a',when='ge',value=1,extra=1}",
    ] {
        assert!(template("number", bad)?.check().is_err(), "{bad}");
    }
    Ok(())
}
