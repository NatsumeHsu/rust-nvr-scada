//! Changes the value of a parameter while the service runs.
//!
//! This only concerns the service itself. Nothing is ever written to a PLC.
use super::{
    accounts::{Accounts, Session},
    devices::{self, Problem, STORAGE},
    *,
};
use crate::scada::Board;
use axum::{Extension, routing::post};
use serde_json::Value;

pub(super) fn routes(accounts: Accounts) -> Router {
    Router::new()
        .route("/api/parameters/{id}", post(set))
        .with_state(accounts)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    value: Value,
}

async fn set(
    State(a): State<Accounts>,
    Extension(session): Extension<Session>,
    board: Option<Extension<Board>>,
    Path(id): Path<String>,
    Json(input): Json<Input>,
) -> Result<StatusCode, Problem> {
    let mut tx =
        a.db.begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|_| STORAGE)?;
    let (mut doc, _) = devices::read(&mut tx).await?;
    let found = doc["scada"]["parameters"]
        .as_array_mut()
        .and_then(|list| list.iter_mut().find(|p| p["id"] == id.as_str()))
        .ok_or((StatusCode::NOT_FOUND, "找不到這個參數".into()))?;
    let name = found["name"].as_str().unwrap_or_default().to_owned();
    let before = std::mem::replace(&mut found["value"], input.value.clone());
    devices::write(&mut tx, &mut doc).await?;
    sqlx::query("INSERT INTO audit(actor,action,status) VALUES(?,?,200)")
        .bind(&session.name)
        .bind(format!(
            "parameter {name} ({id}) {before} to {}",
            input.value
        ))
        .execute(&mut *tx)
        .await
        .map_err(|_| STORAGE)?;
    tx.commit().await.map_err(|_| STORAGE)?;
    if let Some(Extension(board)) = board {
        board.adjust(&id, &input.value);
    }
    Ok(StatusCode::NO_CONTENT)
}
