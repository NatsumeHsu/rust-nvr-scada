use super::tag::Kind;
use super::*;
use serde_json::{Value, json};
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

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
    assert!(crate::config::Config::parse(include_str!("../../tests/scada.toml")).is_ok());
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
                tag.events[0].evaluate(&mut state, value, &Board::default(), time)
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

#[test]
fn a_signal_that_switches_raises_an_event() -> Result<(), Failure> {
    for (kind, good) in [
        ("bool", "{name='a',when='rise'}"),
        ("u16", "{name='a',when='fall',record=true,delay_ms=5}"),
    ] {
        tag(kind, &format!("events=[{good}]"))?.check(125)?;
    }
    for (kind, bad) in [
        ("bool", "{name='a',when='rise',value=true}"),
        ("u16", "{name='a',when='fall',hysteresis=1.0}"),
        ("string", "{name='a',when='rise'}"),
    ] {
        let words = if kind == "string" { "words=2\n" } else { "" };
        let tag = tag(kind, &format!("{words}events=[{bad}]"))?;
        assert!(tag.check(125).is_err(), "{bad}");
    }
    let now = Instant::now();
    // Tells after each sample whether the event is active. 9 stands for no value.
    let run = |kind: &str, rule: &str, open: bool, samples: &[i64]| -> Result<Vec<u8>, Failure> {
        let tag = tag(kind, &format!("events=[{{name='a',{rule}}}]"))?;
        let mut state = alarm::RuleState::default();
        state.state.active = open;
        Ok(samples
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let value = if kind == "bool" {
                    json!(*v == 1)
                } else {
                    json!(*v as f64)
                };
                let time = now + Duration::from_secs(i as u64);
                let value = (*v != 9).then_some(&value);
                let before = state.state.active;
                let moved = tag.events[0].evaluate(&mut state, value, &Board::default(), time);
                assert_eq!(moved, state.state.active != before);
                u8::from(state.state.active)
            })
            .collect())
    };
    let (rise, fall) = ("when='rise'", "when='fall'");
    // What is found at the start is not a change.
    assert_eq!(
        run("bool", rise, false, &[1, 1, 0, 1, 1, 0])?,
        [0, 0, 0, 1, 1, 0]
    );
    assert_eq!(run("bool", fall, false, &[0, 1, 0, 0, 1])?, [0, 0, 1, 1, 0]);
    // A change counts although the connection was lost meanwhile.
    assert_eq!(
        run("bool", rise, false, &[0, 9, 1, 9, 1, 0])?,
        [0, 0, 1, 1, 1, 0]
    );
    // An event that was open before a restart stays so until the signal is back.
    assert_eq!(run("bool", rise, true, &[1, 1, 0])?, [1, 1, 0]);
    assert_eq!(run("bool", rise, true, &[0, 0])?, [0, 0]);
    // With a delay, the signal has to stay.
    let slow = "when='rise',delay_ms=2000";
    assert_eq!(
        run("bool", slow, false, &[0, 1, 0, 1, 1, 1])?,
        [0, 0, 0, 0, 0, 1]
    );
    assert_eq!(run("u16", rise, false, &[0, 5, 2, 0, 1])?, [0, 1, 1, 0, 1]);
    Ok(())
}

fn parsed(text: &str) -> Result<Config, Failure> {
    Ok(crate::config::Config::parse(text)?.scada)
}

