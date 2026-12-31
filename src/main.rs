use rust_nvr_scada::{Failure, config, core, storage, web};
#[tokio::main]
async fn main() -> Result<(), Failure> {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .init();
    let input = match std::env::args_os().nth(1) {
        Some(path) => tokio::fs::read_to_string(path).await?,
        None => String::new(),
    };
    let cfg = config::Config::parse(&input)?;
    let token = std::env::var("NVR_HEALTH_TOKEN").unwrap_or_default();
    if token.len() < 32 || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(
            "NVR_HEALTH_TOKEN requires at least 32 visible ASCII characters without spaces".into(),
        );
    }
    let mut auth = axum::http::HeaderValue::from_str(&format!("Bearer {token}"))?;
    auth.set_sensitive(true);
    let pool = storage::open(&cfg.database).await?;
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, cfg.port)).await?;
    tracing::info!(addr=%listener.local_addr()?,"listening");
    #[cfg(feature = "nvr")]
    let ready = rust_nvr_scada::nvr::prepare(cfg.camera.into_iter().chain(cfg.cameras).collect())?;
    #[cfg(feature = "nvr")]
    let archive = {
        let mut policy = cfg.storage;
        policy.guard_ms = cfg
            .scada
            .video_links()
            .map(|(_, ms)| ms + 5000)
            .max()
            .unwrap_or(0);
        rust_nvr_scada::nvr::archive::open(&ready, pool.clone(), policy).await?
    };
    #[cfg(feature = "nvr")]
    let mut streams = web::live::Streams::new();
    #[cfg(feature = "nvr")]
    let workers: Vec<_> = ready
        .into_iter()
        .map(|(camera, url)| {
            let live = web::live::Live::default();
            streams.insert(camera.id.clone(), live.clone());
            rust_nvr_scada::nvr::start(camera, url, pool.clone(), live)
        })
        .collect();
    #[cfg(feature = "nvr")]
    let app = web::with_live(pool.clone(), auth, streams);
    #[cfg(not(feature = "nvr"))]
    let app = web::router(pool.clone(), auth);
    let scada = rust_nvr_scada::scada::start(cfg.scada, pool.clone()).await?;
    let result = axum::serve(listener, app)
        .with_graceful_shutdown(core::shutdown())
        .await;
    #[cfg(feature = "nvr")]
    {
        for (stop, _) in &workers {
            let _ = stop.send(());
        }
        for (_, task) in workers {
            task.await?;
        }
        if let Some(archive) = archive {
            archive.close().await?;
        }
    }
    scada.shutdown().await?;
    pool.close().await;
    result?;
    Ok(())
}
