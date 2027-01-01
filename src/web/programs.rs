//! Runs programs from one folder when a graphic asks for it.
//!
//! The browser names the graphic and the action that it shows. The action must be
//! the one in the stored mimic, which only an admin can save. So a screen with an
//! older drawing cannot start something else than it says.
use super::{
    accounts::{Accounts, Session},
    *,
};
use axum::{Extension, routing::post};
use serde_json::{Value, json};
use std::{
    path::{Path as FilePath, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::{Child, Command},
    task::JoinHandle,
    time::timeout,
};

const LIMIT: Duration = Duration::from_secs(60);
/// How long to wait for the rest of the output once the program has ended.
const REST: Duration = Duration::from_millis(300);
const OUTPUT: usize = 8 * 1024;
static RUNNING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

type Problem = (StatusCode, String);
fn problem(code: StatusCode, text: &str) -> Problem {
    (code, text.into())
}

pub(super) fn routes(accounts: Accounts) -> Router {
    Router::new()
        .route("/api/programs", get(list))
        .route("/api/programs/run", post(run))
        .with_state(accounts)
}

/// A plain file name that the system can run, without any folder.
pub(crate) fn valid_name(name: &str) -> bool {
    let plain = !name.starts_with(['.', ' ', '-'])
        && !name.ends_with(['.', ' '])
        && name.chars().count() <= 100
        && !name
            .chars()
            .any(|c| c.is_control() || "/\\:*?\"<>|%".contains(c));
    let kind = name
        .rsplit_once('.')
        .map(|(_, kind)| kind.to_ascii_lowercase());
    let known = matches!(kind.as_deref(), Some("exe" | "bat" | "cmd" | "ps1"));
    plain && !name.is_empty() && (known || cfg!(not(windows)))
}

/// Links that lead out of the folder do not count.
async fn locate(name: &str) -> Option<PathBuf> {
    if !valid_name(name) {
        return None;
    }
    let folder = tokio::fs::canonicalize(crate::config::program_dir())
        .await
        .ok()?;
    let file = tokio::fs::canonicalize(folder.join(name)).await.ok()?;
    let inside = file.parent() == Some(folder.as_path());
    (inside && tokio::fs::metadata(&file).await.ok()?.is_file()).then_some(file)
}

async fn list() -> Json<Value> {
    let folder = std::path::absolute(crate::config::program_dir()).unwrap_or_default();
    let mut files = Vec::new();
    if let Ok(mut entries) = tokio::fs::read_dir(&folder).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            let name = entry.file_name().to_string_lossy().into_owned();
            if files.len() < 500 && locate(&name).await.is_some() {
                files.push(name);
            }
        }
    }
    files.sort();
    Json(json!({"folder":folder.display().to_string(),"files":files}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trigger {
    page: String,
    key: String,
    /// As the screen shows it.
    action: Value,
}

type Output = Arc<Mutex<Vec<u8>>>;

/// Keeps the start of the output. Something that the program leaves running may
/// go on writing, and would fail without a reader, so this reads to the end.
fn capture(from: Option<impl AsyncRead + Unpin + Send + 'static>) -> (Output, JoinHandle<()>) {
    let kept = Output::default();
    let copy = kept.clone();
    let task = tokio::spawn(async move {
        let Some(mut from) = from else { return };
        let mut part = [0; 4096];
        while let Ok(count @ 1..) = from.read(&mut part).await {
            let Ok(mut kept) = copy.lock() else { return };
            let room = OUTPUT - kept.len();
            kept.extend_from_slice(&part[..count.min(room)]);
        }
    });
    (kept, task)
}

fn decode(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.into(),
        // Only the last character was cut off.
        Err(e) if e.error_len().is_none() && e.valid_up_to() > 0 => {
            String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into()
        }
        Err(_) => system_text(bytes),
    }
}
/// Console programs on Windows write in the code page of the system, for example Big5.
#[cfg(windows)]
fn system_text(bytes: &[u8]) -> String {
    use windows_sys::Win32::Globalization::{CP_OEMCP, MultiByteToWideChar};
    // No code page needs more UTF-16 units than bytes.
    let mut wide = vec![0u16; bytes.len()];
    let Ok(length) = i32::try_from(bytes.len()) else {
        return String::new();
    };
    // SAFETY: both pointers belong to buffers of the given length.
    let count = unsafe {
        MultiByteToWideChar(
            CP_OEMCP,
            0,
            bytes.as_ptr(),
            length,
            wide.as_mut_ptr(),
            length,
        )
    };
    String::from_utf16_lossy(&wide[..usize::try_from(count).unwrap_or(0)])
}
#[cfg(not(windows))]
fn system_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into()
}

