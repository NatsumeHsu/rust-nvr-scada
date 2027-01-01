//! Pictures used by mimic graphics.
use super::{DB, Error};
use crate::scada::valid_name;
use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::header::{CONTENT_SECURITY_POLICY, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{SqliteConnection, SqlitePool};

pub(super) const MAX_BYTES: usize = 2 * 1024 * 1024;
pub(crate) const MAX_IMAGES: i64 = 200;

/// The content decides the type, not what the sender claims.
fn mime(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        let text = std::str::from_utf8(data).ok()?;
        let text = text.trim_start_matches('\u{feff}').trim_start();
        (text.starts_with('<') && text.contains("<svg")).then_some("image/svg+xml")
    }
}

pub(crate) fn acceptable(name: &str, data: &[u8]) -> bool {
    valid_name(name) && data.len() <= MAX_BYTES && mime(data).is_some()
}

/// Makes the library hold exactly these pictures with these numbers.
pub(crate) async fn replace(
    db: &mut SqliteConnection,
    images: &[(i64, String, Vec<u8>)],
) -> Result<(), Error> {
    sqlx::query("DELETE FROM scada_images")
        .execute(&mut *db)
        .await
        .map_err(|_| DB)?;
    for (id, name, data) in images {
        sqlx::query("INSERT INTO scada_images(id,name,mime,data) VALUES(?,?,?,?)")
            .bind(id)
            .bind(name)
            .bind(mime(data).ok_or(Error::UNSUPPORTED_MEDIA_TYPE)?)
            .bind(data)
            .execute(&mut *db)
            .await
            .map_err(|_| DB)?;
    }
    Ok(())
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Image {
    id: i64,
    name: String,
    size: i64,
}

pub(super) async fn list(State(db): State<SqlitePool>) -> Result<Json<Vec<Image>>, Error> {
    sqlx::query_as("SELECT id,name,length(data) AS size FROM scada_images ORDER BY name,id")
        .fetch_all(&db)
        .await
        .map(Json)
        .map_err(|_| DB)
}

#[derive(Deserialize)]
pub(super) struct Name {
    name: String,
}

pub(super) async fn add(
    State(db): State<SqlitePool>,
    Query(Name { name }): Query<Name>,
    data: Bytes,
) -> Result<Json<Value>, Error> {
    if !valid_name(&name) {
        return Err(Error::BAD_REQUEST);
    }
    let mime = mime(&data).ok_or(Error::UNSUPPORTED_MEDIA_TYPE)?;
    let id: Option<i64> = sqlx::query_scalar(
        "INSERT INTO scada_images(name,mime,data) SELECT ?,?,?
         WHERE (SELECT count(*) FROM scada_images)<? RETURNING id",
    )
    .bind(name)
    .bind(mime)
    .bind(&data[..])
    .bind(MAX_IMAGES)
    .fetch_optional(&db)
    .await
    .map_err(|_| DB)?;
    Ok(Json(json!({"id": id.ok_or(Error::CONFLICT)?})))
}

pub(super) async fn show(
    State(db): State<SqlitePool>,
    Path(id): Path<i64>,
) -> Result<Response, Error> {
    let (mime, data): (String, Vec<u8>) =
        sqlx::query_as("SELECT mime,data FROM scada_images WHERE id=?")
            .bind(id)
            .fetch_optional(&db)
            .await
            .map_err(|_| DB)?
            .ok_or(Error::NOT_FOUND)?;
    // An SVG must never run as a page of this site.
    let headers = [
        (CONTENT_TYPE, mime),
        (X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
        (
            CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'unsafe-inline'; sandbox".into(),
        ),
    ];
    Ok((headers, data).into_response())
}

pub(super) async fn remove(
    State(db): State<SqlitePool>,
    Path(id): Path<i64>,
) -> Result<Error, Error> {
    let done = sqlx::query("DELETE FROM scada_images WHERE id=?")
        .bind(id)
        .execute(&db)
        .await
        .map_err(|_| DB)?;
    if done.rows_affected() == 0 {
        return Err(Error::NOT_FOUND);
    }
    Ok(Error::NO_CONTENT)
}

#[test]
fn content_decides_the_type() {
    assert_eq!(mime(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
    assert_eq!(mime(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
    let svg = b"\xef\xbb\xbf<?xml version='1.0'?><svg xmlns='http://www.w3.org/2000/svg'/>";
    assert_eq!(mime(svg), Some("image/svg+xml"));
    for bad in [&b""[..], b"<html>", b"GIF", b"RIFF\0\0\0\0WAVE"] {
        assert_eq!(mime(bad), None);
    }
}
