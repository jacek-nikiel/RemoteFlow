//! FIDO2 / U2F security keys (`sk-ssh-ed25519@openssh.com`, `sk-ecdsa-sha2-nistp256@openssh.com`,
//! e.g. YubiKey) used directly – without the SSH agent. The key file made by
//! `ssh-keygen -t ed25519-sk` holds only a key handle; the signature comes from the security key:
//! on Windows through the system WebAuthn API (webauthn.dll – Windows shows its own window for
//! the PIN and the touch), on Linux over USB HID (hidraw, CTAP2 / U2F, see ctap.rs; the PIN is
//! asked in RemoteFlow).
//!
//! The SSH signature for these keys is `string(signature) byte(flags) uint32(counter)`, made by
//! the key over SHA256(application) | flags | counter | SHA256(message) – the same bytes a
//! WebAuthn assertion signs with SHA256(message) as the client data hash.

mod cbor;
pub mod ctap;
#[cfg(target_os = "linux")]
mod linux;
pub mod pin;
#[cfg(target_os = "windows")]
mod windows;

use sha2::{Digest, Sha256};
use ssh_key::private::KeypairData;
use std::ffi::{c_int, c_uchar, c_void};

/// One signature request: the key file's application ("ssh:"), key handle and flags.
#[derive(Clone, Debug)]
pub struct Request {
    pub application: String,
    pub key_handle: Vec<u8>,
    /// Touch required (key flag 0x01; keys made with `-O no-touch-required` lack it)
    pub user_presence: bool,
    /// PIN / biometrics required (key flag 0x04, `-O verify-required`)
    pub user_verification: bool,
}

/// Result of the key: flags and counter as signed, the signature (Ed25519: 64 bytes; ECDSA: DER).
#[derive(Debug)]
pub struct Assertion {
    pub flags: u8,
    pub counter: u32,
    pub signature: Vec<u8>,
}

impl Assertion {
    /// From WebAuthn / CTAP2 authenticator data (rpIdHash | flags | counter | …).
    pub fn from_auth_data(application: &str, auth_data: &[u8], signature: Vec<u8>) -> Result<Assertion, FidoError> {
        if auth_data.len() < 37 || auth_data[..32] != Sha256::digest(application.as_bytes())[..] {
            return Err(FidoError::Device("authenticator data".into()));
        }
        Ok(Assertion {
            flags: auth_data[32],
            counter: u32::from_be_bytes([auth_data[33], auth_data[34], auth_data[35], auth_data[36]]),
            signature,
        })
    }
}

#[derive(Debug)]
pub enum FidoError {
    NoDevice,
    NotThisKey,
    Timeout,
    Cancelled,
    PinBlocked,
    PinNotSet,
    Unsupported,
    Device(String),
}

impl FidoError {
    pub fn message(&self) -> String {
        match self {
            FidoError::NoDevice => tr!(
                "Nie znaleziono klucza bezpieczeństwa FIDO2 – podłącz klucz. Na Linuksie program potrzebuje dostępu do /dev/hidraw* (reguły udev, np. z pakietu libfido2).",
                "No FIDO2 security key was found – plug in the key. On Linux the program needs access to /dev/hidraw* (udev rules, e.g. from the libfido2 package)."
            )
            .to_string(),
            FidoError::NotThisKey => tr!(
                "Podłączony klucz bezpieczeństwa nie zawiera tego klucza SSH (inny klucz FIDO2?).",
                "The plugged-in security key does not hold this SSH key (a different FIDO2 key?)."
            )
            .to_string(),
            FidoError::Timeout => tr!("Nie dotknięto klucza bezpieczeństwa w czasie.", "The security key was not touched in time.").to_string(),
            FidoError::Cancelled => tr!("Anulowano użycie klucza bezpieczeństwa.", "Use of the security key was cancelled.").to_string(),
            FidoError::PinBlocked => tr!(
                "PIN klucza bezpieczeństwa jest zablokowany (za dużo błędnych prób). Odłącz i podłącz klucz albo odblokuj go narzędziem producenta.",
                "The security key PIN is blocked (too many wrong attempts). Unplug and plug in the key, or unblock it with the vendor's tool."
            )
            .to_string(),
            FidoError::PinNotSet => tr!(
                "Ten klucz SSH wymaga weryfikacji (PIN), a na kluczu bezpieczeństwa nie ustawiono PIN-u.",
                "This SSH key requires verification (PIN), but no PIN is set on the security key."
            )
            .to_string(),
            FidoError::Unsupported => tr!(
                "Klucze bezpieczeństwa FIDO2 bez agenta działają na Windows i Linuksie – tu użyj agenta SSH.",
                "FIDO2 security keys without the agent work on Windows and Linux – use the SSH agent here."
            )
            .to_string(),
            FidoError::Device(e) => tr!("Błąd klucza bezpieczeństwa: {}", "Security key error: {}", e),
        }
    }
}

