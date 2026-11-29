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

#[allow(dead_code)] // used on Windows (owner of the system dialog)
pub fn app() -> Option<&'static tauri::AppHandle> {
    APP.get()
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PinRequest {
    id: String,
    /// Attempts left after a wrong PIN (None on the first request)
    retries: Option<u32>,
}

/// Asks for the PIN and waits for the answer (at most 2 minutes). None = cancelled / no window.
pub fn ask(retries: Option<u32>) -> Option<Zeroizing<String>> {
    let app = APP.get()?;
    let id = uuid::Uuid::new_v4().to_string();
    let (tx, rx) = channel();
    PENDING.lock().ok()?.insert(id.clone(), tx);
    let asked = app.emit("fido-pin-request", PinRequest { id: id.clone(), retries }).is_ok();
    let answer = if asked { rx.recv_timeout(Duration::from_secs(120)).ok().flatten() } else { None };
    if let Ok(mut p) = PENDING.lock() {
        p.remove(&id);
    }
    answer.filter(|p| !p.is_empty())
}

/// Answer of the PIN window (`pin` None = cancelled).
#[tauri::command]
pub fn fido_pin_answer(id: String, pin: Option<String>) {
    let pin = pin.map(Zeroizing::new);
    if let Some(tx) = PENDING.lock().ok().and_then(|mut p| p.remove(&id)) {
        let _ = tx.send(pin);
    }
}
