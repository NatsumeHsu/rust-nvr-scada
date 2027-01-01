pub mod archive;
use crate::{
    Failure,
    web::live::{Live, Streams},
};
use gstreamer::{self as gst, prelude::*};
use serde::Deserialize;
use sqlx::SqlitePool;
use std::{
    collections::HashMap,
    net::IpAddr,
    path::Path,
    sync::{Arc, mpsc},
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
#[derive(serde::Serialize, Deserialize, PartialEq)]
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
    /// Whether the recording that is under way can go on with the other settings.
    fn records_like(&self, other: &Self) -> bool {
        (&self.connection, self.segment_seconds, self.udp)
            == (&other.connection, other.segment_seconds, other.udp)
    }
}
fn now() -> Result<i64, Failure> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}
type Worker = (mpsc::Sender<()>, tokio::task::JoinHandle<()>);

/// Waits until these workers have closed their files.
async fn finish(workers: impl Iterator<Item = Worker>) {
    // Disconnect every receiver before joining. A failed final flush must
    // still see shutdown when the worker checks its reconnect timer.
    let (senders, tasks): (Vec<_>, Vec<_>) = workers.unzip();
    drop(senders);
    for task in tasks {
        if let Err(error) = task.await {
            tracing::error!(%error, "camera worker failed");
        }
    }
}

/// Records all cameras, and looks after their files.
pub struct Recorder {
    db: SqlitePool,
    streams: Streams,
    cameras: HashMap<String, (Arc<Camera>, Worker)>,
    archive: Option<archive::Archive>,
}
impl Recorder {
    pub fn new(db: SqlitePool) -> Self {
        Self {
            db,
            streams: Streams::default(),
            cameras: HashMap::new(),
            archive: None,
        }
    }
    pub fn streams(&self) -> Streams {
        self.streams.clone()
    }

