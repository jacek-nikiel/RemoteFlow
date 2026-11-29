//! Windows: the security key signs through the system WebAuthn API (webauthn.dll, Windows 10
//! 1903 or newer). Windows shows its own window for the PIN and the touch; programs cannot reach
//! FIDO keys over HID directly without administrator rights. As OpenSSH for Windows does, the
//! SSH message is passed as the client data – WebAuthn hashes it with SHA-256, which is exactly
//! the hash the SSH signature needs. The library is loaded when used, so the program still starts
//! on systems without it.

use super::{Assertion, FidoError, Request};
use std::ffi::c_void;

type Hwnd = isize;
type HResult = i32;

#[repr(C)]
struct ClientData {
    version: u32,
    data_len: u32,
    data: *const u8,
    hash_alg: *const u16,
}

#[repr(C)]
struct Credential {
    version: u32,
    id_len: u32,
    id: *const u8,
    credential_type: *const u16,
}

#[repr(C)]
struct Credentials {
    count: u32,
    list: *const Credential,
}

#[repr(C)]
struct Extensions {
    count: u32,
    list: *const c_void,
}

/// WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS, version 1 fields
#[repr(C)]
struct GetAssertionOptions {
    version: u32,
    timeout_ms: u32,
    credentials: Credentials,
    extensions: Extensions,
    authenticator_attachment: u32,
    user_verification: u32,
    flags: u32,
}

/// WEBAUTHN_ASSERTION (leading fields – the rest is not read)
#[repr(C)]
struct WebAuthnAssertion {
    version: u32,
    auth_data_len: u32,
    auth_data: *const u8,
    signature_len: u32,
    signature: *const u8,
    credential: Credential,
    user_id_len: u32,
    user_id: *const u8,
}

const ATTACHMENT_CROSS_PLATFORM: u32 = 2;
const UV_REQUIRED: u32 = 1;
const UV_DISCOURAGED: u32 = 3;
/// NTE_USER_CANCELLED
const HR_CANCELLED: HResult = 0x8009_0036_u32 as i32;
/// NTE_NOT_FOUND
const HR_NOT_FOUND: HResult = 0x8009_0011_u32 as i32;
/// NTE_DEVICE_NOT_FOUND
const HR_DEVICE_NOT_FOUND: HResult = 0x8009_0035_u32 as i32;

type GetAssertionFn = unsafe extern "system" fn(Hwnd, *const u16, *const ClientData, *const GetAssertionOptions, *mut *mut WebAuthnAssertion) -> HResult;
type FreeAssertionFn = unsafe extern "system" fn(*mut WebAuthnAssertion);
type ErrorNameFn = unsafe extern "system" fn(HResult) -> *const u16;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetForegroundWindow() -> Hwnd;
}

/// Only System32 is searched – never the program's folder (a portable copy may run from
/// Downloads or a USB stick, where a planted webauthn.dll would otherwise be loaded).
const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Api {
    get_assertion: GetAssertionFn,
    free_assertion: FreeAssertionFn,
    error_name: Option<ErrorNameFn>,
}

/// Loaded once; the library stays loaded for the life of the program.
fn api() -> Option<&'static Api> {
    static API: std::sync::OnceLock<Option<Api>> = std::sync::OnceLock::new();
    API.get_or_init(load_api).as_ref()
}

