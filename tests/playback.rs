use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use rust_nvr_scada::{Failure, storage, web};
use tower::ServiceExt;

#[tokio::test]
async fn protected_timeline_and_ranges() -> Result<(), Failure> {
    tokio::fs::create_dir_all("recordings").await?;
    let dir = tempfile::tempdir_in("recordings")?;
    let db = storage::open(dir.path().join("monitor.db").to_str().ok_or("path")?).await?;
    let path = dir.path().join("one.mp4");
    tokio::fs::write(&path, b"0123456789").await?;
    for (p, status) in [
        (path.to_str().ok_or("path")?, "complete"),
        ("hidden.mp4.part", "writing"),
        ("bad.mp4.part", "quarantined"),
    ] {
        sqlx::query("INSERT INTO recordings(camera_id,start_utc_ms,end_utc_ms,codec,path,status) VALUES('cam',100,200,'h264',?,?)").bind(p).bind(status).execute(&db).await?;
    }
    let app = web::router(db.clone(), "Bearer test".parse()?);
    let list = "/api/recordings?from=150&to=250";
    for uri in [
        list,
        "/api/recordings/1",
        "/api/cameras",
        "/api/archive-cameras",
    ] {
        let response = app
            .clone()
            .oneshot(Request::get(uri).body(Body::empty())?)
            .await?;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
    let get = |uri: &str| Request::get(uri).header("Authorization", "Bearer test");
    let response = app.clone().oneshot(get(list).body(Body::empty())?).await?;
    assert_eq!(response.status(), StatusCode::OK);
    let json = String::from_utf8(to_bytes(response.into_body(), 1024).await?.to_vec())?;
    assert_eq!(json.matches("camera_id").count(), 1);
    assert!(!json.contains("path"));
    let filtered = app
        .clone()
        .oneshot(get(&format!("{list}&camera=other")).body(Body::empty())?)
        .await?;
    assert_eq!(&to_bytes(filtered.into_body(), 1024).await?[..], b"[]");
    for id in [2, 3, 4] {
        let response = app
            .clone()
            .oneshot(get(&format!("/api/recordings/{id}")).body(Body::empty())?)
            .await?;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
    let response = app
        .oneshot(
            get("/api/recordings/1")
                .header("Range", "bytes=2-4")
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(&to_bytes(response.into_body(), 10).await?[..], b"234");
    db.close().await;
    Ok(())
}
