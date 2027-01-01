use rust_nvr_scada::{Failure, config, core, storage, web};
#[tokio::main]
async fn main() -> Result<(), Failure> {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .init();
    let options = config::Options::parse(std::env::args_os().skip(1))?;
    let (pool, cfg) = storage::startup(options.file).await?;
    let port = options.port.unwrap_or(cfg.port);
    config::set_recording_dir(cfg.recording_dir.clone())?;
    config::set_program_dir(cfg.program_dir.clone())?;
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
    let control = core::Control::start(pool.clone(), cfg).await?;
    #[cfg(feature = "nvr")]
    let streams = control.streams().await;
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
    let app = app.layer(axum::Extension(control.clone()));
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
    control.shutdown().await?;
    pool.close().await;
    result?;
    Ok(())
}
