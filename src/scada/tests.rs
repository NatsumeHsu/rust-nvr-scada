use super::tag::Kind;
use super::*;
use serde_json::{Value, json};

fn tag(kind: &str, extra: &str) -> Result<Tag, Failure> {
    Ok(toml::from_str(&format!(
        "id='a'\ntable='holding'\naddress=0\nkind='{kind}'\n{extra}"
    ))?)
}

#[test]
fn endian_scale_and_bad_data() -> Result<(), Failure> {
    let float = tag(
        "f32",
        "reverse_words=true\nswap_bytes=true\nscale=2.0\noffset=-1.0",
    )?;
    assert_eq!(float.decode(&[0, 0xc03f]), Some(json!(2.0)));
    assert_eq!(float.decode(&[0, 0xc07f]), None);
    assert_eq!(float.decode(&[0]), None);
    assert_eq!(tag("i16", "")?.decode(&[0xffff]), Some(json!(-1.0)));
    assert_eq!(tag("u32", "")?.decode(&[1, 2]), Some(json!(65538.0)));
    assert_eq!(
        tag("string", "words=2")?.decode(&[0x4142, 0x4300]),
        Some(json!("ABC"))
    );
    assert_eq!(tag("string", "words=1")?.decode(&[0xffff]), None);
    Ok(())
}

#[test]
fn groups_use_plc_period_and_respect_table_gap_and_limits() -> Result<(), Failure> {
    let mut d: Device = toml::from_str(
        r#"
id="line"
tcp="127.0.0.1:1502"
period_ms=250
max_gap=1
max_registers=3
tags=[
 {id="b",table="holding",address=2,kind="u16"},
 {id="a",table="holding",address=0,kind="u16"},
 {id="c",table="holding",address=3,kind="u16"},
 {id="d",table="holding",address=6,kind="u16"},
 {id="e",table="holding",address=7,kind="u16"},
 {id="f",table="input",address=8,kind="u16"},
 {id="g",table="input",address=9,kind="u16"}
]
"#,
    )?;
    let blocks = driver::plan(&mut d);
    assert_eq!(blocks.len(), 4);
    assert!(
        blocks
            .iter()
            .all(|b| b.period == Duration::from_millis(250))
    );
    assert!(
        blocks
            .iter()
            .any(|b| b.start == 0 && b.len == 3 && b.tags.len() == 2)
    );
    assert!(blocks.iter().all(|b| b.len <= 3));
    Ok(())
}

#[test]
fn validate_bounds() -> Result<(), Failure> {
    let mut t = tag("f32", "")?;
    t.address = u16::MAX;
    assert!(t.check(125).is_err());
    t.address = 0;
    assert!(t.check(1).is_err());
    assert!(tag("string", "")?.check(125).is_err());
    assert!(tag("u16", "alarm={lo=20.0,hi=10.0}")?.check(125).is_err());
    assert!(crate::config::Config::parse(include_str!("../../config/scada.toml")).is_ok());
    Ok(())
}

#[test]
fn alarm_delay_quality_hysteresis() {
    let limits: alarm::Limits = toml::from_str("hi=10.0\nhysteresis=2.0\ndelay_ms=100").unwrap();
    let mut s = alarm::State::default();
    let now = Instant::now();
    let mut sample = |ms, value: Option<Value>| {
        limits.evaluate(1, &mut s, value.as_ref(), now + Duration::from_millis(ms))
    };
    assert!(!sample(0, Some(json!(11))));
    assert!(!sample(80, None));
    assert!(!sample(110, Some(json!(11))));
    assert!(sample(220, Some(json!(11))));
    assert!(!sample(230, None));
    assert!(!sample(250, Some(json!(9))));
    assert!(sample(300, Some(json!(7))));
    assert!(!s.active);
}

#[test]
fn protocol_maximums_split_without_overflow() -> Result<(), Failure> {
    for (table, kind, cap) in [
        (Table::Holding, Kind::U16, 125u16),
        (Table::Coil, Kind::Bool, 2000),
    ] {
        let mut d: Device = toml::from_str("id='d'\ntcp='127.0.0.1:1502'\ntags=[]")?;
        d.max_gap = cap;
        for addr in [0, cap - 1, cap, u16::MAX] {
            let mut t = tag("u16", "")?;
            t.id = format!("a{addr}");
            t.table = table;
            t.address = addr;
            t.kind = kind;
            d.tags.push(t);
        }
        let blocks = driver::plan(&mut d);
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0].len, cap);
        assert_eq!(blocks[2].start, u16::MAX);
    }
    Ok(())
}