#[test]
fn points_that_are_missing_are_named() {
    let base = "
[[scada.devices]]
id='1'
name='Tank'
tcp='127.0.0.1:1'
tags=[{id='2',name='Level',table='holding',address=0,kind='u16'},{id='3',table='coil',address=0,kind='bool'},
      {id='4',table='holding',address=9,kind='string',words=2}]
[[scada.parameters]]
id='7'
name='Limit'
kind='number'
value=80
max=100
";
    assert!(parsed(base).is_ok());
    let variable = |id: &str, formula: &str| {
        format!(
            "[[scada.variables]]\nid='{id}'\nname='V{id}'\nkind='number'\nformula='{formula}'\n"
        )
    };
    let good = [
        variable("9", "{var/8} + 1"),
        variable("8", "{1/2} * {1/3} + {par/7}"),
    ]
    .concat();
    let config = parsed(&format!("{base}{good}")).unwrap();
    let order = variable::plan(&config.variables).unwrap();
    assert_eq!([order[0].0.as_str(), order[1].0.as_str()], ["8", "9"]);
    for (more, why) in [
        (variable("8", "{1/9}"), "1/9 不存在"),
        (variable("8", "{1/4}"), "不是數值"),
        (variable("8", "1 +"), "變數「V8」的公式第 4 個字"),
        (variable("8", "{var/8}"), "互相引用"),
        ([variable("8", "{var/9}"), variable("9", "{var/8}")].concat(), "互相引用"),
        ("[[scada.devices]]\nid='par'\ntcp='127.0.0.1:1'\ntags=[]".into(), "不可使用 par"),
        ("[[scada.parameters]]\nid='8'\nname='P'\nkind='number'\nvalue=5\nmin=6".into(), "不可小於 6"),
        ("[[scada.parameters]]\nid='8'\nname='P'\nkind='bool'\nvalue=5".into(), "必須是開關"),
        ("[[scada.variables]]\nid='8'\nname='V'\nkind='number'\nformula='1'\nevents=[{name='a',when='ge',value='{1/3}'}]".into(), "類型不同"),
        ("[[scada.variables]]\nid='8'\nname='V'\nkind='number'\nformula='1'\ntemplates=[{id='1'}]".into(), "找不到事件模板 1"),
    ] {
        let Err(error) = parsed(&format!("{base}{more}")) else {
            panic!("accepted {more}");
        };
        assert!(error.to_string().contains(why), "{error}");
    }
}

