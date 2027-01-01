use rust_nvr_scada::{Failure, config, core, storage, web};
#[tokio::main]
async fn main() -> Result<(), Failure> {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .init();
    let options = config::Options::parse(std::env::args_os().skip(1))?;
    let (pool, cfg) = storage::startup(options.file).await?;
    let port = options.port.unwrap_or(cfg.port);
    config::set_recording_dir(cfg.recording_dir)?;
    config::set_program_dir(cfg.program_dir)?;
    let accounts = web::accounts::initialize(&pool).await?;
    let tls = match (
        std::env::var_os("NVR_TLS_CERT"),
        std::env::var_os("NVR_TLS_KEY"),
    ) {
        (Some(cert), Some(key)) => {
            Some(axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key).await?)
        }
        (None, None) => None,
        _ => return Err("set both NVR_TLS_CERT and NVR_TLS_KEY".into()),
    };
    let auth = if accounts {
        None
    } else {
        let token = std::env::var("NVR_HEALTH_TOKEN").unwrap_or_default();
        if token.len() < 32 || !token.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(
                "NVR_HEALTH_TOKEN requires at least 32 visible ASCII characters without spaces"
                    .into(),
            );
        }
        let mut auth = axum::http::HeaderValue::from_str(&format!("Bearer {token}"))?;
        auth.set_sensitive(true);
        Some(auth)
    };
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))
        .await
        .map_err(|e| format!("cannot open port {port}, choose another with -p: {e}"))?;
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
    let app = match auth {
        Some(t) => web::with_live(pool.clone(), t, streams),
        None => web::accounts::router(pool.clone(), web::live::routes(streams)),
    };
    #[cfg(not(feature = "nvr"))]
    let app = match auth {
        Some(t) => web::router(pool.clone(), t),
        None => web::accounts::router(
            pool.clone(),
            axum::Router::new().route(
                "/api/cameras",
                axum::routing::get(|| async { axum::Json(Vec::<String>::new()) }),
            ),
        ),
    };
    let scada = rust_nvr_scada::scada::start(cfg.scada, pool.clone()).await?;
    let app = app.layer(axum::Extension(scada.board()));
    let result = if let Some(tls) = tls {
        let h = axum_server::Handle::new();
        let stop = h.clone();
        tokio::spawn(async move {
            core::shutdown().await;
            stop.graceful_shutdown(Some(std::time::Duration::from_secs(10)))
        });
        axum_server::from_tcp_rustls(listener.into_std()?, tls)?
            .handle(h)
            .serve(app.into_make_service())
            .await
    } else {
        axum::serve(listener, app)
            .with_graceful_shutdown(core::shutdown())
            .await
    };
    #[cfg(feature = "nvr")]
    {
        // Disconnect every receiver before joining. A failed final flush must
        // still see shutdown when the worker checks its reconnect timer.
        let (senders, tasks): (Vec<_>, Vec<_>) = workers.into_iter().unzip();
        drop(senders);
        for task in tasks {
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
