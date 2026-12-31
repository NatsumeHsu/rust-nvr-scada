use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use rust_nvr_scada::{Failure, storage, web};
use tower::ServiceExt;

#[tokio::test]
async fn readiness_and_restart() -> Result<(), Failure> {
    let tmp = tempfile::tempdir()?;
    let file = tmp.path().join("monitor.db");
    let path = file.to_str().ok_or("invalid path")?;
    let db = storage::open(path).await?;
    let mode: String = sqlx::query_scalar("PRAGMA journal_mode")
        .fetch_one(&db)
        .await?;
    assert_eq!(mode, "wal");
    db.close().await;
    let db = storage::open(path).await?;
    let app = web::router(db.clone(), "Bearer test".parse()?);
    let request = || {
        Request::get("/health")
            .header("Authorization", "Bearer test")
            .body(Body::empty())
    };
    assert_eq!(
        app.clone()
            .oneshot(Request::get("/health").body(Body::empty())?)
            .await?
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.clone().oneshot(request()?).await?.status(),
        StatusCode::OK
    );
    db.close().await;
    assert_eq!(
        app.oneshot(request()?).await?.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    Ok(())
}