#[tokio::test]
async fn variables_parameters_and_templates_work_together() -> Result<(), Failure> {
    let tmp = tempfile::tempdir()?;
    let db = crate::storage::open(tmp.path().join("t.db").to_str().ok_or("path")?).await?;
    let text = "
[[scada.templates]]
id='1'
name='Too high'
kind='number'
events=[{name='{點位} high',when='ge',value='{limit=1000}',hysteresis=5}]
[[scada.parameters]]
id='1'
name='Level'
kind='number'
value=10
[[scada.parameters]]
id='2'
name='Limit'
kind='number'
value=30
[[scada.parameters]]
id='5'
name='Auto'
kind='bool'
value=false
events=[{name='on',when='rise',record=true}]
[[scada.variables]]
id='3'
name='Double'
kind='number'
formula='{par/1} * 2'
templates=[{id='1',values={limit='{par/2}'}}]
[[scada.variables]]
id='4'
name='Full'
kind='bool'
formula='{var/3} >= {par/2}'
";
    let with = |level: &str, limit: &str, auto: &str| {
        let text = text.replace("value=10\n", &format!("value={level}\n"));
        let text = text.replace("value=30\n", &format!("value={limit}\n"));
        parsed(&text.replace("value=false", &format!("value={auto}")))
    };
    let mut service = start(with("10", "30", "false")?, db.clone()).await?;
    let now = "SELECT device||'/'||tag||'='||value_json||' '||quality FROM tag_current ORDER BY 1";
    let events =
        "SELECT device||'/'||tag||' '||level||' '||(cleared_ms IS NULL) FROM alarms ORDER BY id";
    let wait = async |sql: &'static str, wanted: &[String]| -> Result<(), Failure> {
        let mut found: Vec<String> = Vec::new();
        for _ in 0..100 {
            found = sqlx::query_scalar(sql).fetch_all(&db).await?;
            if found == wanted {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        Err(format!("{found:?} instead of {wanted:?}").into())
    };
    let values = |list: [&str; 5]| {
        let ids = ["par/1", "par/2", "par/5", "var/3", "var/4"];
        [0, 1, 2, 3, 4].map(|i| format!("{}={} Good", ids[i], list[i]))
    };
    let raised = |open: u8| ["par/5 on 1".to_owned(), format!("var/3 Double high {open}")];
    wait(now, &values(["10", "30", "false", "20.0", "false"])).await?;
    wait(events, &[]).await?;
    service.set(&with("20", "30", "true")?);
    wait(now, &values(["20", "30", "true", "40.0", "true"])).await?;
    wait(events, &raised(1)).await?;
    // The limit is a parameter too. The event ends 5 below it.
    service.set(&with("20", "44", "true")?);
    wait(now, &values(["20", "44", "true", "40.0", "false"])).await?;
    wait(events, &raised(1)).await?;
    service.set(&with("20", "46", "true")?);
    wait(events, &raised(0)).await?;
    // Another formula, and a parameter that nobody needs any more.
    let other = text
        .replace("* 2", "* 3")
        .replace("value=10\n", "value=20\n");
    let (first, rest) = other
        .split_once("[[scada.parameters]]\nid='5'")
        .ok_or("text")?;
    let (_, rest) = rest.split_once("[[scada.variables]]").ok_or("text")?;
    service
        .apply(parsed(&format!("{first}[[scada.variables]]{rest}"))?)
        .await?;
    let ids = ["par/1=20", "par/2=30", "var/3=60.0", "var/4=true"];
    wait(now, &ids.map(|v| format!("{v} Good"))).await?;
    // The event of the variable goes on with its condition, that of the parameter is over.
    let list = [&raised(0)[..], &["var/3 Double high 1".to_owned()]].concat();
    wait(
        events,
        &list
            .iter()
            .map(|e| e.replace("on 1", "on 0"))
            .collect::<Vec<_>>(),
    )
    .await?;
    service.shutdown().await?;
    db.close().await;
    Ok(())
}

/// A PLC with holding registers only. Counts how often somebody connects.
#[derive(Clone)]
struct Plc {
    address: SocketAddr,
    registers: Arc<Mutex<[u16; 8]>>,
    connections: Arc<AtomicUsize>,
}
impl Plc {
    async fn new(answers: bool) -> Result<Self, Failure> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let plc = Self {
            address: listener.local_addr()?,
            registers: Default::default(),
            connections: Default::default(),
        };
        let me = plc.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                me.connections.fetch_add(1, Ordering::SeqCst);
                let registers = me.registers.clone();
                tokio::spawn(async move {
                    let mut ask = [0u8; 12];
                    while socket.read_exact(&mut ask).await.is_ok() {
                        let start = usize::from(ask[9]);
                        let bytes: Vec<u8> = registers.lock().unwrap()[start..]
                            .iter()
                            .take(usize::from(ask[11]))
                            .flat_map(|r| r.to_be_bytes())
                            .collect();
                        let mut answer = ask[..4].to_vec();
                        answer.extend([
                            0,
                            3 + bytes.len() as u8,
                            ask[6],
                            ask[7],
                            bytes.len() as u8,
                        ]);
                        answer.extend(bytes);
                        if answers && socket.write_all(&answer).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });
        Ok(plc)
    }
    fn set(&self, at: usize, value: u16) {
        self.registers.lock().unwrap()[at] = value;
    }
    fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

#[tokio::test]
async fn other_settings_count_while_the_service_runs() -> Result<(), Failure> {
    let tmp = tempfile::tempdir()?;
    let db = crate::storage::open(tmp.path().join("t.db").to_str().ok_or("path")?).await?;
    let (a, b) = (Plc::new(true).await?, Plc::new(true).await?);
    let device = |id: &str, plc: &Plc, tags: &str| {
        let line = format!("tcp='{}'\nperiod_ms=40\ntimeout_ms=500", plc.address);
        format!("[[scada.devices]]\nid='{id}'\n{line}\ntags=[{tags}]\n")
    };
    let tag = |id: u8, more: &str| {
        format!("{{id='{id}',table='holding',address={id},kind='u16',scale=1.0{more}}},")
    };
    let wait = async |sql: &'static str, wanted: &[&str]| -> Result<(), Failure> {
        let mut found: Vec<String> = Vec::new();
        for _ in 0..100 {
            found = sqlx::query_scalar(sql).fetch_all(&db).await?;
            if found == wanted {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        Err(format!("{found:?} instead of {wanted:?}").into())
    };
    let now = "SELECT device||'/'||tag||'='||coalesce(value_json,'-') FROM tag_current ORDER BY 1";
    let events = "SELECT tag||' '||level||' '||(cleared_ms IS NULL) FROM alarms ORDER BY id";
    a.set(1, 90);
    b.set(1, 7);
    let full = ",alarm={hi=80},events=[{name='full',when='ge',value=50}]";
    let first = tag(1, full);
    let plcs = |tags: &str| parsed(&[device("a", &a, tags), device("b", &b, &tag(1, ""))].concat());
    let mut service = start(plcs(&first)?, db.clone()).await?;
    wait(now, &["a/1=90.0", "b/1=7.0"]).await?;
    wait(events, &["1 HI 1", "1 full 1"]).await?;

    // One more point needs no new connection, and repeats no event.
    a.set(2, 5);
    service
        .apply(plcs(&[first.clone(), tag(2, "")].concat())?)
        .await?;
    wait(now, &["a/1=90.0", "a/2=5.0", "b/1=7.0"]).await?;
    wait(events, &["1 HI 1", "1 full 1"]).await?;
    // Nothing is read with the former settings once the others were applied.
    let half = first
        .replace("scale=1.0", "scale=0.5")
        .replace("hi=80", "hi=40");
    service.apply(plcs(&half)?).await?;
    assert_eq!(service.board.get("a/2"), None);
    assert!([None, Some(json!(45.0))].contains(&service.board.get("a/1")));
    wait(now, &["a/1=45.0", "b/1=7.0"]).await?;
    wait(events, &["1 HI 1", "1 full 0"]).await?;
    // What no longer has a condition is over. A new one starts on its own.
    let other = ",events=[{name='high',when='ge',value=50}]";
    service.apply(plcs(&tag(1, other))?).await?;
    wait(events, &["1 HI 0", "1 full 0", "1 high 1"]).await?;
    assert_eq!((a.connections(), b.connections()), (1, 1));

    // The same PLC at another address, and one that is gone.
    service
        .apply(parsed(&device("a", &b, &tag(1, other)))?)
        .await?;
    wait(now, &["a/1=7.0"]).await?;
    wait(events, &["1 HI 0", "1 full 0", "1 high 0"]).await?;
    assert_eq!((a.connections(), b.connections()), (1, 2));
    service.apply(parsed("")?).await?;
    wait(now, &[]).await?;
    assert!(service.pollers.is_empty());

    // A PLC that never answers does not hold up the others for its whole timeout.
    let mute = Plc::new(false).await?;
    let slow = |tags: &str| {
        let slow = device("m", &mute, tags).replace("timeout_ms=500", "timeout_ms=60000");
        parsed(&[slow, device("a", &a, tags)].concat())
    };
    service.apply(slow(&tag(1, ""))?).await?;
    wait(now, &["a/1=90.0"]).await?;
    let began = Instant::now();
    service.apply(slow(&tag(2, ""))?).await?;
    assert!(began.elapsed() < Duration::from_secs(4));
    wait(now, &["a/2=5.0"]).await?;
    for _ in 0..50 {
        if mute.connections() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!((a.connections(), mute.connections()), (2, 2));
    service.shutdown().await?;
    db.close().await;
    Ok(())
}
