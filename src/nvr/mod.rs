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
    pub name: Option<String>,
    #[serde(skip)]
    pub(crate) connection: Option<Connection>,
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
#[derive(serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Connection {
    pub url: String,
    pub user: Option<String>,
    pub password: Option<String>,
}
impl Connection {
    pub(crate) fn normalize(&mut self) -> Result<IpAddr, Failure> {
        let mut parsed = url::Url::parse(&self.url)?;
        if parsed.scheme() != "rtsp" || parsed.fragment().is_some() || parsed.port() == Some(0) {
            return Err("invalid RTSP URL".into());
        }
        let ip = parsed
            .host_str()
            .ok_or("missing camera IP")?
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()?;
        if !parsed.username().is_empty() || parsed.password().is_some() {
            if self.user.is_some() || self.password.is_some() || parsed.username().is_empty() {
                return Err("ambiguous camera credentials".into());
            }
            let decode = |s: &str| {
                percent_encoding::percent_decode_str(s)
                    .decode_utf8()
                    .map(|v| v.into_owned())
            };
            self.user = Some(decode(parsed.username())?);
            self.password = parsed.password().map(decode).transpose()?;
            parsed
                .set_password(None)
                .map_err(|_| "invalid RTSP password")?;
            parsed
                .set_username("")
                .map_err(|_| "invalid RTSP username")?;
            self.url = parsed.into();
        }
        Ok(ip)
    }
}
impl Camera {
    pub(crate) fn environment_connection(&self) -> Option<Connection> {
        let read = |key| std::env::var(format!("{}_{key}", self.prefix())).ok();
        Some(Connection {
            url: read("URL")?,
            user: read("USER"),
            password: read("PASSWORD"),
        })
    }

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