/// `string(r || s as mpints)` content for ECDSA from a DER signature.
fn ecdsa_ssh_signature(der: &[u8]) -> Result<Vec<u8>, FidoError> {
    let sig = p256::ecdsa::Signature::from_der(der).map_err(|_| FidoError::Device("ECDSA signature".into()))?;
    let (r, s) = sig.split_bytes();
    let mut out = Vec::new();
    for part in [r.as_slice(), s.as_slice()] {
        let trimmed: &[u8] = {
            let first = part.iter().position(|&b| b != 0).unwrap_or(part.len());
            &part[first..]
        };
        let mut m = Vec::with_capacity(trimmed.len() + 1);
        if trimmed.first().is_some_and(|b| b & 0x80 != 0) {
            m.push(0);
        }
        m.extend_from_slice(trimmed);
        out.extend_from_slice(&(m.len() as u32).to_be_bytes());
        out.extend_from_slice(&m);
    }
    Ok(out)
}

/// The bytes libssh2 puts after `string(key type)` in the signature: string(sig) flags counter.
fn ssh_signature_tail(ecdsa: bool, a: &Assertion) -> Result<Vec<u8>, FidoError> {
    let sig = if ecdsa {
        ecdsa_ssh_signature(&a.signature)?
    } else {
        if a.signature.len() != 64 {
            return Err(FidoError::Device("Ed25519 signature".into()));
        }
        a.signature.clone()
    };
    let mut out = Vec::with_capacity(sig.len() + 9);
    out.extend_from_slice(&(sig.len() as u32).to_be_bytes());
    out.extend_from_slice(&sig);
    out.push(a.flags);
    out.extend_from_slice(&a.counter.to_be_bytes());
    Ok(out)
}

/// Shown in the connecting tab's terminal; the PIN is asked in a RemoteFlow window. Not used on
/// Windows, where the system window asks for the touch and the PIN.
#[cfg(not(target_os = "windows"))]
struct AppUi;

#[cfg(not(target_os = "windows"))]
impl ctap::Ui for AppUi {
    fn touch(&self) {
        crate::session::agent::notify(
            tr!("\r\n\x1b[1;33m🔑 Dotknij klucza bezpieczeństwa…\x1b[0m\r\n", "\r\n\x1b[1;33m🔑 Touch your security key…\x1b[0m\r\n").to_string(),
        );
    }
    fn pin(&self, retries: Option<u32>, device: &str) -> Option<zeroize::Zeroizing<String>> {
        pin::ask(retries, device)
    }
}

/// One security key operation at a time: two tabs logging in together would interleave their
/// messages on the same USB device (CTAPHID "channel busy") or open two Windows Security windows.
static KEY_IN_USE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Signs with the platform's way to the security key (queued behind other logins; the login
/// time limit is paused meanwhile – the user may be typing a PIN for another tab).
fn sign(req: &Request, message: &[u8]) -> Result<Assertion, FidoError> {
    let _wait = crate::session::agent::UserWait::begin();
    if crate::session::agent::aborted() {
        return Err(FidoError::Cancelled);
    }
    let _key = KEY_IN_USE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if crate::session::agent::aborted() {
        return Err(FidoError::Cancelled);
    }
    sign_locked(req, message)
}

