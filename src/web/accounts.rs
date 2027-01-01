use super::*;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{Extension, routing::post};
use rand::{RngCore, rngs::OsRng};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

/// For this long after signing in, an account may do everything that its role
/// allows. An unused session ends after the same time.
const LIMIT: Duration = Duration::from_secs(28_800);

#[derive(Clone)]
pub(crate) struct Session {
    pub(super) name: String,
    role: String,
    start: Instant,
    limit: Duration,
    /// Milliseconds from `start` to the last use. An open screen counts as use.
    used: Arc<AtomicU64>,
    pub(super) active: Arc<AtomicBool>,
}
impl Session {
    pub(crate) fn valid(&self) -> bool {
        let used = Duration::from_millis(self.used.load(Ordering::Relaxed));
        self.active.load(Ordering::Acquire)
            && self.start.elapsed().saturating_sub(used) < self.limit
    }
    pub(crate) fn touch(&self) {
        let now = u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.used.store(now, Ordering::Relaxed);
    }
    /// A screen that stays open can go on watching, so that alarms never stop
    /// showing. Everything else needs signing in again after the limit.
    fn role(&self) -> &str {
        if self.start.elapsed() < self.limit {
            &self.role
        } else {
            "viewer"
        }
    }
}
#[derive(Clone)]
pub(crate) struct Accounts {
    pub(super) db: SqlitePool,
    pub(super) sessions: Arc<Mutex<HashMap<String, Session>>>,
    attempts: Arc<Mutex<Vec<Instant>>>,
    metrics: Arc<tokio::sync::RwLock<Value>>,
}
impl Accounts {
    pub(crate) async fn find(&self, key: &str) -> Option<Session> {
        let sessions = self.sessions.lock().await;
        let session = sessions.get(key).filter(|s| s.valid())?;
        session.touch();
        Some(session.clone())
    }
    pub(super) async fn log(&self, name: &str, action: &str, status: u16) -> Result<(), Error> {
        sqlx::query("INSERT INTO audit(actor,action,status) VALUES(?,?,?)")
            .bind(name)
            .bind(action)
            .bind(status)
            .execute(&self.db)
            .await
            .map_err(|_| DB)?;
        Ok(())
    }
}
static HASH_LIMIT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
pub(super) async fn hash(password: String) -> Result<String, Error> {
    if !(12..=256).contains(&password.len()) {
        return Err(Error::BAD_REQUEST);
    }
    digest_password(password).await
}
async fn digest_password(password: String) -> Result<String, Error> {
    let permit = HASH_LIMIT
        .try_acquire()
        .map_err(|_| Error::TOO_MANY_REQUESTS)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|p| p.to_string())
            .map_err(|_| DB)
    })
    .await
    .map_err(|_| DB)?
}
pub async fn initialize(db: &SqlitePool) -> Result<bool, crate::Failure> {
    if sqlx::query_scalar::<_, i64>("SELECT count(*) FROM users")
        .fetch_one(db)
        .await?
        > 0
    {
        return Ok(true);
    }
    let digest = if let Some(password) = std::env::var_os("NVR_ADMIN_PASSWORD") {
        hash(
            password
                .into_string()
                .map_err(|_| "password requires UTF-8")?,
        )
        .await
        .map_err(|_| "admin password requires 12–256 bytes")?
    } else if std::env::var_os("NVR_HEALTH_TOKEN").is_some() {
        return Ok(false);
    } else {
        digest_password("admin".into())
            .await
            .map_err(|_| "admin initialization failed")?
    };
    sqlx::query("INSERT INTO users(name,role,password_hash) SELECT 'admin','admin',? WHERE NOT EXISTS(SELECT 1 FROM users)")
        .bind(digest)
        .execute(db)
        .await?;
    Ok(true)
}
pub fn router(db: SqlitePool, extra: Router) -> Router {
    let a = Accounts {
        db: db.clone(),
        sessions: Default::default(),
        attempts: Default::default(),
        metrics: Default::default(),
    };
    monitor(a.clone());
    build(a, extra)
}
fn build(a: Accounts, extra: Router) -> Router {
    let db = a.db.clone();
    let ws = crate::scada::web::stream::routes(db.clone(), None, Some(a.clone()));
    let gated = Router::new()
        .route("/api/logout", post(logout))
        .route("/api/users", get(users).post(update))
        .route("/api/audit", get(audit))
        .route("/api/system", get(system))
        .with_state(a.clone())
        .merge(super::media(db.clone(), extra))
        .merge(super::devices::routes(db.clone()))
        .merge(super::transfer::routes(a.clone()))
        .merge(super::programs::routes(a.clone()))
        .merge(super::parameters::routes(a.clone()))
        .merge(crate::scada::web::data_routes(db))
        .layer(middleware::from_fn_with_state(a.clone(), gate));
    super::public()
        .route(
            "/devices.js",
            get(|| async {
                (
                    [("content-type", "text/javascript; charset=utf-8")],
                    include_str!("../../www/devices.js"),
                )
            }),
        )
        .merge(ws)
        .merge(gated)
        .route("/api/login", post(login).with_state(a))
        .route(
            "/accounts.js",
            get(|| async {
                (
                    [("content-type", "text/javascript; charset=utf-8")],
                    include_str!("../../www/accounts.js"),
                )
            }),
        )
        .layer(DefaultBodyLimit::max(65536))
        .layer(middleware::map_response(|mut r: Response| async move {
            r.headers_mut()
                .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
            r
        }))
}
async fn gate(State(a): State<Accounts>, mut req: Request, next: Next) -> Result<Response, Error> {
    let key = req
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or(Error::UNAUTHORIZED)?;
    let session = a.find(key).await.ok_or(Error::UNAUTHORIZED)?;
    let path = req.uri().path();
    let route = req
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .ok_or(Error::FORBIDDEN)?
        .as_str();
    let reading = req.method() == "GET";
    let permits = |role: &str| match route {
        "/api/devices" | "/api/users" | "/api/audit" | "/api/settings/csv" | "/api/programs" => {
            role == "admin"
        }
        "/api/scada/layout"
        | "/api/scada/styles"
        | "/api/scada/groups"
        | "/api/scada/images"
        | "/api/scada/images/{id}" => reading || role == "admin",
        "/api/programs/run" | "/api/parameters/{id}" => role != "viewer",
        "/api/system" => role != "viewer",
        "/api/scada/alarms/ack" | "/api/scada/alarms/{id}/ack" => role != "viewer",
        "/api/logout"
        | "/api/offer"
        | "/health"
        | "/api/camera-names"
        | "/api/cameras"
        | "/api/archive-cameras"
        | "/api/recordings"
        | "/api/events/{id}/recordings"
        | "/api/recordings/{id}"
        | "/api/scada/names"
        | "/api/scada/tags"
        | "/api/events/{id}/clips/{recording}"
        | "/api/scada/alarms"
        | "/api/scada/alarms/{id}/replay"
        | "/api/scada/trend"
        | "/api/scada/alarm-log"
        | "/api/scada/history" => true,
        _ => false,
    };
    let allowed = permits(session.role());
    // The role is right, but signing in was too long ago.
    let late = !allowed && permits(&session.role);
    let action = format!("{} {}", req.method(), path);
    let log = !allowed
        || !req.method().is_safe()
        || path.starts_with("/api/recordings/")
        || route == "/api/events/{id}/clips/{recording}"
        || path == "/api/audit"
        || path == "/api/settings/csv";
    if !allowed {
        let code = if late {
            Error::UNAUTHORIZED
        } else {
            Error::FORBIDDEN
        };
        a.log(&session.name, &action, code.as_u16()).await?;
        return Err(code);
    }
    req.extensions_mut().insert(session.clone());
    let response = next.run(req).await;
    if log {
        a.log(&session.name, &action, response.status().as_u16())
            .await?
    }
    Ok(response)
}
#[derive(Deserialize)]
struct Login {
    name: String,
    password: String,
}
async fn login(State(a): State<Accounts>, Json(input): Json<Login>) -> Result<Json<Value>, Error> {
    let mut attempts = a.attempts.lock().await;
    attempts.retain(|t| t.elapsed() < Duration::from_secs(60));
    if attempts.len() >= 20 {
        return Err(Error::TOO_MANY_REQUESTS);
    }
    attempts.push(Instant::now());
    drop(attempts);
    let name = input.name;
    if !valid_name(&name) || input.password.len() > 256 {
        return Err(Error::BAD_REQUEST);
    }
    let row: Option<(String, String, bool)> =
        sqlx::query_as("SELECT password_hash,role,enabled FROM users WHERE name=?")
            .bind(&name)
            .fetch_optional(&a.db)
            .await
            .map_err(|_| DB)?;
    let digest = match &row {
        Some(r) => r.0.clone(),
        None => sqlx::query_scalar("SELECT password_hash FROM users WHERE name='admin'")
            .fetch_one(&a.db)
            .await
            .map_err(|_| DB)?,
    };
    let permit = HASH_LIMIT
        .try_acquire()
        .map_err(|_| Error::TOO_MANY_REQUESTS)?;
    let ok = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        PasswordHash::new(&digest).is_ok_and(|h| {
            Argon2::default()
                .verify_password(input.password.as_bytes(), &h)
                .is_ok()
        })
    })
    .await
    .map_err(|_| DB)?;
    let mut sessions = a.sessions.lock().await;
    let current: Option<(String, String, bool)> =
        sqlx::query_as("SELECT password_hash,role,enabled FROM users WHERE name=?")
            .bind(&name)
            .fetch_optional(&a.db)
            .await
            .map_err(|_| DB)?;
    if !ok || current != row || !matches!(row, Some((_, _, true))) {
        a.log(&name, "login", 401).await?;
        return Err(Error::UNAUTHORIZED);
    }
    let (_, role, _) = row.ok_or(DB)?;
    sessions.retain(|_, s| s.valid());
    if sessions.len() >= 256 {
        return Err(Error::TOO_MANY_REQUESTS);
    }
    let mut bytes = [0; 32];
    OsRng.fill_bytes(&mut bytes);
    let key = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    a.log(&name, "login", 200).await?;
    sessions.insert(
        key.clone(),
        Session {
            name,
            role: role.clone(),
            start: Instant::now(),
            limit: LIMIT,
            used: Default::default(),
            active: Arc::new(AtomicBool::new(true)),
        },
    );
    Ok(Json(json!({"token":key,"role":role})))
}
async fn logout(Extension(s): Extension<Session>) {
    s.active.store(false, Ordering::Release)
}
async fn users(State(a): State<Accounts>) -> Result<Json<Vec<(String, String, bool)>>, Error> {
    sqlx::query_as("SELECT name,role,enabled FROM users ORDER BY name")
        .fetch_all(&a.db)
        .await
        .map(Json)
        .map_err(|_| DB)
}
pub(super) fn valid_name(name: &str) -> bool {
    (1..=48).contains(&name.len())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
}
#[derive(Deserialize)]
struct Edit {
    name: String,
    password: Option<String>,
    role: String,
    enabled: bool,
}
async fn update(
    State(a): State<Accounts>,
    Extension(s): Extension<Session>,
    Json(e): Json<Edit>,
) -> Result<(), Error> {
    if !valid_name(&e.name)
        || !matches!(e.role.as_str(), "admin" | "operator" | "viewer")
        || e.name == s.name && (!e.enabled || e.role != "admin")
    {
        return Err(Error::BAD_REQUEST);
    }
    let digest = match e.password {
        Some(p) => Some(hash(p).await?),
        None => None,
    };
    let mut sessions = a.sessions.lock().await;
    if !s.valid() {
        return Err(Error::UNAUTHORIZED);
    }
    let mut tx = a.db.begin().await.map_err(|_| DB)?;
    if let Some(h) = &digest {
        sqlx::query("INSERT INTO users(name,role,enabled,password_hash) VALUES(?,?,?,?) ON CONFLICT(name) DO UPDATE SET role=excluded.role,enabled=excluded.enabled,password_hash=excluded.password_hash").bind(&e.name).bind(&e.role).bind(e.enabled).bind(h).execute(&mut *tx).await.map_err(|_|DB)?;
    } else if sqlx::query("UPDATE users SET role=?,enabled=? WHERE name=?")
        .bind(&e.role)
        .bind(e.enabled)
        .bind(&e.name)
        .execute(&mut *tx)
        .await
        .map_err(|_| DB)?
        .rows_affected()
        == 0
    {
        return Err(Error::BAD_REQUEST);
    }
    sqlx::query("INSERT INTO audit(actor,action,status) VALUES(?,?,200)")
        .bind(&s.name)
        .bind(format!(
            "user {} role={} enabled={} password_changed={}",
            e.name,
            e.role,
            e.enabled,
            digest.is_some()
        ))
        .execute(&mut *tx)
        .await
        .map_err(|_| DB)?;
    tx.commit().await.map_err(|_| DB)?;
    for session in sessions.values_mut().filter(|v| v.name == e.name) {
        session.active.store(false, Ordering::Release)
    }
    Ok(())
}
type AuditRows = Vec<(String, String, String, u16)>;
async fn audit(State(a): State<Accounts>) -> Result<Json<AuditRows>, Error> {
    sqlx::query_as("SELECT at_utc,actor,action,status FROM audit ORDER BY id DESC LIMIT 100")
        .fetch_all(&a.db)
        .await
        .map(Json)
        .map_err(|_| DB)
}
async fn system(State(a): State<Accounts>) -> Json<Value> {
    Json(a.metrics.read().await.clone())
}
fn monitor(a: Accounts) {
    tokio::spawn(async move {
        let mut sys = sysinfo::System::new();
        let mut net = sysinfo::Networks::new();
        loop {
            let sample = tokio::task::spawn_blocking(move || {
                sys.refresh_cpu_usage();
                sys.refresh_memory();
                net.refresh(true);
                let pid = sysinfo::Pid::from_u32(std::process::id());
                sys.refresh_processes_specifics(
                    sysinfo::ProcessesToUpdate::Some(&[pid]),
                    true,
                    sysinfo::ProcessRefreshKind::nothing().with_disk_usage(),
                );
                let written = sys.process(pid).map(|p| p.disk_usage().total_written_bytes);
                let disks = sysinfo::Disks::new_with_refreshed_list();
                let free = disks
                    .iter()
                    .map(|d| (d.mount_point().display().to_string(), d.available_space()))
                    .collect::<Vec<_>>();
                let rx = net.values().map(|n| n.total_received()).sum::<u64>();
                let tx = net.values().map(|n| n.total_transmitted()).sum::<u64>();
                let v = json!({
                   "cpu_percent":sys.global_cpu_usage(),
                   "ram_used_bytes":sys.used_memory(),
                   "ram_total_bytes":sys.total_memory(),
                   "disk_free_bytes":free,
                   "process_written_bytes":written,
                   "rx_bytes":rx,"tx_bytes":tx
                });
                (sys, net, v)
            })
            .await;
            let Ok((s, n, v)) = sample else { break };
            sys = s;
            net = n;
            *a.metrics.write().await = v;
            tokio::select! {_=a.db.close_event()=>break,_=tokio::time::sleep(Duration::from_secs(5))=>{}}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use tower::ServiceExt;

    async fn call(app: &Router, path: &str, key: &str, body: Option<Value>) -> (u16, Value) {
        let mut request = Request::builder()
            .uri(path)
            .header("content-type", "application/json");
        if !key.is_empty() {
            request = request.header(AUTHORIZATION, format!("Bearer {key}"));
        }
        let request = match body {
            Some(value) => request.method("POST").body(Body::from(value.to_string())),
            None => request.body(Body::empty()),
        };
        let response = app.clone().oneshot(request.unwrap()).await.unwrap();
        let code = response.status().as_u16();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap();
        (code, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    #[tokio::test]
    async fn an_open_screen_goes_on_watching() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let db = crate::storage::open(path.to_str().unwrap()).await.unwrap();
        let digest = digest_password("test password".into()).await.unwrap();
        sqlx::query("INSERT INTO users(name,role,password_hash) VALUES('boss','admin',?)")
            .bind(digest)
            .execute(&db)
            .await
            .unwrap();
        let accounts = Accounts {
            db,
            sessions: Default::default(),
            attempts: Default::default(),
            metrics: Default::default(),
        };
        let app = build(accounts.clone(), Router::new());
        let login = json!({"name":"boss","password":"test password"});
        let (code, reply) = call(&app, "/api/login", "", Some(login)).await;
        assert_eq!((code, &reply["role"]), (200, &json!("admin")));
        let key = reply["token"].as_str().unwrap().to_owned();
        assert_eq!(call(&app, "/api/users", &key, None).await.0, 200);

        let limit = Duration::from_millis(1500);
        accounts.sessions.lock().await.get_mut(&key).unwrap().limit = limit;
        // In use all the time, and longer than the limit in all.
        for _ in 0..4 {
            tokio::time::sleep(limit / 3).await;
            assert_eq!(call(&app, "/api/scada/tags", &key, None).await.0, 200);
        }
        // Watching goes on, but managing needs signing in again.
        assert_eq!(call(&app, "/api/users", &key, None).await.0, 401);
        assert_eq!(
            call(&app, "/api/scada/groups", &key, Some(json!([])))
                .await
                .0,
            401
        );
        assert_eq!(call(&app, "/api/scada/groups", &key, None).await.0, 200);
        // Without any use, the session ends.
        tokio::time::sleep(limit + Duration::from_millis(200)).await;
        assert_eq!(call(&app, "/api/scada/tags", &key, None).await.0, 401);
    }
}
