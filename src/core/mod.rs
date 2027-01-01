mod control;
pub use control::Control;

pub async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => tokio::select! {
            result=tokio::signal::ctrl_c()=>if let Err(error)=result{tracing::error!(%error)},
            _=term.recv()=>{}
            },
            Err(error) => tracing::error!(%error),
        }
    }
    #[cfg(not(unix))]
    if let Err(error) = tokio::signal::ctrl_c().await {
        tracing::error!(%error)
    }
    tracing::info!("shutting down");
}
