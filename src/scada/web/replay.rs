//! Everything an event replay needs besides the video files.
use super::{Alarm, DB, Error};
use crate::scada::utc;
use axum::{
    Json,
    extract::{Path, State},
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;
use std::collections::{BTreeMap, BTreeSet};

const MAX_SAMPLES: usize = 50_000;

#[derive(Serialize)]
struct Point {
    id: String,
    plc: String,
    tag: String,
    /// A live poller saves at least one sample in this time, so an older one is unknown.
    hold_ms: u64,
    samples: Vec<(i64, Option<Value>)>,
}

#[derive(sqlx::FromRow)]
struct Row {
    utc_ms: i64,
    good: bool,
    #[sqlx(json(nullable))]
    value: Option<Value>,
}

pub(super) async fn replay(
    State(db): State<SqlitePool>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, Error> {
    let mut tx = db.begin().await.map_err(|_| DB)?;
    let event: Alarm = sqlx::query_as("SELECT * FROM alarms WHERE id=?")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| DB)?
        .ok_or(Error::NOT_FOUND)?;
    let from = event.video_from_ms.unwrap_or(event.raised_ms - 30_000);
    let to = event.video_to_ms.unwrap_or(event.raised_ms + 60_000);

    let text: String = sqlx::query_scalar("SELECT config_toml FROM system_settings WHERE id=1")
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| DB)?;
    let config = crate::config::Config::parse(&text).map_err(|_| DB)?;
    let layout = super::layout::load(&mut tx).await?;
    let styles = super::styles::load(&mut tx).await?;
    // Older formats had a single page or a plain list.
    let pages = match layout.get("pages").and_then(Value::as_array) {
        Some(pages) => pages.iter().map(|p| &p["widgets"]).collect(),
        None => vec![layout.get("widgets").unwrap_or(&layout)],
    };
    let drawn: BTreeSet<&str> = pages
        .into_iter()
        .filter_map(Value::as_array)
        .flatten()
        .flat_map(|w| std::iter::once(&w["id"]).chain(w["points"].as_array().into_iter().flatten()))
        .filter_map(Value::as_str)
        .collect();

    // Until equipment exists, related points are those of the same PLC or on the mimic.
    let mut wanted = BTreeMap::new();
    wanted.insert(
        (event.device.clone(), event.tag.clone()),
        (event.device.clone(), event.tag.clone(), 65_000),
    );
    for device in config.scada.all() {
        let plc = device.name.as_ref().unwrap_or(&device.id);
        for tag in &device.tags {
            if device.id != event.device
                && !drawn.contains(format!("{}/{}", device.id, tag.id).as_str())
            {
                continue;
            }
            let hold = tag.hold_ms(device);
            wanted.insert(
                (device.id.clone(), tag.id.clone()),
                (
                    plc.clone(),
                    tag.name.as_ref().unwrap_or(&tag.id).clone(),
                    hold,
                ),
            );
        }
    }

    let mut left = MAX_SAMPLES;
    let mut points = Vec::with_capacity(wanted.len());
    for ((device, tag), (plc, name, hold_ms)) in wanted {
        // Include the sample already in effect when the window opens.
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT utc_ms,quality='Good' AS good,value_json AS value FROM tag_history
             WHERE device=?1 AND tag=?2 AND utc_ms<?4 AND utc_ms>=coalesce(
               (SELECT max(utc_ms) FROM tag_history WHERE device=?1 AND tag=?2 AND utc_ms<=?3),?3)
             ORDER BY utc_ms,id LIMIT ?5",
        )
        .bind(&device)
        .bind(&tag)
        .bind(from)
        .bind(to)
        .bind(left as i64 + 1)
        .fetch_all(&mut *tx)
        .await
        .map_err(|_| DB)?;
        left = left
            .checked_sub(rows.len())
            .ok_or(Error::PAYLOAD_TOO_LARGE)?;
        points.push(Point {
            id: format!("{device}/{tag}"),
            plc,
            tag: name,
            hold_ms,
            samples: rows
                .into_iter()
                .map(|r| (r.utc_ms, r.value.filter(|_| r.good)))
                .collect(),
        });
    }

    let alarms: Vec<Alarm> = sqlx::query_as(
        "SELECT * FROM alarms WHERE raised_ms<? AND (cleared_ms IS NULL OR cleared_ms>?)
         ORDER BY raised_ms,id LIMIT 500",
    )
    .bind(to)
    .bind(from)
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| DB)?;
    let recording: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM recordings WHERE camera_id=? AND status='writing' AND start_utc_ms<?)",
    )
    .bind(&event.camera_id)
    .bind(to)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| DB)?;
    let now = utc().map_err(|_| DB)?;
    Ok(Json(json!({
        "event": event, "from": from, "to": to,
        // More samples or video can still arrive for this window.
        "pending": now < to || recording,
        "points": points, "alarms": alarms, "layout": layout, "styles": styles,
    })))
}
