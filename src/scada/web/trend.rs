//! Trend data reduced to what a chart can show.
use super::{DB, Error};
use axum::{
    Json,
    extract::{Query, State},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::SqlitePool;

#[derive(Deserialize)]
pub(super) struct Window {
    device: String,
    tag: String,
    from: i64,
    to: i64,
    #[serde(default = "points")]
    points: i64,
}
fn points() -> i64 {
    500
}

/// One slice of time. Its extremes are kept, so short peaks stay visible.
#[derive(Serialize, sqlx::FromRow)]
struct Slice {
    first_ms: i64,
    last_ms: i64,
    min: Option<f64>,
    max: Option<f64>,
    last: Option<f64>,
    bad: bool,
}

pub(super) async fn trend(
    State(db): State<SqlitePool>,
    Query(w): Query<Window>,
) -> Result<Json<Value>, Error> {
    if w.from >= w.to
        || w.to
            .checked_sub(w.from)
            .is_none_or(|d| d > 366 * 86_400_000)
        || !(10..=2000).contains(&w.points)
    {
        return Err(Error::BAD_REQUEST);
    }
    let text: String = sqlx::query_scalar("SELECT config_toml FROM system_settings WHERE id=1")
        .fetch_one(&db)
        .await
        .map_err(|_| DB)?;
    let config = crate::config::Config::parse(&text).map_err(|_| DB)?;
    // A live poller saves a sample at least this often. Longer silence is a gap.
    let hold = config
        .scada
        .all()
        .filter(|d| d.id == w.device)
        .find_map(|d| d.tags.iter().find(|t| t.id == w.tag).map(|t| t.hold_ms(d)))
        .unwrap_or(65_000);
    // The sample in effect at the start is included. A row is the last of its
    // slice when the next row belongs to another one.
    let slices: Vec<Slice> = sqlx::query_as(
        "SELECT min(utc_ms) AS first_ms,max(utc_ms) AS last_ms,min(number) AS min,
                max(number) AS max,max(CASE WHEN ends THEN number END) AS last,
                max(number IS NULL) AS bad
         FROM (SELECT *,lead(slice) OVER (ORDER BY utc_ms,id) IS NOT slice AS ends
           FROM (SELECT id,utc_ms,max(0,(utc_ms-?3)*?5/(?4-?3)) AS slice,
                   CASE WHEN quality='Good' THEN CASE value_json
                     WHEN 'true' THEN 1.0 WHEN 'false' THEN 0.0
                     ELSE CASE WHEN substr(value_json,1,1)!='\"' THEN CAST(value_json AS REAL) END
                   END END AS number
                 FROM tag_history WHERE device=?1 AND tag=?2 AND utc_ms<?4 AND utc_ms>=coalesce(
                   (SELECT max(utc_ms) FROM tag_history WHERE device=?1 AND tag=?2 AND utc_ms<=?3),?3)))
         GROUP BY slice ORDER BY slice",
    )
    .bind(&w.device)
    .bind(&w.tag)
    .bind(w.from)
    .bind(w.to)
    .bind(w.points)
    .fetch_all(&db)
    .await
    .map_err(|_| DB)?;
    Ok(Json(json!({"hold_ms": hold, "slices": slices})))
}

#[tokio::test]
async fn slices_keep_peaks_gaps_and_the_starting_value() -> Result<(), crate::Failure> {
    let dir = tempfile::tempdir()?;
    let db = crate::storage::open(dir.path().join("t.db").to_str().ok_or("path")?).await?;
    let config = "[[scada.devices]]\nid='p'\ntcp='127.0.0.1:1'\nperiod_ms=100\ntimeout_ms=200\ntags=[{id='t',table='holding',address=0,kind='u16',history_ms=1000}]";
    sqlx::query("INSERT INTO system_settings(id,config_toml) VALUES(1,?)")
        .bind(config)
        .execute(&db)
        .await?;
    for (at, value) in [
        (500, Some("7.0")),
        (1100, Some("1.5")),
        (1200, Some("90.0")),
        (1300, Some("2.0")),
        (2100, None),
        (2200, Some("true")),
        (3100, Some("\"text\"")),
        (11000, Some("5.0")),
    ] {
        sqlx::query(
            "INSERT INTO tag_history(device,tag,utc_ms,value_json,quality) VALUES('p','t',?,?,?)",
        )
        .bind(at)
        .bind(value)
        .bind(if value.is_some() { "Good" } else { "Bad" })
        .execute(&db)
        .await?;
    }
    let window = |points| {
        Query(Window {
            device: "p".into(),
            tag: "t".into(),
            from: 1000,
            to: 11000,
            points,
        })
    };
    let Ok(Json(data)) = trend(State(db.clone()), window(10)).await else {
        return Err("trend failed".into());
    };
    assert_eq!(data["hold_ms"], 1500);
    assert_eq!(
        data["slices"],
        json!([
            {"first_ms":500,"last_ms":1300,"min":1.5,"max":90.0,"last":2.0,"bad":false},
            {"first_ms":2100,"last_ms":2200,"min":1.0,"max":1.0,"last":1.0,"bad":true},
            {"first_ms":3100,"last_ms":3100,"min":null,"max":null,"last":null,"bad":true},
        ])
    );
    assert!(trend(State(db.clone()), window(5)).await.is_err());
    db.close().await;
    Ok(())
}