fn sign_locked(req: &Request, message: &[u8]) -> Result<Assertion, FidoError> {
    #[cfg(target_os = "linux")]
    {
        let mut devices = linux::devices();
        ctap::sign(&mut devices, req, message, &AppUi)
    }
    #[cfg(target_os = "windows")]
    {
        crate::session::agent::notify(
            tr!(
                "\r\n\x1b[1;33m🔑 Potwierdź w oknie Zabezpieczeń Windows (PIN / dotknięcie klucza)…\x1b[0m\r\n",
                "\r\n\x1b[1;33m🔑 Confirm in the Windows Security window (PIN / touch the key)…\x1b[0m\r\n"
            )
            .to_string(),
        );
        windows::sign(req, message)
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = (req, message, &AppUi);
        Err(FidoError::Unsupported)
    }
}

struct SignContext<'a> {
    req: &'a Request,
    ecdsa: bool,
    error: Option<FidoError>,
    signer: &'a dyn Fn(&Request, &[u8]) -> Result<Assertion, FidoError>,
}

unsafe extern "C" {
    fn libssh2_userauth_publickey(
        session: *mut libssh2_sys::LIBSSH2_SESSION,
        username: *const std::ffi::c_char,
        pubkeydata: *const c_uchar,
        pubkeydata_len: usize,
        sign_callback: Option<
            unsafe extern "C" fn(*mut libssh2_sys::LIBSSH2_SESSION, *mut *mut c_uchar, *mut usize, *const c_uchar, usize, *mut *mut c_void) -> c_int,
        >,
        abstract_: *mut *mut c_void,
    ) -> c_int;
    fn malloc(size: usize) -> *mut c_void;
}

unsafe extern "C" fn sign_callback(
    _session: *mut libssh2_sys::LIBSSH2_SESSION,
    sig: *mut *mut c_uchar,
    sig_len: *mut usize,
    data: *const c_uchar,
    data_len: usize,
    abstract_: *mut *mut c_void,
) -> c_int {
    // SAFETY: `abstract_` points to the live `SignContext` given to `libssh2_userauth_publickey`
    // for the duration of that call; data/out pointers are valid as documented by libssh2.
    unsafe {
        if abstract_.is_null() || (*abstract_).is_null() || data.is_null() {
            return -1;
        }
        let ctx = &mut *((*abstract_) as *mut SignContext);
        let message = std::slice::from_raw_parts(data, data_len);
        let tail = match (ctx.signer)(ctx.req, message).and_then(|a| ssh_signature_tail(ctx.ecdsa, &a)) {
            Ok(t) => t,
            Err(e) => {
                ctx.error = Some(e);
                return -1;
            }
        };
        let buf = malloc(tail.len()) as *mut c_uchar;
        if buf.is_null() {
            return -1;
        }
        std::ptr::copy_nonoverlapping(tail.as_ptr(), buf, tail.len());
        *sig = buf;
        *sig_len = tail.len();
        0
    }
}

fn request_for(key: &ssh_key::PrivateKey) -> Option<(Request, bool)> {
    let (application, handle, flags, ecdsa) = match key.key_data() {
        KeypairData::SkEd25519(k) => (k.public().application(), k.key_handle(), k.flags(), false),
        KeypairData::SkEcdsaSha2NistP256(k) => (k.public().application(), k.key_handle(), k.flags(), true),
        _ => return None,
    };
    Some((
        Request {
            application: application.to_string(),
            key_handle: handle.to_vec(),
            user_presence: flags & 0x01 != 0,
            user_verification: flags & 0x04 != 0,
        },
        ecdsa,
    ))
}

/// Public-key login with a security key file. Ok(true) = logged in, Ok(false) = the server
/// refused the key, Err = the security key did not sign (message for the user).
pub fn authenticate(sess: &ssh2::Session, username: &str, key: &ssh_key::PrivateKey, blob: &[u8]) -> Result<bool, String> {
    authenticate_with(sess, username, key, blob, &sign)
}

