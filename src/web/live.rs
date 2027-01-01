use crate::Failure;
use axum::extract::Query;
use axum::{Json, Router, body::Bytes, extract::State, http::StatusCode, routing::post};
use std::{
    collections::BTreeMap,
    sync::{Arc, PoisonError, RwLock},
    time::Duration,
};
use tokio::{
    sync::{Semaphore, broadcast},
    time::{Instant, timeout},
};
use webrtc::{
    api::{
        APIBuilder,
        interceptor_registry::register_default_interceptors,
        media_engine::{MIME_TYPE_H264, MediaEngine},
    },
    ice_transport::ice_server::RTCIceServer,
    interceptor::registry::Registry,
    peer_connection::{
        configuration::RTCConfiguration,
        peer_connection_state::RTCPeerConnectionState as StateCode,
        sdp::session_description::RTCSessionDescription as Description,
    },
    rtp_transceiver::rtp_codec::RTCRtpCodecCapability,
    track::track_local::{TrackLocalWriter, track_local_static_rtp::TrackLocalStaticRTP},
};

#[derive(Clone, Default)]
pub struct Live(Arc<RwLock<Option<broadcast::Sender<Bytes>>>>);

pub struct Publishing(pub broadcast::Sender<Bytes>, Live);
impl Drop for Publishing {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.1.0.write() {
            *slot = None
        }
    }
}
impl Live {
    pub fn publish(&self) -> Result<Publishing, Failure> {
        let (tx, _) = broadcast::channel(512);
        *self.0.write().map_err(|_| "stream lock")? = Some(tx.clone());
        Ok(Publishing(tx, self.clone()))
    }
}

/// The pictures of all cameras. Cameras come and go while the service runs.
#[derive(Clone, Default)]
pub struct Streams(Arc<RwLock<BTreeMap<String, Live>>>);
impl Streams {
    /// Viewers find the camera from now on, even before its first picture.
    pub fn open(&self, id: &str) -> Live {
        let mut all = self.0.write().unwrap_or_else(PoisonError::into_inner);
        all.entry(id.into()).or_default().clone()
    }
    pub fn close(&self, id: &str) {
        let mut all = self.0.write().unwrap_or_else(PoisonError::into_inner);
        all.remove(id);
    }
    /// One camera, or the first.
    fn find(&self, id: Option<&str>) -> Option<Live> {
        let all = self.0.read().unwrap_or_else(PoisonError::into_inner);
        match id {
            Some(id) => all.get(id).cloned(),
            None => all.values().next().cloned(),
        }
    }
    fn names(&self) -> Vec<String> {
        let all = self.0.read().unwrap_or_else(PoisonError::into_inner);
        all.keys().cloned().collect()
    }
}
type Hub = (Streams, Arc<Semaphore>);
#[derive(serde::Deserialize)]
struct Selection {
    camera: Option<String>,
}
pub fn routes(live: Streams) -> Router {
    Router::new()
        .route("/api/offer", post(offer))
        .route(
            "/api/cameras",
            axum::routing::get(
                |State((streams, _)): State<Hub>| async move { Json(streams.names()) },
            ),
        )
        .with_state((live, Arc::new(Semaphore::new(64))))
}
async fn offer(
    session: Option<axum::Extension<super::accounts::Session>>,
    State((streams, limit)): State<Hub>,
    Query(selection): Query<Selection>,
    Json(desc): Json<Description>,
) -> Result<Json<Description>, StatusCode> {
    let live = streams
        .find(selection.camera.as_deref())
        .ok_or(StatusCode::NOT_FOUND)?;
    let permit = limit
        .try_acquire_owned()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    let mut packets = live
        .0
        .read()
        .ok()
        .and_then(|slot| slot.as_ref().map(|s| s.subscribe()))
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let (reply, answer) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let _permit = permit;
        let Ok(pc) = peer().await else { return };
        let track = Arc::new(TrackLocalStaticRTP::new(
            RTCRtpCodecCapability {
                mime_type: MIME_TYPE_H264.into(),
                clock_rate: 90000,
                sdp_fmtp_line:
                    "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f".into(),
                ..Default::default()
            },
            "video".into(),
            "camera".into(),
        ));
        let setup = async {
            let sender = pc.add_track(track.clone()).await?;
            pc.set_remote_description(desc).await?;
            let local = pc.create_answer(None).await?;
            let mut gathered = pc.gathering_complete_promise().await;
            pc.set_local_description(local).await?;
            let _ = timeout(Duration::from_secs(3), gathered.recv()).await;
            let description = pc.local_description().await.ok_or("missing description")?;
            Ok::<_, Failure>((sender, description))
        };
        if let Ok(Ok((sender, description))) = timeout(Duration::from_secs(12), setup).await
            && reply.send(description).is_ok()
        {
            let reader = tokio::spawn(async move { while sender.read_rtcp().await.is_ok() {} });
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                if session.as_ref().is_some_and(|s| !s.valid()) {
                    break;
                }
                match pc.connection_state() {
                    StateCode::Failed | StateCode::Closed | StateCode::Disconnected => break,
                    StateCode::Connected => {}
                    _ if Instant::now() > deadline => break,
                    _ => {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                }
                match timeout(Duration::from_secs(10), packets.recv()).await {
                    Ok(Ok(data)) => {
                        if !matches!(
                            timeout(Duration::from_secs(2), track.write(&data)).await,
                            Ok(Ok(_))
                        ) {
                            break;
                        }
                    }
                    Ok(Err(broadcast::error::RecvError::Lagged(dropped))) => {
                        tracing::warn!(dropped, "slow WebRTC viewer")
                    }
                    _ => break,
                }
            }
            reader.abort();
        }
        let _ = pc.close().await;
    });
    answer.await.map(Json).map_err(|_| StatusCode::BAD_REQUEST)
}