    /// Changes over to other cameras. The others go on without a gap.
    pub async fn apply(
        &mut self,
        cameras: Vec<Camera>,
        policy: archive::Policy,
    ) -> Result<(), Failure> {
        let ready = prepare(cameras)?;
        let ended: Vec<String> = self
            .cameras
            .iter()
            .filter(|(_, (old, _))| {
                !ready
                    .iter()
                    .any(|(new, _)| new.id == old.id && new.records_like(old))
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in &ended {
            if !ready.iter().any(|(camera, _)| camera.id == *id) {
                self.streams.close(id);
            }
        }
        let ended = ended.iter().filter_map(|id| self.cameras.remove(id));
        finish(ended.map(|(_, worker)| worker)).await;

        if ready.is_empty() {
            return match self.archive.take() {
                Some(archive) => archive.close().await,
                None => Ok(()),
            };
        }
        let archive = match &mut self.archive {
            Some(archive) => {
                archive.follow(policy);
                archive
            }
            none => none.insert(archive::open(self.db.clone(), policy).await?),
        };
        let mut result = Ok(());
        for (camera, url) in ready {
            if self.cameras.contains_key(&camera.id) {
                continue;
            }
            // One camera with a problem does not keep the others from recording.
            if let Err(error) = archive.admit(&camera).await {
                self.streams.close(&camera.id);
                result = Err(format!("camera {}: {error}", camera.id).into());
                continue;
            }
            let (id, camera) = (camera.id.clone(), Arc::new(camera));
            let live = self.streams.open(&id);
            let worker = start(camera.clone(), url, self.db.clone(), live);
            self.cameras.insert(id, (camera, worker));
        }
        result
    }

    pub async fn shutdown(self) -> Result<(), Failure> {
        finish(self.cameras.into_values().map(|(_, worker)| worker)).await;
        match self.archive {
            Some(archive) => archive.close().await,
            None => Ok(()),
        }
    }
}

fn prepare(cameras: Vec<Camera>) -> Result<Vec<(Camera, String)>, Failure> {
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
fn start(camera: Arc<Camera>, url: String, db: SqlitePool, live: Live) -> Worker {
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
                if let Err(error) = Handle::current().block_on(archive::salvage(&db, &camera.id)) {
                    warn!(camera=%camera.id,%error,"interrupted recording not recovered");
                }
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

/// Writes files that stay readable up to the last second when they are cut off,
/// by a crash or a power failure. Closing one still makes an ordinary MP4.
fn file_writer() -> Result<gst::Element, Failure> {
    let mux = gst::ElementFactory::make("mp4mux").build()?;
    // Before GStreamer 1.20 such files would stay in pieces.
    if mux.has_property("fragment-mode") {
        mux.set_property("fragment-duration", 1000u32);
        mux.set_property_from_str("fragment-mode", "first-moov-then-finalise");
    }
    let file = gst::ElementFactory::make("filesink")
        .property_from_str("buffer-mode", "unbuffered")
        .build()?;
    // These only count until the first pad is requested.
    Ok(gst::ElementFactory::make("splitmuxsink")
        .property("muxer", &mux)
        .property("sink", &file)
        .build()?)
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
            "queue name=input max-size-time=3000000000 ! rtp{codec}depay ! {codec}parse config-interval=-1 ! tee name=t ! queue name=store {branch}"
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
    let out = file_writer()?;
    bin.add(&out)?;
    bin.by_name("store")
        .ok_or("missing recording queue")?
        .link_pads(Some("src"), &out, Some("video"))?;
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
    let mut failure: Option<Failure> = None;
    let mut final_fragments: Vec<(String, i64)> = Vec::new();
    let mut anchor = None;
    // Whatever ends the session, the file that is open gets the chance to be closed.
    // Without a stream there is none.
    let close = || {
        detected.get().map(|_| {
            pipeline.0.send_event(gst::event::Eos::new());
            Instant::now() + Duration::from_secs(5)
        })
    };
    loop {
        if !closing && !matches!(stop.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            closing = true;
            let Some(limit) = close() else { break };
            deadline = limit;
        }
        if Instant::now() > deadline {
            failure.get_or_insert_with(|| "fragment timeout".into());
            if closing {
                break;
            }
            closing = true;
            let Some(limit) = close() else { break };
            deadline = limit;
        }
        let Some(msg) = bus.timed_pop(gst::ClockTime::from_mseconds(200)) else {
            continue;
        };
        match msg.view() {
            gst::MessageView::Error(_) if !closing => {
                failure = Some("GStreamer stream or storage error".into());
                closing = true;
                let Some(limit) = close() else { break };
                deadline = limit;
            }
            gst::MessageView::Eos(_) => {
                if !closing {
                    failure = Some("unexpected end of stream".into());
                }
                break;
            }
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
                let codec = detected.get().ok_or("missing codec")?.0;
                let indexed = Handle::current().block_on(index(db, c, &path, utc, opening, codec));
                match indexed {
                    Err(error) if !opening && in_use(&error) => final_fragments.push((path, utc)),
                    other => other?,
                }
            }
            _ => {}
        }
    }
    // On Windows the final filesink handle can survive fragment-closed until the
    // pipeline leaves Playing. Release it before renaming.
    pipeline.0.set_state(gst::State::Null)?;
    for (path, utc) in final_fragments {
        let codec = detected.get().ok_or("missing codec")?.0;
        Handle::current().block_on(index(db, c, &path, utc, false, codec))?;
    }
    failure.map_or(Ok(()), Err)
}

/// Whether Windows refused because a handle to the file is still open.
fn in_use(error: &Failure) -> bool {
    let code = error
        .downcast_ref::<std::io::Error>()
        .and_then(std::io::Error::raw_os_error);
    cfg!(windows) && code == Some(32)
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

/// Sets aside what was not closed, and returns the files.
async fn quarantine(db: &SqlitePool, id: &str) -> Result<Vec<String>, Failure> {
    let _writer = INDEX_WRITER.lock().await;
    let paths: Vec<String> = sqlx::query_scalar(
        "UPDATE recordings SET status='quarantined' WHERE camera_id=? AND status='writing' RETURNING path",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    if !paths.is_empty() {
        let count = paths.len();
        warn!(camera = id, count, "unfinished fragments quarantined")
    }
    Ok(paths)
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

    #[tokio::test]
    async fn what_was_recorded_survives_being_cut_off() -> Result<(), Failure> {
        gst::init()?;
        let encoder = gst::ElementFactory::find("x264enc").is_some();
        let tools = tokio::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .await;
        if !encoder || tools.is_err() {
            eprintln!("skipped: needs x264enc and FFmpeg");
            return Ok(());
        }
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("video");
        let folder = root.join("test");
        std::fs::create_dir_all(&folder)?;
        let pipeline = Pipeline(gst::parse::launch(
            "videotestsrc is-live=true ! video/x-raw,width=320,height=240,framerate=15/1
             ! x264enc tune=zerolatency key-int-max=15 ! h264parse name=video",
        )?);
        let out = file_writer()?;
        let bin = pipeline.0.downcast_ref::<gst::Bin>().ok_or("not a bin")?;
        bin.add(&out)?;
        bin.by_name("video").ok_or("missing parser")?.link_pads(
            Some("src"),
            &out,
            Some("video"),
        )?;
        let file = |stamp: u64| folder.join(format!("{stamp}-00000000.mp4.part"));
        let whole = file(1_798_800_000_000_000_000);
        out.set_property("location", whole.to_str().ok_or("path")?);
        pipeline.0.set_state(gst::State::Playing)?;
        tokio::time::sleep(Duration::from_secs(5)).await;
        // What is on the disk at this moment is what a crash would leave behind.
        let (crashed, dropped) = (
            file(1_798_800_000_000_000_001),
            file(1_798_800_000_000_000_002),
        );
        tokio::fs::copy(&whole, &crashed).await?;
        tokio::fs::copy(&whole, &dropped).await?;
        pipeline.0.send_event(gst::event::Eos::new());
        let bus = pipeline.0.bus().ok_or("missing bus")?;
        let end = bus.timed_pop_filtered(gst::ClockTime::from_seconds(5), &[gst::MessageType::Eos]);
        assert!(end.is_some());
        drop(pipeline);
        std::fs::remove_file(&whole)?;

        let db = crate::storage::open(dir.path().join("test.db").to_str().ok_or("path")?).await?;
        let c: Camera = toml::from_str("id='test'\nallowed_ip='127.0.0.1'")?;
        // As the index names them.
        let name = |path: &std::path::Path| {
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            format!("{}/test/{file}", root.display())
        };
        let broken = file(1_798_800_000_000_000_003);
        std::fs::write(&broken, b"nothing to recover")?;
        // The connection broke. A file like any other, so old ones can be deleted.
        index(&db, &c, &name(&dropped), 1000, true, "h264").await?;
        archive::salvage(&db, &c.id).await?;
        // The service was ended. Found at the next start.
        for path in [&crashed, &broken] {
            index(&db, &c, &name(path), 9000, true, "h264").await?;
        }
        for _ in 0..2 {
            archive::recover(&db, &root, &c).await?;
        }
        let rows: Vec<(i64, i64, String, bool, String)> = sqlx::query_as(
            "SELECT start_utc_ms,coalesce(end_utc_ms-start_utc_ms,0),status,locked,path FROM recordings ORDER BY id",
        )
        .fetch_all(&db)
        .await?;
        assert_eq!(rows.len(), 3, "{rows:?}");
        for (row, start, locked) in [(&rows[0], 1000, false), (&rows[1], 9000, true)] {
            assert_eq!((row.0, row.2.as_str(), row.3), (start, "complete", locked));
            assert!((2500..6000).contains(&row.1), "{rows:?}");
            assert!(row.4.ends_with(".mp4") && std::path::Path::new(&row.4).exists());
        }
        assert_eq!(rows[2].2, "quarantined");
        let mut left: Vec<String> = std::fs::read_dir(&folder)?
            .filter_map(|f| Some(f.ok()?.file_name().to_string_lossy()[18..].to_owned()))
            .collect();
        left.sort();
        assert_eq!(
            left,
            ["1-00000000.mp4", "2-00000000.mp4", "3-00000000.mp4.part"]
        );
        db.close().await;
        Ok(())
    }
}
