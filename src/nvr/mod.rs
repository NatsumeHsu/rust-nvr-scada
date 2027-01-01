pub mod archive;
use crate::{Failure, web::live::Live};
use gstreamer::{self as gst, prelude::*};
use serde::Deserialize;
use sqlx::SqlitePool;
use std::{
    net::IpAddr,
    path::Path,
    sync::mpsc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::runtime::Handle;
use tracing::{info, warn};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Camera {
    pub id: String,
    env_prefix: Option<String>,
    allowed_ip: IpAddr,
    #[serde(default = "segment")]
    segment_seconds: u32,
    #[serde(default)]
    udp: bool,
    #[serde(default)]
    h265: bool,
}
fn segment() -> u32 {
    60
}
impl Camera {
    fn prefix(&self) -> &str {
        self.env_prefix.as_deref().unwrap_or("NVR_RTSP")
    }
    pub fn check(&self) -> Result<(), Failure> {
        if self.prefix().is_empty()
            || !self
                .prefix()
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err("invalid camera environment prefix".into());
        }

        if self.id.is_empty()
            || self.id.len() > 64
            || !self
                .id
                .bytes()
                .all(|x| x.is_ascii_alphanumeric() || x == b'-' || x == b'_')
            || !(1..=3600).contains(&self.segment_seconds)
        {
            return Err("invalid camera ID or segment duration".into());
        }
        Ok(())
    }
    fn validate(&self, url: &str) -> Result<(), Failure> {
        self.check()?;
        let parsed = url::Url::parse(url)?;
        if parsed.scheme() != "rtsp"
            || parsed
                .host_str()
                .and_then(|s| s.trim_matches(['[', ']']).parse::<IpAddr>().ok())
                != Some(self.allowed_ip)
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.fragment().is_some()
        {
            return Err("RTSP must use the configured IP without embedded credentials".into());
        }
        Ok(())
    }
    fn codec(&self) -> &'static str {
        if self.h265 { "h265" } else { "h264" }
    }
}
fn now() -> Result<i64, Failure> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}
pub type Worker = (mpsc::Sender<()>, tokio::task::JoinHandle<()>);
pub fn prepare(cameras: Vec<Camera>) -> Result<Vec<(Camera, String)>, Failure> {
    let mut sources = std::collections::HashSet::new();
    let mut ready = Vec::new();
    for camera in cameras {
        let url = std::env::var(format!("{}_URL", camera.prefix()))
            .map_err(|_| format!("missing {}_URL", camera.prefix()))?;
        camera.validate(&url)?;
        if !sources.insert(url::Url::parse(&url)?) {
            return Err("duplicate upstream RTSP URL".into());
        }
        check_plugins(&camera)?;
        ready.push((camera, url));
    }
    Ok(ready)
}
fn check_plugins(camera: &Camera) -> Result<(), Failure> {
    gst::init()?;
    let codec = camera.codec();
    for plugin in [
        "rtspsrc",
        "queue",
        "splitmuxsink",
        "mp4mux",
        "filesink",
        &format!("rtp{codec}depay"),
        &format!("{codec}parse"),
    ] {
        if gst::ElementFactory::find(plugin).is_none() {
            return Err(format!("missing GStreamer plugin {plugin}").into());
        }
    }
    Ok(())
}
pub fn start(camera: Camera, url: String, db: SqlitePool, live: Live) -> Worker {
    let (tx, rx) = mpsc::channel();
    let task = tokio::task::spawn_blocking(move || {
        let mut delay = 1;
        loop {
            let begin = Instant::now();
            if let Err(error) = session(&camera, &url, &db, &rx, &live) {
                if begin.elapsed() > Duration::from_secs(120) {
                    delay = 1
                }
                warn!(camera=%camera.id,%error,delay,"recording gap, retrying");
                if !matches!(
                    rx.recv_timeout(Duration::from_secs(delay)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    break;
                }
                delay = (delay * 2).min(60);
            } else {
                break;
            }
        }
    });
    (tx, task)
}

struct Pipeline(gst::Element);
impl Drop for Pipeline {
    fn drop(&mut self) {
        let _ = self.0.set_state(gst::State::Null);
    }
}

fn session(
    c: &Camera,
    url: &str,
    db: &SqlitePool,
    stop: &mpsc::Receiver<()>,
    live: &Live,
) -> Result<(), Failure> {
    Handle::current().block_on(quarantine(db, &c.id))?;
    let codec = c.codec();
    let transport = if c.udp { "udp" } else { "tcp" };
    let branch = if c.h265 {
        ""
    } else {
        "t. ! queue leaky=downstream max-size-time=1000000000 ! rtph264pay name=live config-interval=-1 mtu=1200 ! fakesink sync=false async=false"
    };
    let pipeline = Pipeline(gst::parse::launch(&format!(
        "rtspsrc name=src protocols={transport} latency=250 tcp-timeout=10000000 ! application/x-rtp,media=video,encoding-name={} ! queue max-size-time=3000000000 ! rtp{codec}depay ! {codec}parse config-interval=-1 ! tee name=t ! queue ! splitmuxsink name=out {branch}",
        codec.to_uppercase()
    ))?);
    let bin = pipeline
        .0
        .downcast_ref::<gst::Bin>()
        .ok_or("missing pipeline")?;
    let _publishing = if let Some(sink) = bin.by_name("live") {
        let publishing = live.publish()?;
        let tx = publishing.0.clone();
        let pad = sink.static_pad("src").ok_or("missing live pad")?;
        pad.add_probe(
            gst::PadProbeType::BUFFER | gst::PadProbeType::BUFFER_LIST,
            move |_, probe| {
                if tx.receiver_count() > 0 {
                    let send = |buffer: &gst::BufferRef| {
                        if let Ok(data) = buffer.map_readable() {
                            let _ = tx.send(axum::body::Bytes::copy_from_slice(data.as_slice()));
                        }
                    };
                    if let Some(buffer) = probe.buffer() {
                        send(buffer)
                    }
                    if let Some(list) = probe.buffer_list() {
                        for buffer in list.iter() {
                            send(buffer)
                        }
                    }
                }
                gst::PadProbeReturn::Ok
            },
        );
        Some(publishing)
    } else {
        None
    };
    let src = bin.by_name("src").ok_or("missing source")?;
    src.set_property("location", url);
    for (name, key) in [("user-id", "USER"), ("user-pw", "PASSWORD")] {
        if let Ok(value) = std::env::var(format!("{}_{key}", c.prefix())) {
            src.set_property(name, value)
        }
    }
    let dir = format!("recordings/{}", c.id);
    std::fs::create_dir_all(&dir)?;
    let prefix = format!(
        "{dir}/{}-",
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    );
    let out = bin.by_name("out").ok_or("missing sink")?;
    out.set_property("location", format!("{prefix}%08d.mp4.part"));
    out.set_property(
        "max-size-time",
        u64::from(c.segment_seconds) * 1_000_000_000,
    );
    let bus = pipeline.0.bus().ok_or("missing bus")?;
    pipeline.0.set_state(gst::State::Playing)?;
    let mut deadline = Instant::now() + Duration::from_secs(30);
    let mut closing = false;
    let mut anchor = None;
    loop {
        if !closing && !matches!(stop.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            closing = true;
            deadline = Instant::now() + Duration::from_secs(5);
            pipeline.0.send_event(gst::event::Eos::new());
        }
        if Instant::now() > deadline {
            return Err("fragment timeout".into());
        }
        let Some(msg) = bus.timed_pop(gst::ClockTime::from_mseconds(200)) else {
            continue;
        };
        match msg.view() {
            gst::MessageView::Error(_) => return Err("GStreamer stream or storage error".into()),
            gst::MessageView::Eos(_) if closing => return Ok(()),
            gst::MessageView::Eos(_) => return Err("unexpected end of stream".into()),
            gst::MessageView::Element(e) => {
                let Some(s) = e.structure() else { continue };
                let opening = match s.name().as_str() {
                    "splitmuxsink-fragment-opened" => true,
                    "splitmuxsink-fragment-closed" => false,
                    _ => continue,
                };
                let path = s.get::<String>("location")?;
                let elapsed = i64::try_from(s.get::<u64>("running-time")? / 1_000_000)?;
                let utc = *anchor.get_or_insert(now()? - elapsed) + elapsed;
                deadline = Instant::now() + Duration::from_secs(u64::from(c.segment_seconds) + 30);
                Handle::current().block_on(index(db, c, &path, utc, opening))?;
            }
            _ => {}
        }
    }
}

// SQLite permits a single writer. Queue only the short recording mutations
// in FIFO order, leaving pool connections available to readers and SCADA.
static INDEX_WRITER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn index(
    db: &SqlitePool,
    c: &Camera,
    path: &str,
    utc: i64,
    opening: bool,
) -> Result<(), Failure> {
    let begin = Instant::now();
    if opening {
        let _writer = INDEX_WRITER.lock().await;
        sqlx::query("INSERT INTO recordings(camera_id,start_utc_ms,codec,path,status) VALUES(?,?,?,?,'writing')").bind(&c.id).bind(utc).bind(c.codec()).bind(path).execute(db).await?;
    } else {
        let final_path = path.strip_suffix(".part").ok_or("invalid fragment path")?;
        let size = i64::try_from(tokio::fs::metadata(Path::new(path)).await?.len())?;
        if size == 0 {
            return Err("empty fragment".into());
        }
        tokio::fs::rename(path, final_path).await?;
        let _writer = INDEX_WRITER.lock().await;
        let result=sqlx::query("UPDATE recordings SET path=?,end_utc_ms=?,size_bytes=?,status='complete' WHERE path=? AND status='writing'").bind(final_path).bind(utc).bind(size).bind(path).execute(db).await?;
        if result.rows_affected() != 1 {
            return Err("missing index entry".into());
        }
    }
    let index_us = begin.elapsed().as_micros() as u64;
    if index_us >= 1_000_000 {
        warn!(camera=%c.id, opening, index_us, "slow recording index operation");
    } else {
        info!(camera=%c.id, opening, index_us, "recording index updated");
    }
    Ok(())
}

async fn quarantine(db: &SqlitePool, id: &str) -> Result<(), Failure> {
    let _writer = INDEX_WRITER.lock().await;
    let count = sqlx::query(
        "UPDATE recordings SET status='quarantined' WHERE camera_id=? AND status='writing'",
    )
    .bind(id)
    .execute(db)
    .await?
    .rows_affected();
    if count > 0 {
        warn!(camera = id, count, "unfinished fragments quarantined")
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn camera_and_recording_lifecycle() -> Result<(), Failure> {
        let c: Camera = toml::from_str("id='test'\nallowed_ip='127.0.0.1'")?;
        assert_eq!(c.segment_seconds, 60);
        c.validate("rtsp://127.0.0.1:8554/test")?;
        for url in [
            "rtsp://127.0.0.2",
            "http://127.0.0.1",
            "rtsp://user@127.0.0.1",
        ] {
            assert!(c.validate(url).is_err())
        }
        let dir = tempfile::tempdir()?;
        let db = crate::storage::open(dir.path().join("test.db").to_str().ok_or("path")?).await?;
        let part = dir.path().join("one.mp4.part");
        let path = part.to_str().ok_or("path")?;
        tokio::fs::write(path, b"test").await?;
        index(&db, &c, path, 100, true).await?;
        index(&db, &c, path, 200, false).await?;
        assert!(dir.path().join("one.mp4").exists());
        index(&db, &c, "two.mp4.part", 200, true).await?;
        quarantine(&db, &c.id).await?;
        let rows: Vec<(String, i64)> =
            sqlx::query_as("SELECT status,size_bytes FROM recordings ORDER BY id")
                .fetch_all(&db)
                .await?;
        assert_eq!(
            rows,
            vec![("complete".into(), 4), ("quarantined".into(), 0)]
        );
        db.close().await;
        Ok(())
    }
}