pub(crate) fn authenticate_with(
    sess: &ssh2::Session,
    username: &str,
    key: &ssh_key::PrivateKey,
    blob: &[u8],
    signer: &dyn Fn(&Request, &[u8]) -> Result<Assertion, FidoError>,
) -> Result<bool, String> {
    let (req, ecdsa) = request_for(key).ok_or_else(|| "not a security key".to_string())?;
    let user = std::ffi::CString::new(username).map_err(|e| e.to_string())?;
    let mut ctx = SignContext { req: &req, ecdsa, error: None, signer };
    let mut ctx_ptr = &mut ctx as *mut SignContext as *mut c_void;
    let mut raw = sess.raw();
    // SAFETY: valid session, NUL-terminated user name, blob and a context that outlives the call.
    let rc = unsafe { libssh2_userauth_publickey(&mut *raw, user.as_ptr(), blob.as_ptr(), blob.len(), Some(sign_callback), &mut ctx_ptr) };
    drop(raw);
    if let Some(e) = ctx.error {
        return Err(e.message());
    }
    Ok(rc == 0 && sess.authenticated())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ecdsa_signature_is_two_mpints() {
        use p256::ecdsa::signature::Signer;
        let sk = p256::ecdsa::SigningKey::random(&mut rand::rngs::OsRng);
        let sig: p256::ecdsa::Signature = sk.sign(b"x");
        let enc = ecdsa_ssh_signature(sig.to_der().as_bytes()).unwrap();
        let rl = u32::from_be_bytes(enc[..4].try_into().unwrap()) as usize;
        let r = &enc[4..4 + rl];
        let sl = u32::from_be_bytes(enc[4 + rl..8 + rl].try_into().unwrap()) as usize;
        let s = &enc[8 + rl..8 + rl + sl];
        assert_eq!(8 + rl + sl, enc.len());
        let strip = |b: &[u8]| b.iter().skip_while(|&&x| x == 0).copied().collect::<Vec<_>>();
        let (r0, s0) = sig.split_bytes();
        assert_eq!(strip(r), strip(&r0));
        assert_eq!(strip(s), strip(&s0));
        assert!(r[0] & 0x80 == 0 && s[0] & 0x80 == 0);
    }

    #[test]
    fn auth_data_is_checked() {
        let mut ad = Sha256::digest(b"ssh:").to_vec();
        ad.extend_from_slice(&[0x05, 0, 0, 1, 2]);
        let a = Assertion::from_auth_data("ssh:", &ad, vec![1]).unwrap();
        assert_eq!((a.flags, a.counter), (5, 258));
        assert!(Assertion::from_auth_data("ssh:other", &ad, vec![1]).is_err());
        assert!(Assertion::from_auth_data("ssh:", &ad[..36], vec![1]).is_err());
    }
}

/// Logs in to the local test server with sk keys made by OpenSSH's sk-dummy provider (the key
/// handle is the private key, so the software authenticator of ctap.rs can sign with it):
/// `RF_TEST_SK_KEYS=/root/jt/sk,/root/jt/sk2 cargo test --lib fido_login -- --ignored` (sshd on
/// 127.0.0.1:2222, user rftest, the public keys in its authorized_keys).
#[cfg(test)]
mod login_tests {
    use super::*;

    #[test]
    #[ignore]
    fn fido_login() {
        for path in std::env::var("RF_TEST_SK_KEYS").unwrap().split(',') {
            let text = std::fs::read_to_string(path).unwrap();
            // Handshake only, then the security key login with the software authenticator
            let mut sess = ssh2::Session::new().unwrap();
            sess.set_tcp_stream(std::net::TcpStream::connect("127.0.0.1:2222").unwrap());
            sess.handshake().unwrap();
            let key = crate::session::ssh_keyauth::decode(&text, None).unwrap();
            let blob = key.public_key().to_bytes().unwrap();
            let signer = |req: &Request, msg: &[u8]| {
                struct Ui;
                impl ctap::Ui for Ui {
                    fn touch(&self) {}
                    fn pin(&self, _: Option<u32>, _: &str) -> Option<zeroize::Zeroizing<String>> {
                        None
                    }
                }
                let mut devs: Vec<Box<dyn ctap::HidDevice>> = vec![Box::new(ctap::soft::SoftKey::new())];
                ctap::sign(&mut devs, req, msg, &Ui)
            };
            assert!(authenticate_with(&sess, "rftest", &key, &blob, &signer).unwrap(), "{path}");
            assert!(sess.authenticated());
        }
    }
}
