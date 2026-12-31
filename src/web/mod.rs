use axum::{
    Router,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header::AUTHORIZATION},
    routing::get,
};
use sqlx::SqlitePool;
pub fn router(pool: SqlitePool, token: HeaderValue) -> Router {
    Router::new()
        .route("/health", get(health))
        .with_state((pool, token))
}
async fn health(
    State((pool, token)): State<(SqlitePool, HeaderValue)>,
    headers: HeaderMap,
) -> Result<&'static str, StatusCode> {
    if headers.get(AUTHORIZATION) != Some(&token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    sqlx::query("SELECT id FROM recordings LIMIT 1")
        .fetch_optional(&pool)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok("ok")
}
