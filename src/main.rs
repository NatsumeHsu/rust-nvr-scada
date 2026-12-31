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
    let live = web::live::Live::default();
    #[cfg(feature = "nvr")]
    let recorder = cfg
        .camera
        .map(|camera| rust_nvr_scada::nvr::start(camera, pool.clone(), live.clone()))
        .transpose()?;
    #[cfg(feature = "nvr")]
    let app = web::with_live(pool.clone(), auth, live);
    #[cfg(not(feature = "nvr"))]
    let app = web::router(pool.clone(), auth);
    let result = axum::serve(listener, app)
        .with_graceful_shutdown(core::shutdown())
        .await;
    #[cfg(feature = "nvr")]
    if let Some((stop, task)) = recorder {
        let _ = stop.send(());
        task.await?;
    }
    pool.close().await;
    result?;
    Ok(())
}
