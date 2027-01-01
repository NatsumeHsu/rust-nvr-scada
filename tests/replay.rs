use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use rust_nvr_scada::{Failure, storage, web};
use serde_json::{Value, json};
use tower::ServiceExt;

const CONFIG: &str = r#"
[[scada.devices]]
id = "1"
name = "Pump PLC"
tcp = "127.0.0.1:502"
period_ms = 200
timeout_ms = 500
tags = [
 {id="1",name="Level",table="holding",address=0,kind="u16",history_ms=1000},
 {id="2",table="holding",address=1,kind="u16"},
]
[[scada.devices]]
id = "2"
tcp = "127.0.0.1:503"
tags = [
 {id="3",table="coil",address=0,kind="bool"},
 {id="4",table="coil",address=1,kind="bool"},
]
"#;

#[tokio::test]
async fn replay_returns_the_state_around_an_event() -> Result<(), Failure> {
    let dir = tempfile::tempdir()?;
    let db = storage::open(dir.path().join("index.db").to_str().ok_or("path")?).await?;
    sqlx::query(
        "INSERT INTO system_settings(id,config_toml) VALUES(1,?1)
         ON CONFLICT(id) DO UPDATE SET config_toml=?1",
    )
    .bind(CONFIG)
    .execute(&db)
    .await?;
    // Only tag 3 of the other PLC is drawn on the mimic.
    sqlx::query("INSERT INTO scada_layout(id,widgets) VALUES(1,'[{\"id\":\"2/3\"}]')")
        .execute(&db)
        .await?;
    for (at, quality, value) in [
        (50, "Good", Some("1")),
        (90, "Good", Some("2")),
        (150, "Bad", None),
        (199, "Good", Some("3")),
        (200, "Good", Some("4")),
    ] {
        sqlx::query(
            "INSERT INTO tag_history(device,tag,utc_ms,value_json,quality) VALUES('1','1',?,?,?)",
        )
        .bind(at)
        .bind(value)
        .bind(quality)
        .execute(&db)
        .await?;
    }
    for (tag, raised, cleared) in [("1", 120, Some(130)), ("2", 10, Some(100)), ("2", 20, None)] {
        sqlx::query("INSERT INTO alarms(device,tag,level,raised_ms,raised_value,cleared_ms,camera_id,video_from_ms,video_to_ms) VALUES('1',?,'HI',?,'95',?,'gate',100,200)")
            .bind(tag).bind(raised).bind(cleared).execute(&db).await?;
    }
    sqlx::query("INSERT INTO recordings(id,camera_id,start_utc_ms,end_utc_ms,codec,path,status) VALUES(9,'other',100,200,'h265','other.mp4','complete')")
        .execute(&db)
        .await?;

    web::accounts::initialize(&db).await?;
    sqlx::query("UPDATE users SET role='viewer'")
        .execute(&db)
        .await?;
    let app = web::accounts::router(db.clone(), axum::Router::new());
    let login = app
        .clone()
        .oneshot(
            Request::post("/api/login")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"name":"admin","password":"admin"}"#))?,
        )
        .await?;
    let login: Value = serde_json::from_slice(&to_bytes(login.into_body(), 4096).await?)?;
    let bearer = format!("Bearer {}", login["token"].as_str().ok_or("token")?);
    let get = async |uri: &str, auth: &str| -> Result<(StatusCode, Value), Failure> {
        let request = Request::get(uri)
            .header("Authorization", auth)
            .body(Body::empty())?;
        let response = app.clone().oneshot(request).await?;
        let status = response.status();
        let body = to_bytes(response.into_body(), 1 << 20).await?;
        Ok((status, serde_json::from_slice(&body).unwrap_or_default()))
    };

    let url = "/api/scada/alarms/1/replay";
    assert_eq!(get(url, "Bearer no").await?.0, StatusCode::UNAUTHORIZED);
    let missing = get("/api/scada/alarms/99/replay", &bearer).await?;
    assert_eq!(missing.0, StatusCode::NOT_FOUND);
    let (status, data) = get(url, &bearer).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!((&data["from"], &data["to"]), (&json!(100), &json!(200)));
    assert_eq!(data["pending"], false);
    let points = data["points"].as_array().ok_or("points")?;
    let ids: Vec<_> = points.iter().map(|p| p["id"].as_str()).collect();
    assert_eq!(ids, [Some("1/1"), Some("1/2"), Some("2/3")]);
    // The value in effect at the start is included, a Bad sample has no value
    // and the end of the window is exclusive.
    assert_eq!(
        points[0]["samples"],
        json!([[90, 2], [150, null], [199, 3]])
    );
    assert_eq!(points[0]["hold_ms"], 1000 + 3 * 200 + 500);
    // An alarm that cleared exactly when the window opened is not part of it.
    let alarms = data["alarms"].as_array().ok_or("alarms")?;
    let raised: Vec<_> = alarms.iter().map(|a| a["raised_ms"].as_i64()).collect();
    assert_eq!(raised, [Some(20), Some(120)]);

    // Only recordings linked to the event can be converted through it.
    let clip = get("/api/events/1/clips/9", &bearer).await?;
    assert_eq!(clip.0, StatusCode::NOT_FOUND);
    db.close().await;
    Ok(())
}