fn load_api() -> Option<Api> {
    // SAFETY: plain Win32 calls; the function pointers are transmuted to their documented
    // signatures (webauthn.h) and the library is never unloaded.
    unsafe {
        let lib = LoadLibraryExW(wide("webauthn.dll").as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if lib.is_null() {
            return None;
        }
        let get = GetProcAddress(lib, b"WebAuthNAuthenticatorGetAssertion\0".as_ptr());
        let free = GetProcAddress(lib, b"WebAuthNFreeAssertion\0".as_ptr());
        if get.is_null() || free.is_null() {
            return None;
        }
        let name = GetProcAddress(lib, b"WebAuthNGetErrorName\0".as_ptr());
        Some(Api {
            get_assertion: std::mem::transmute::<*mut c_void, GetAssertionFn>(get),
            free_assertion: std::mem::transmute::<*mut c_void, FreeAssertionFn>(free),
            error_name: (!name.is_null()).then(|| std::mem::transmute::<*mut c_void, ErrorNameFn>(name)),
        })
    }
}

/// Window the Windows Security dialog belongs to: RemoteFlow's main window when known.
fn owner_window() -> Hwnd {
    use tauri::Manager;
    super::pin::app()
        .and_then(|app| app.get_webview_window("main"))
        .and_then(|w| w.hwnd().ok())
        .map(|h| h.0 as isize)
        // SAFETY: no arguments
        .unwrap_or_else(|| unsafe { GetForegroundWindow() })
}

pub fn sign(req: &Request, message: &[u8]) -> Result<Assertion, FidoError> {
    let api = api().ok_or_else(|| {
        FidoError::Device(
            tr!(
                "brak systemowego WebAuthn (wymagany Windows 10 w wersji 1903 lub nowszej)",
                "the system WebAuthn API is missing (Windows 10 version 1903 or newer is required)"
            )
            .to_string(),
        )
    })?;
    let rp_id = wide(&req.application);
    let sha256 = wide("SHA-256");
    let public_key = wide("public-key");
    let client_data = ClientData { version: 1, data_len: message.len() as u32, data: message.as_ptr(), hash_alg: sha256.as_ptr() };
    let credential = Credential { version: 1, id_len: req.key_handle.len() as u32, id: req.key_handle.as_ptr(), credential_type: public_key.as_ptr() };
    let options = GetAssertionOptions {
        version: 1,
        timeout_ms: 60_000,
        credentials: Credentials { count: 1, list: &credential },
        extensions: Extensions { count: 0, list: std::ptr::null() },
        authenticator_attachment: ATTACHMENT_CROSS_PLATFORM,
        user_verification: if req.user_verification { UV_REQUIRED } else { UV_DISCOURAGED },
        flags: 0,
    };
    let mut result: *mut WebAuthnAssertion = std::ptr::null_mut();
    // SAFETY: every pointer refers to a local that outlives the call; the result is freed below.
    let hr = unsafe { (api.get_assertion)(owner_window(), rp_id.as_ptr(), &client_data, &options, &mut result) };
    if hr != 0 || result.is_null() {
        return Err(match hr {
            HR_CANCELLED => FidoError::Cancelled,
            HR_NOT_FOUND => FidoError::NotThisKey,
            HR_DEVICE_NOT_FOUND => FidoError::NoDevice,
            _ => {
                let name = api
                    .error_name
                    // SAFETY: returns a static NUL-terminated string
                    .map(|f| unsafe {
                        let p = f(hr);
                        if p.is_null() {
                            String::new()
                        } else {
                            let len = (0..).take_while(|&i| *p.add(i) != 0).count();
                            String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
                        }
                    })
                    .unwrap_or_default();
                FidoError::Device(format!("WebAuthn {hr:#010x} {name}"))
            }
        });
    }
    // SAFETY: `result` is a valid assertion until WebAuthNFreeAssertion; a null buffer is never
    // turned into a slice
    let assertion = unsafe {
        let a = &*result;
        let copy = |p: *const u8, len: u32| if p.is_null() || len == 0 { Vec::new() } else { std::slice::from_raw_parts(p, len as usize).to_vec() };
        let auth_data = copy(a.auth_data, a.auth_data_len);
        let signature = copy(a.signature, a.signature_len);
        (api.free_assertion)(result);
        (auth_data, signature)
    };
    if assertion.1.is_empty() {
        return Err(FidoError::Device("WebAuthn: empty signature".into()));
    }
    Assertion::from_auth_data(&req.application, &assertion.0, assertion.1)
}