        if self.name.as_ref().is_some_and(|n| {
            n.trim().is_empty() || n.chars().count() > 100 || n.chars().any(char::is_control)
        }) || self.id.is_empty()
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
    pub(crate) fn validate(&self, url: &str) -> Result<(), Failure> {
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
    for mut camera in cameras {
        if camera.connection.is_none() {
            camera.connection = camera.environment_connection();
        }
        let url = camera
            .connection
            .as_ref()
            .map(|v| v.url.clone())
            .ok_or_else(|| format!("missing {}_URL", camera.prefix()))?;
        camera.validate(&url)?;
        if !sources.insert(url::Url::parse(&url)?) {
            return Err("duplicate upstream RTSP URL".into());
        }
        check_plugins()?;
        ready.push((camera, url));
    }
    Ok(ready)
}
fn check_plugins() -> Result<(), Failure> {
    gst::init()?;
    for plugin in [
        "rtspsrc",
        "queue",
        "splitmuxsink",
        "mp4mux",
        "filesink",
        "tee",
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

fn attach_video(
    src: &gst::Element,
    pad: &gst::Pad,
    codec: &str,
    prefix: &str,
    seconds: u32,
    live: &Live,
) -> Result<Option<crate::web::live::Publishing>, Failure> {
    let preview = if codec == "h264" {
        Some("")
    } else if ["avdec_h265", "x264enc", "videoconvert"]
        .iter()
        .all(|plugin| gst::ElementFactory::find(plugin).is_some())
    {
        Some(
            "avdec_h265 max-threads=2 ! videoconvert ! video/x-raw,format=I420 ! x264enc tune=zerolatency speed-preset=veryfast threads=2 key-int-max=30 ! video/x-h264,profile=constrained-baseline !",
        )
    } else {
        warn!("H.265 live encoder unavailable");
        None
    };
    let branch=preview.map(|convert|format!("t. ! queue name=gate leaky=downstream max-size-time=1000000000 ! {convert} rtph264pay name=live config-interval=-1 mtu=1200 ! fakesink sync=false async=false")).unwrap_or_default();
    let bin = gst::parse::bin_from_description(
        &format!(
            "queue name=input max-size-time=3000000000 ! rtp{codec}depay ! {codec}parse config-interval=-1 ! tee name=t ! queue ! splitmuxsink name=out {branch}"
        ),
        false,
    )?;
    let input = bin
        .by_name("input")
        .and_then(|queue| queue.static_pad("sink"))
        .ok_or("missing input queue")?;
    let inlet = gst::GhostPad::with_target(&input)?;
    bin.add_pad(&inlet)?;
    let publishing = if let Some(sink) = bin.by_name("live") {
        let publishing = live.publish()?;
        let tx = publishing.0.clone();
        if let Some(gate) = bin.by_name("gate") {
            let viewers = tx.clone();
            gate.static_pad("src")
                .ok_or("missing preview queue")?
                .add_probe(gst::PadProbeType::BUFFER, move |_, _| {
                    if viewers.receiver_count() == 0 {
                        gst::PadProbeReturn::Drop
                    } else {
                        gst::PadProbeReturn::Ok
                    }
                });
        }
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
    let out = bin.by_name("out").ok_or("missing sink")?;
    out.set_property("location", format!("{prefix}%08d.mp4.part"));
    out.set_property("max-size-time", u64::from(seconds) * 1_000_000_000);
    let pipeline = src
        .parent()
        .and_then(|p| p.downcast::<gst::Pipeline>().ok())
        .ok_or("missing pipeline")?;
    pipeline.add(&bin)?;
    pad.link(&inlet)?;
    bin.sync_state_with_parent()?;
    Ok(publishing)
}

fn session(
    c: &Camera,
    url: &str,
    db: &SqlitePool,
    stop: &mpsc::Receiver<()>,
    live: &Live,
) -> Result<(), Failure> {
    Handle::current().block_on(quarantine(db, &c.id))?;
    let transport = if c.udp { "udp" } else { "tcp" };
    let source_pipeline = gst::Pipeline::new();
    let src = gst::ElementFactory::make("rtspsrc")
        .property_from_str("protocols", transport)
        .property("latency", 250u32)
        .property("tcp-timeout", 10000000u64)
        .build()?;
    source_pipeline.add(&src)?;
    let pipeline = Pipeline(source_pipeline.upcast());
    src.set_property("location", url);
    if let Some(connection) = &c.connection {
        if let Some(user) = &connection.user {
            src.set_property("user-id", user);
        }
        if let Some(password) = &connection.password {
            src.set_property("user-pw", password);
        }
    }
    let dir = format!("{}/{}", crate::config::recording_dir(), c.id);
    std::fs::create_dir_all(&dir)?;
    let prefix = format!(
        "{dir}/{}-",
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    );
    let detected = std::sync::Arc::new(std::sync::OnceLock::new());
    let selected = detected.clone();
    let seconds = c.segment_seconds;
    let live = live.clone();
    src.connect_pad_added(move |src, pad| {
        let Some(caps) = pad.current_caps() else {
            return;
        };
        let Some(stream) = caps.structure(0) else {
            return;
        };
        if stream.get::<&str>("media").ok() != Some("video") {
            return;
        }
        let codec = match stream.get::<&str>("encoding-name") {
            Ok("H264") => "h264",
            Ok("H265") => "h265",
            _ => return,
        };
        selected.get_or_init(|| {
            let publishing = attach_video(src, pad, codec, &prefix, seconds, &live)
                .map_err(|_| {
                    gst::element_error!(
                        src,
                        gst::StreamError::Failed,
                        ("Cannot attach video pipeline")
                    );
                })
                .ok()
                .flatten();
            (codec, publishing)
        });
    });
    let bus = pipeline.0.bus().ok_or("missing bus")?;
    pipeline.0.set_state(gst::State::Playing)?;
    let mut deadline = Instant::now() + Duration::from_secs(30);
    let mut closing = false;
    let mut final_fragments: Vec<(String, i64)> = Vec::new();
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
            gst::MessageView::Eos(_) if closing => {
                // On Windows the final filesink handle can survive fragment-closed
                // until the pipeline leaves Playing. Release it before renaming.
                pipeline.0.set_state(gst::State::Null)?;
                for (path, utc) in final_fragments {
                    Handle::current().block_on(index(
                        db,
                        c,
                        &path,
                        utc,
                        false,
                        detected.get().ok_or("missing codec")?.0,
                    ))?;
                }
                return Ok(());
            }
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
                if closing && !opening {
                    final_fragments.push((path, utc));
                    continue;
                }
                if !closing {
                    deadline =
                        Instant::now() + Duration::from_secs(u64::from(c.segment_seconds) + 30);
                }
                Handle::current().block_on(index(
                    db,
                    c,
                    &path,
                    utc,
                    opening,
                    detected.get().ok_or("missing codec")?.0,
                ))?;
            }
            _ => {}
        }
    }
}

// SQLite permits a single writer. Queue only the short recording mutations
// in FIFO order, leaving pool connections available to readers and SCADA.
static INDEX_WRITER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn finalize_fragment(path: &str, final_path: &str) -> std::io::Result<()> {
    // Windows can briefly retain the sink handle after fragment-closed.
    #[cfg(windows)]
    for delay_ms in [5, 10, 20, 40, 80, 160] {
        match tokio::fs::rename(path, final_path).await {
            Err(error) if error.raw_os_error() == Some(32) => {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
            result => return result,
        }
    }
    tokio::fs::rename(path, final_path).await
}

async fn index(
    db: &SqlitePool,
    c: &Camera,
    path: &str,
    utc: i64,
    opening: bool,
    codec: &str,
) -> Result<(), Failure> {
    let begin = Instant::now();
    if opening {
        let _writer = INDEX_WRITER.lock().await;
        sqlx::query("INSERT INTO recordings(camera_id,start_utc_ms,codec,path,status) VALUES(?,?,?,?,'writing')").bind(&c.id).bind(utc).bind(codec).bind(path).execute(db).await?;
    } else {
        let final_path = path.strip_suffix(".part").ok_or("invalid fragment path")?;
        let size = i64::try_from(tokio::fs::metadata(Path::new(path)).await?.len())?;
        if size == 0 {
            return Err("empty fragment".into());
        }
        finalize_fragment(path, final_path).await?;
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
    #[test]
    fn rtsp_credentials_are_removed_before_streaming() -> Result<(), Failure> {
        let mut connection = Connection {
            url: "rtsp://op%40site:p%40ss%3A%23%2F@[::1]:8554/live?stream=2".into(),
            user: None,
            password: None,
        };
        assert_eq!(
            connection.normalize()?,
            IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)
        );
        assert_eq!(connection.url, "rtsp://[::1]:8554/live?stream=2");
        assert_eq!(connection.user.as_deref(), Some("op@site"));
        assert_eq!(connection.password.as_deref(), Some("p@ss:#/"));
        Ok(())
    }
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
        index(&db, &c, path, 100, true, "h264").await?;
        index(&db, &c, path, 200, false, "h264").await?;
        assert!(dir.path().join("one.mp4").exists());
        index(&db, &c, "two.mp4.part", 200, true, "h264").await?;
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
