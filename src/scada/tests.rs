use super::tag::Kind;
use super::*;
use serde_json::{Value, json};

fn tag(kind: &str, extra: &str) -> Result<Tag, Failure> {
    Ok(toml::from_str(&format!(
        "id='a'\nunit=1\ntable='holding'\naddress=0\nkind='{kind}'\n{extra}"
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
fn groups_respect_unit_table_period_gap_and_limits() -> Result<(), Failure> {
    let mut d: Device = toml::from_str(
        r#"
id="line"
tcp="127.0.0.1:1502"
max_gap=1
max_registers=3
tags=[
 {id="b",unit=1,table="holding",address=2,kind="u16"},
 {id="a",unit=1,table="holding",address=0,kind="u16"},
 {id="c",unit=1,table="holding",address=3,kind="u16"},
 {id="d",unit=1,table="holding",address=6,kind="u16"},
 {id="e",unit=1,table="holding",address=7,kind="u16",period_ms=200},
 {id="f",unit=1,table="input",address=8,kind="u16"},
 {id="g",unit=2,table="input",address=9,kind="u16"}
]
"#,
    )?;
    let blocks = driver::plan(&mut d);
    assert_eq!(blocks.len(), 6);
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
    assert!(t.check(125, false).is_err());
    t.address = 0;
    assert!(t.check(1, false).is_err());
    t.unit = 255;
    assert!(t.check(125, true).is_err());
    assert!(tag("string", "")?.check(125, false).is_err());
    assert!(
        tag("u16", "alarm={lo=20.0,hi=10.0}")?
            .check(125, false)
            .is_err()
    );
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
        assert!(
            tag("u16", &format!("alarm={bad}"))?
                .check(125, false)
                .is_err()
        );
    }
    Ok(())
}