#[cfg(windows)]
const NO_WINDOW: u32 = 0x0800_0000;

/// Secrets of the service, such as passwords in its environment, stay here.
fn command(file: &FilePath, args: &[String]) -> Command {
    // Batch files do not understand the \\?\ form of a path.
    let text = file.to_string_lossy();
    let plain = PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text));
    let script = plain
        .extension()
        .is_some_and(|kind| cfg!(windows) && kind.eq_ignore_ascii_case("ps1"));
    let mut command = if script {
        let mut shell = Command::new("powershell.exe");
        shell
            .args(["-NoProfile", "-NonInteractive", "-File"])
            .arg(&plain);
        shell
    } else {
        Command::new(&plain)
    };
    command.args(args).env_clear();
    for name in [
        "PATH",
        "PATHEXT",
        "SystemRoot",
        "windir",
        "SystemDrive",
        "ComSpec",
        "TEMP",
        "TMP",
        "HOME",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "ProgramData",
        "ProgramFiles",
        "PSModulePath",
        "LANG",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
    ] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    if let Some(folder) = plain.parent() {
        command.current_dir(folder);
    }
    #[cfg(windows)]
    command.creation_flags(NO_WINDOW);
    // A group of its own can be ended as a whole.
    #[cfg(unix)]
    command.process_group(0);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// Ends a program together with what it started.
async fn end(child: &mut Child) {
    if let Some(id) = child.id() {
        #[cfg(windows)]
        let mut tool = {
            let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
            let mut tool = Command::new(FilePath::new(&root).join(r"System32\taskkill.exe"));
            tool.args(["/T", "/F", "/PID", &id.to_string()])
                .creation_flags(NO_WINDOW);
            tool
        };
        #[cfg(unix)]
        let mut tool = {
            let mut tool = Command::new("kill");
            tool.args(["-KILL", "--", &format!("-{id}")]);
            tool
        };
        tool.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let _ = timeout(Duration::from_secs(5), tool.status()).await;
    }
    // Should the tool be missing, at least the program itself ends.
    let _ = child.kill().await;
}

enum Failed {
    Start(std::io::Error),
    Wait,
    Late,
}

/// Runs a program to its end. What it leaves running on purpose goes on.
async fn execute(
    file: &FilePath,
    args: &[String],
    limit: Duration,
) -> Result<(i32, String), Failed> {
    let mut child = command(file, args).spawn().map_err(Failed::Start)?;
    let (out, first) = capture(child.stdout.take());
    let (err, second) = capture(child.stderr.take());
    let status = match timeout(limit, child.wait()).await {
        Ok(status) => status.map_err(|_| Failed::Wait)?,
        Err(_) => {
            end(&mut child).await;
            return Err(Failed::Late);
        }
    };
    let _ = timeout(REST, async { tokio::join!(first, second) }).await;
    let text = |kept: Output| kept.lock().map(|b| decode(&b)).unwrap_or_default();
    let (out, err) = (text(out), text(err));
    let output = if out.trim().is_empty() { err } else { out };
    Ok((status.code().unwrap_or(-1), output.trim().to_owned()))
}