#[test]
fn video_window_defaults_and_validation() -> Result<(), Failure> {
    let t = tag("u16", "alarm={hi=10.0,camera_id='gate'}")?;
    assert_eq!(t.alarm.window(100000), (Some(70000), Some(160000)));
    let custom = tag(
        "u16",
        "alarm={hi=10.0,camera_id='gate',pre_seconds=5,post_seconds=10}",
    )?;
    assert_eq!(custom.alarm.window(100000), (Some(95000), Some(110000)));
    for bad in [
        "{hi=10.0,pre_seconds=10}",
        "{camera_id='gate'}",
        "{camera_id='gate',hi=10.0,post_seconds=3601}",
    ] {
        assert!(tag("u16", &format!("alarm={bad}"))?.check(125).is_err());
    }
    Ok(())
}

#[test]
fn all_tags_use_plc_station() -> Result<(), Failure> {
    let mut cfg: Config = toml::from_str(
        r#"
[[devices]]
id="pump"
name="Pump A"
unit=7
tcp="127.0.0.1:502"
tags=[
{id="a",table="holding",kind="u16",address=0},
{id="b",table="holding",kind="u16",address=1}
]"#,
    )?;
    cfg.check()?;
    let blocks = driver::plan(&mut cfg.devices[0]);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].unit, 7);
    assert_eq!(blocks[0].len, 2);
    cfg.devices[0].unit = 0;
    assert!(cfg.check().is_err());
    Ok(())
}

#[test]
fn events_work_on_every_kind_of_tag() -> Result<(), Failure> {
    for (kind, good) in [
        ("u16", "{name='a',when='ge',value=5,hysteresis=1.0}"),
        ("f32", "{name='a',when='eq',value=0.3}"),
        ("i16", "{name='a',when='change',value=2,record=true}"),
        ("bool", "{name='a',when='eq',value=false}"),
        ("bool", "{name='a',when='change',record=true}"),
        ("bool", "{name='a',when='bad',delay_ms=5000}"),
    ] {
        tag(kind, &format!("events=[{good}]"))?.check(125)?;
    }
    tag(
        "string",
        "words=2\nevents=[{name='a',when='ne',value='OK'}]",
    )?
    .check(125)?;
    for (kind, bad) in [
        ("bool", "{name='a',when='ge',value=1}"),
        ("u16", "{name='a',when='eq',value=true}"),
        ("u16", "{name='a',when='ge'}"),
        ("u16", "{name='hihi',when='bad'}"),
        ("u16", "{name=' ',when='bad'}"),
        ("u16", "{name='a',when='bad',value=1}"),
        ("u16", "{name='a',when='change',value=2}"),
        ("u16", "{name='a',when='change',value=0,record=true}"),
        ("u16", "{name='a',when='bad',pre_seconds=5}"),
        ("u16", "{name='a',when='bad'},{name='a',when='bad'}"),
    ] {
        let tag = tag(kind, &format!("events=[{bad}]"))?;
        assert!(tag.check(125).is_err(), "{bad}");
    }

    let now = Instant::now();
    let run = |kind: &str, rule: &str, samples: Vec<Value>| -> Result<Vec<bool>, Failure> {
        let tag = tag(kind, &format!("events=[{rule}]"))?;
        let mut state = alarm::RuleState::default();
        Ok(samples
            .into_iter()
            .enumerate()
            .map(|(i, v)| {
                let value = (!v.is_null()).then_some(&v);
                let time = now + Duration::from_secs(i as u64);
                tag.events[0].evaluate(&mut state, value, time)
            })
            .collect())
    };
    let change = "{name='a',when='change',value=2,record=true}";
    assert_eq!(
        run(
            "u16",
            change,
            vec![
                json!(1),
                json!(2),
                json!(3),
                json!(null),
                json!(4),
                json!(5)
            ]
        )?,
        [false, false, true, false, false, true]
    );
    assert_eq!(
        run(
            "f32",
            "{name='a',when='eq',value=0.3}",
            vec![json!(3. * 0.1), json!(null), json!(0.4)]
        )?,
        [true, false, true]
    );
    // A short interruption stays silent.
    assert_eq!(
        run(
            "bool",
            "{name='a',when='bad',delay_ms=2000}",
            vec![
                json!(null),
                json!(true),
                json!(null),
                json!(null),
                json!(null),
                json!(true)
            ]
        )?,
        [false, false, false, false, true, true]
    );
    Ok(())
}
