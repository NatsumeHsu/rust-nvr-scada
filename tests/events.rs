use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use rust_nvr_scada::{Failure, storage, web};
use tower::ServiceExt;

#[tokio::test]
async fn event_protection_survives_restart_and_overlaps() -> Result<(), Failure> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("index.db");
    let file = path.to_str().ok_or("path")?;
    let db = storage::open(file).await?;
    // Event window [70,160). Clips touching only the boundary are excluded.
    for (id, cam, start, end, state) in [
        (1, "gate", 1, 70, "complete"),
        (2, "gate", 69, 95, "complete"),
        (3, "gate", 95, 110, "writing"),
        (4, "other", 95, 110, "complete"),
        (5, "gate", 100, 120, "quarantined"),
        (6, "gate", 160, 190, "complete"),
    ] {
        sqlx::query("INSERT INTO recordings(id,camera_id,start_utc_ms,end_utc_ms,codec,path,status) VALUES(?,?,?,?,'h264',?,?)")
 .bind(id).bind(cam).bind(start).bind(end).bind(format!("{id}.mp4")).bind(state).execute(&db).await?;
    }
    for level in ["HI", "HIHI"] {
        sqlx::query("INSERT INTO alarms(device,tag,level,raised_ms,raised_value,camera_id,video_from_ms,video_to_ms)
 VALUES('plc','temp',?,100,'95','gate',70,160)").bind(level).execute(&db).await?;
    }
    sqlx::query("UPDATE alarms SET ack_ms=101,cleared_ms=102")
        .execute(&db)
        .await?;
    db.close().await;
    let db = storage::open(file).await?;
    sqlx::query("UPDATE recordings SET status='complete' WHERE id=3")
        .execute(&db)
        .await?;
    sqlx::query("INSERT INTO recordings(camera_id,start_utc_ms,end_utc_ms,codec,path,status) VALUES('gate',159,170,'h264','new.mp4','complete')").execute(&db).await?;
    let locked: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM recordings WHERE locked=1 ORDER BY id")
            .fetch_all(&db)
            .await?;
    assert_eq!(locked, [2, 3, 7]);
    let links: i64 = sqlx::query_scalar("SELECT count(*) FROM recording_events")
        .fetch_one(&db)
        .await?;
    assert_eq!(links, 6);
    let app = web::router(db.clone(), "Bearer nvr".parse()?);
    let url = "/api/events/1/recordings";
    let denied = app
        .clone()
        .oneshot(Request::get(url).body(Body::empty())?)
        .await?;
    assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
    let res = app
        .oneshot(
            Request::get(url)
                .header("Authorization", "Bearer nvr")
                .body(Body::empty())?,
        )
        .await?;
    let rows: Vec<serde_json::Value> =
        serde_json::from_slice(&to_bytes(res.into_body(), 4096).await?)?;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["id"], 2);
    assert!(rows[0].get("path").is_none());
    db.close().await;
    Ok(())
}
