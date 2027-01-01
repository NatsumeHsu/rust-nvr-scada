use super::{Error, Filter, alarms, tags};
use crate::web::accounts::Accounts;
use axum::{
    Router,
    extract::{
        Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::HeaderValue,
    response::Response,
    routing::get,
};
use sqlx::SqlitePool;
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::{Semaphore, watch},
    time::{Instant, timeout},
};

#[derive(Clone)]
struct Hub {
    token: Option<HeaderValue>,
    accounts: Option<Accounts>,
    latest: watch::Receiver<Option<String>>,
    capacity: Arc<Semaphore>,
}

pub(crate) fn routes(
    db: SqlitePool,
    token: Option<HeaderValue>,
    accounts: Option<Accounts>,
) -> Router {
    let (tx, latest) = watch::channel(None);
    // One producer for all clients. Slow receivers skip superseded snapshots.
    tokio::spawn(async move {
        let mut previous = None;
        let mut sent = Instant::now();
        loop {
            tokio::select! {
            _=tx.closed()=>break,
            _=db.close_event()=>break,
            _=tokio::time::sleep(Duration::from_millis(500))=>{}
            }
            if tx.receiver_count() <= 1 {
                previous = None;
                tx.send_replace(None);
                continue;
            }
            let data = snapshot(&db)
                .await
                .unwrap_or_else(|_| r#"{"error":"database"}"#.to_owned());
            if previous.as_ref() != Some(&data) || sent.elapsed() >= Duration::from_secs(5) {
                previous = Some(data.clone());
                tx.send_replace(Some(data));
                sent = Instant::now();
            }
        }
    });
    Router::new()
        .route("/api/scada/ws", get(upgrade))
        .with_state(Hub {
            token,
            accounts,
            latest,
            capacity: Arc::new(Semaphore::new(32)),
        })
}
async fn snapshot(db: &SqlitePool) -> Result<String, Error> {
    let all = || {
        Query(Filter {
            device: None,
            offset: 0,
        })
    };
    let (samples, events) = tokio::try_join!(
        tags(State(db.clone()), all()),
        alarms(State(db.clone()), all())
    )?;
    serde_json::to_string(&serde_json::json!({"tags":samples.0,"alarms":events.0}))
        .map_err(|_| Error::INTERNAL_SERVER_ERROR)
}
async fn upgrade(State(hub): State<Hub>, ws: WebSocketUpgrade) -> Result<Response, Error> {
    let permit = hub
        .capacity
        .clone()
        .try_acquire_owned()
        .map_err(|_| Error::TOO_MANY_REQUESTS)?;
    Ok(ws
        .max_message_size(4096)
        .max_frame_size(4096)
        .on_upgrade(move |socket| async move {
            let _permit = permit;
            serve(socket, hub).await
        }))
}

async fn serve(mut socket: WebSocket, mut hub: Hub) {
    let Ok(Some(Ok(Message::Text(secret)))) = timeout(Duration::from_secs(5), socket.recv()).await
    else {
        return;
    };
    let lease = if let Some(accounts) = hub.accounts {
        let Some(session) = accounts.find(&secret).await else {
            return;
        };
        Some(session)
    } else {
        if hub
            .token
            .as_ref()
            .and_then(|t| t.as_bytes().strip_prefix(b"Bearer "))
            != Some(secret.as_bytes())
        {
            return;
        }
        None
    };
    hub.latest.mark_changed();
    loop {
        tokio::select! {
        incoming=socket.recv()=>if !matches!(incoming,Some(Ok(Message::Ping(_)|Message::Pong(_)))){break},
        result=hub.latest.changed()=>{
        if result.is_err() || lease.as_ref().is_some_and(|s|!s.valid()){break}
        let snapshot=hub.latest.borrow_and_update().clone();
        if let Some(text)=snapshot && !matches!(timeout(Duration::from_secs(3),socket.send(Message::Text(text.into()))).await,Ok(Ok(()))){break}
        }
        }
    }
}
