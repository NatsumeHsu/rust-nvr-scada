//! Changes the value of a parameter while the service runs.
//!
//! This only concerns the service itself. Nothing is ever written to a PLC.
use super::{
    accounts::{Accounts, Session},
    devices::{self, Problem, STORAGE},
    *,
};
use crate::core::Control;
use axum::{Extension, routing::post};
use serde_json::Value;

pub(super) fn routes(accounts: Accounts) -> Router {
    Router::new()
        .route("/api/parameters/{id}", post(set))
        .layer(middleware::from_fn(finish))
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
    control: Option<Extension<Control>>,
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
    if let Some(Extension(control)) = control {
        let late = |_| (DB, "參數已儲存，但還沒有生效".into());
        control.values().await.map_err(late)?;
    }
    Ok(StatusCode::NO_CONTENT)
}
