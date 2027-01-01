use rust_nvr_scada::{Failure, storage};

#[tokio::test]
async fn recording_index_recovers_after_sqlite_full() -> Result<(), Failure> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("index.db");
    let file = path.to_str().ok_or("invalid path")?;
    let pool = storage::open(file).await?;
    let mut conn = pool.acquire().await?;
    let insert = "INSERT INTO recordings(camera_id,start_utc_ms,codec,path,status)
                  VALUES ('gate',1,'h264',?,'writing')";
    sqlx::query(insert)
        .bind("first.mp4")
        .execute(&mut *conn)
        .await?;
    // SQLite clamps the limit to the current database size on this connection.
    sqlx::query("PRAGMA max_page_count=1")
        .execute(&mut *conn)
        .await?;
    let large = "x".repeat(131072);
    let error = sqlx::query(insert)
        .bind(&large)
        .execute(&mut *conn)
        .await
        .unwrap_err();
    assert_eq!(
        error.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("13")
    );
    sqlx::query("PRAGMA max_page_count=4096")
        .execute(&mut *conn)
        .await?;
    sqlx::query(insert).bind(&large).execute(&mut *conn).await?;
    drop(conn);
    pool.close().await;
    let pool = storage::open(file).await?;
    let paths: Vec<String> = sqlx::query_scalar("SELECT path FROM recordings ORDER BY id")
        .fetch_all(&pool)
        .await?;
    assert_eq!(paths, ["first.mp4", &large]);
    pool.close().await;
    Ok(())
}
