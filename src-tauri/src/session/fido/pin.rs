//! Security key PIN asked in a RemoteFlow window while a connection waits (Linux; on Windows
//! the system window asks). The backend emits `fido-pin-request`; the window answers with the
//! `fido_pin_answer` command. Nothing is stored – the PIN goes straight to the key.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Duration;
use tauri::Emitter;
use zeroize::Zeroizing;

static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
static PENDING: LazyLock<Mutex<HashMap<String, Sender<Option<Zeroizing<String>>>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn init(app: tauri::AppHandle) {
    let _ = APP.set(app);
}

pub fn app() -> Option<&'static tauri::AppHandle> {
    APP.get()
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PinRequest {
    id: String,
    /// Attempts left after a wrong PIN (None on the first request)
    retries: Option<u32>,
    /// Name of the security key ("YubiKey 5 NFC"), when known
    device: String,
}

/// How long the PIN window waits for an answer.
const PIN_TIMEOUT: Duration = Duration::from_secs(120);

/// Asks for the PIN and waits for the answer (at most 2 minutes). None = cancelled / no window /
/// the login was abandoned meanwhile (the window then closes).
pub fn ask(retries: Option<u32>, device: &str) -> Option<Zeroizing<String>> {
    let app = APP.get()?;
    if crate::session::agent::aborted() {
        return None;
    }
    let abort = crate::session::agent::abort_flag();
    let id = uuid::Uuid::new_v4().to_string();
    let (tx, rx) = channel();
    PENDING.lock().ok()?.insert(id.clone(), tx);
    let asked = app.emit("fido-pin-request", PinRequest { id: id.clone(), retries, device: device.to_string() }).is_ok();
    let started = std::time::Instant::now();
    let mut answer = None;
    while asked && started.elapsed() < PIN_TIMEOUT {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(a) => {
                answer = a;
                break;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if abort.as_ref().is_some_and(|f| f.load(std::sync::atomic::Ordering::SeqCst)) {
                    break;
                }
            }
        }
    }
    let still_open = PENDING.lock().ok().and_then(|mut p| p.remove(&id)).is_some();
    if still_open {
        // Timed out or abandoned: close this request's window
        let _ = app.emit("fido-pin-cancel", Some(id));
    }
    answer.filter(|p| !p.is_empty())
}

/// A security key message for a login without a terminal (SFTP window, RDP through a jump host).
pub fn notice(text: &str) {
    // The terminal formatting (colours, line breaks) is left out
    let mut plain = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else if c != '\r' && c != '\n' {
            plain.push(c);
        }
    }
    if let Some(app) = APP.get() {
        let _ = app.emit("security-key-notice", plain.trim().to_string());
    }
}

/// Cancels every waiting PIN request (vault locked): the connections stop waiting and the PIN
/// window closes (`fido-pin-cancel`).
pub fn cancel_all() {
    let pending: Vec<_> = PENDING.lock().map(|mut p| p.drain().collect()).unwrap_or_default();
    if pending.is_empty() {
        return;
    }
    for (_, tx) in pending {
        let _ = tx.send(None);
    }
    if let Some(app) = APP.get() {
        let _ = app.emit("fido-pin-cancel", None::<String>);
    }
}

/// Answer of the PIN window (`pin` None = cancelled).
#[tauri::command]
pub fn fido_pin_answer(id: String, pin: Option<String>) {
    let pin = pin.map(Zeroizing::new);
    if let Some(tx) = PENDING.lock().ok().and_then(|mut p| p.remove(&id)) {
        let _ = tx.send(pin);
    }
}