async fn run(
    State(a): State<Accounts>,
    Extension(session): Extension<Session>,
    Json(trigger): Json<Trigger>,
) -> Result<Json<Value>, Problem> {
    let storage = |_| problem(DB, "資料庫讀寫失敗");
    let mut db = a.db.acquire().await.map_err(|_| storage(DB))?;
    let layout = crate::scada::web::layout::load(&mut db)
        .await
        .map_err(storage)?;
    drop(db);
    let find = |list: &Value, field: &str, wanted: &str| {
        list.as_array()?
            .iter()
            .find(|x| x[field] == wanted)
            .cloned()
    };
    let action = trigger.action;
    let known = find(&layout["pages"], "id", &trigger.page)
        .and_then(|page| find(&page["widgets"], "key", &trigger.key))
        .is_some_and(|w| {
            w["actions"]
                .as_array()
                .is_some_and(|all| all.contains(&action))
        });
    if !known || action["do"] != "program" {
        return Err(problem(
            StatusCode::CONFLICT,
            "圖面已經變更，請重新載入畫面後再執行",
        ));
    }
    let name = action["program"].as_str().unwrap_or_default().to_owned();
    let args: Vec<String> = action["args"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|arg| arg.as_str().map(Into::into))
        .collect();
    let file = locate(&name)
        .await
        .ok_or_else(|| problem(MISSING, &format!("程式資料夾內找不到 {name}")))?;
    let permit = RUNNING.try_acquire().map_err(|_| {
        problem(
            StatusCode::TOO_MANY_REQUESTS,
            "同時執行的程式過多，請稍後再試",
        )
    })?;
    // Written first, so that a program never runs without a record.
    a.log(&session.name, &format!("program {name} started"), 202)
        .await
        .map_err(storage)?;
    // A task of its own: the program finishes even when the screen is closed.
    let work = tokio::spawn(async move {
        let _permit = permit;
        let (note, code, reply) = match execute(&file, &args, LIMIT).await {
            Ok((code, output)) => (
                format!("ended code={code}"),
                StatusCode::OK,
                Ok(Json(json!({"program":name,"code":code,"output":output}))),
            ),
            Err(failed) => {
                let (note, code, text) = match failed {
                    Failed::Start(e) => {
                        tracing::warn!(program = name, error = %e, "program did not start");
                        ("did not start", DB, format!("{name} 無法啟動"))
                    }
                    Failed::Wait => ("failed", DB, format!("{name} 執行失敗")),
                    Failed::Late => (
                        "stopped after the time limit",
                        StatusCode::GATEWAY_TIMEOUT,
                        format!("{name} 超過 60 秒，已連同它啟動的程式一起停止"),
                    ),
                };
                (note.into(), code, Err((code, text)))
            }
        };
        let note = format!("program {name} {note}");
        let logged = a.log(&session.name, &note, code.as_u16()).await;
        logged.map_err(storage).and(reply)
    });
    work.await.map_err(|_| problem(DB, "程式執行失敗"))?
}

#[test]
fn only_plain_names_in_the_folder() {
    assert!(valid_name("report.bat") && valid_name("匯出 報表.exe"));
    for bad in [
        "", ".", "..", "../a.bat", "a\\b.bat", "c:a.exe", "a.bat ", ".a.bat", "-a.bat", "a\n.bat",
    ] {
        assert!(!valid_name(bad), "{bad}");
    }
    #[cfg(windows)]
    assert!(!valid_name("a.txt") && !valid_name("a"));
}

#[test]
fn output_is_readable() {
    assert_eq!(decode("完成 ok".as_bytes()), "完成 ok");
    // The limit can cut the last character in two.
    assert_eq!(decode(&"完成".as_bytes()[..5]), "完");
    assert_eq!(decode(b""), "");
    #[cfg(windows)]
    // SAFETY: this call has no conditions.
    if unsafe { windows_sys::Win32::Globalization::GetOEMCP() } == 950 {
        assert_eq!(decode(b"\xa7\xb9\xa6\xa8 ok"), "完成 ok");
    }
}

#[cfg(windows)]
#[tokio::test]
async fn programs_end_as_a_whole_or_leave_others_running() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let file = dir.path().join(name);
        std::fs::write(&file, text.replace('\n', "\r\n")).unwrap();
        file
    };
    // What a program starts and leaves behind does not hold up the answer.
    let launch = write(
        "launch.bat",
        "@echo off\nstart /b cmd /c \"ping -n 4 127.0.0.1 >nul & echo x>left.txt\"\necho %~1\nexit /b 3\n",
    );
    let before = std::time::Instant::now();
    let done = execute(&launch, &["a b".into()], LIMIT).await;
    assert!(matches!(&done, Ok((3, text)) if text == "a b"));
    assert!(before.elapsed() < Duration::from_secs(3));
    // After the limit, nothing of the program goes on.
    let slow = write(
        "slow.bat",
        "@echo off\nstart /b cmd /c \"ping -n 4 127.0.0.1 >nul & echo x>late.txt\"\nping -n 30 127.0.0.1 >nul\n",
    );
    let done = execute(&slow, &[], Duration::from_millis(700)).await;
    assert!(matches!(done, Err(Failed::Late)));
    tokio::time::sleep(Duration::from_millis(4500)).await;
    assert!(dir.path().join("left.txt").exists());
    assert!(!dir.path().join("late.txt").exists());
}