async fn peer() -> Result<webrtc::peer_connection::RTCPeerConnection, Failure> {
    let mut media = MediaEngine::default();
    media.register_default_codecs()?;
    let registry = register_default_interceptors(Registry::new(), &mut media)?;
    let mut settings = webrtc::api::setting_engine::SettingEngine::default();
    settings.set_include_loopback_candidate(true);
    settings.set_ice_multicast_dns_mode(webrtc::ice::mdns::MulticastDnsMode::Disabled);
    settings.set_network_types(vec![webrtc::ice::network_type::NetworkType::Udp4]);
    let api = APIBuilder::new()
        .with_setting_engine(settings)
        .with_media_engine(media)
        .with_interceptor_registry(registry)
        .build();
    let mut config = RTCConfiguration::default();
    if let Ok(url) = std::env::var("NVR_STUN_URL") {
        config.ice_servers.push(RTCIceServer {
            urls: vec![url],
            ..Default::default()
        });
    }
    if let Ok(url) = std::env::var("NVR_TURN_URL") {
        config.ice_servers.push(RTCIceServer {
            urls: vec![url],
            username: std::env::var("NVR_TURN_USER")?,
            credential: std::env::var("NVR_TURN_PASSWORD")?,
        });
    }
    Ok(api.new_peer_connection(config).await?)
}

#[tokio::test]
async fn slow_receiver_does_not_block_camera() -> Result<(), Failure> {
    let live = Live::default();
    let source = live.publish()?;
    let mut slow = source.0.subscribe();
    let mut fast = source.0.subscribe();
    for _ in 0..600 {
        source.0.send(Bytes::from_static(b"rtp"))?;
        assert_eq!(fast.recv().await?, Bytes::from_static(b"rtp"));
    }
    assert!(matches!(
        slow.recv().await,
        Err(broadcast::error::RecvError::Lagged(_))
    ));
    drop(source);
    assert!(matches!(
        fast.recv().await,
        Err(broadcast::error::RecvError::Closed)
    ));
    Ok(())
}
