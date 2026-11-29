//! FIDO2 security keys over USB HID (CTAPHID): CTAP2 `authenticatorGetAssertion` with PIN
//! protocol 1 when the key asks for user verification, and the older U2F (CTAP1) for keys that
//! only speak U2F. Used on Linux (hidraw, see linux.rs); Windows goes through webauthn.dll.
//!
//! The device is behind the `HidDevice` trait, so the protocol is tested against a software
//! authenticator (tests at the end of this file).

use super::cbor::{self, Key, Value};
use super::{Assertion, FidoError, Request};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

pub const REPORT: usize = 64;

pub trait HidDevice: Send {
    fn write_report(&mut self, report: &[u8; REPORT]) -> std::io::Result<()>;
    /// The next input report; None when nothing came within `timeout`.
    fn read_report(&mut self, timeout: Duration) -> std::io::Result<Option<[u8; REPORT]>>;
    /// For messages ("YubiKey 5 NFC").
    fn name(&self) -> String {
        String::new()
    }
}

/// What the protocol needs from the user interface.
pub trait Ui {
    /// "Touch your security key" (shown once per wait).
    fn touch(&self);
    /// Asks for the security key PIN (`retries`: attempts left, if the key said; `device`: the
    /// key's name). None = cancelled.
    fn pin(&self, retries: Option<u32>, device: &str) -> Option<zeroize::Zeroizing<String>>;
}

const CMD_MSG: u8 = 0x03;
const CMD_INIT: u8 = 0x06;
const CMD_CBOR: u8 = 0x10;
const CMD_CANCEL: u8 = 0x11;
const CMD_KEEPALIVE: u8 = 0x3b;
const CMD_ERROR: u8 = 0x3f;
const CAP_CBOR: u8 = 0x04;
const CAP_NMSG: u8 = 0x08;

const CTAP2_GET_ASSERTION: u8 = 0x02;
const CTAP2_GET_INFO: u8 = 0x04;
const CTAP2_CLIENT_PIN: u8 = 0x06;

// CTAP2 status codes used here
const ERR_NO_CREDENTIALS: u8 = 0x2e;
const ERR_KEEPALIVE_CANCEL: u8 = 0x2d;
const ERR_ACTION_TIMEOUT: u8 = 0x3a;
const ERR_USER_ACTION_TIMEOUT: u8 = 0x2f;
const ERR_OPERATION_DENIED: u8 = 0x27;
const ERR_PIN_INVALID: u8 = 0x31;
const ERR_PIN_BLOCKED: u8 = 0x32;
#[cfg(test)]
const ERR_PIN_AUTH_INVALID: u8 = 0x33;
const ERR_PIN_AUTH_BLOCKED: u8 = 0x34;
const ERR_PIN_NOT_SET: u8 = 0x35;
const ERR_PUAT_REQUIRED: u8 = 0x36;
const ERR_PIN_POLICY_VIOLATION: u8 = 0x37;
const ERR_UV_BLOCKED: u8 = 0x3c;
const ERR_UV_INVALID: u8 = 0x3f;
const ERR_INVALID_OPTION: u8 = 0x2c;
const ERR_UNSUPPORTED_OPTION: u8 = 0x2b;
/// Longest CTAPHID message: one init packet and 128 continuation packets.
const MAX_MESSAGE: usize = (REPORT - 7) + 128 * (REPORT - 5);

/// How long the user has to touch the key.
const TOUCH_TIMEOUT: Duration = Duration::from_secs(30);

/// One opened CTAPHID channel.
pub struct Channel<'a> {
    dev: &'a mut dyn HidDevice,
    cid: [u8; 4],
    caps: u8,
}

fn io(e: std::io::Error) -> FidoError {
    FidoError::Device(e.to_string())
}

fn send(dev: &mut dyn HidDevice, cid: [u8; 4], cmd: u8, data: &[u8]) -> Result<(), FidoError> {
    if data.len() > MAX_MESSAGE {
        return Err(FidoError::Device("message too long".into()));
    }
    let mut report = [0u8; REPORT];
    report[..4].copy_from_slice(&cid);
    report[4] = 0x80 | cmd;
    report[5..7].copy_from_slice(&(data.len() as u16).to_be_bytes());
    let first = data.len().min(REPORT - 7);
    report[7..7 + first].copy_from_slice(&data[..first]);
    dev.write_report(&report).map_err(io)?;
    let mut rest = &data[first..];
    let mut seq = 0u8;
    while !rest.is_empty() {
        let mut report = [0u8; REPORT];
        report[..4].copy_from_slice(&cid);
        report[4] = seq;
        let n = rest.len().min(REPORT - 5);
        report[5..5 + n].copy_from_slice(&rest[..n]);
        dev.write_report(&report).map_err(io)?;
        rest = &rest[n..];
        seq += 1;
    }
    Ok(())
}

/// Reads one complete response on `cid` (keep-alive messages are reported and skipped).
fn receive(dev: &mut dyn HidDevice, cid: [u8; 4], deadline: Instant, ui: Option<&dyn Ui>) -> Result<(u8, Vec<u8>), FidoError> {
    let mut touch_shown = false;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(FidoError::Timeout);
        }
        let Some(r) = dev.read_report(left.min(Duration::from_millis(500))).map_err(io)? else { continue };
        if r[..4] != cid || r[4] & 0x80 == 0 {
            continue; // another channel, or a stray continuation
        }
        let cmd = r[4] & 0x7f;
        let len = u16::from_be_bytes([r[5], r[6]]) as usize;
        if len > MAX_MESSAGE {
            return Err(FidoError::Device("CTAPHID message too long".into()));
        }
        if cmd == CMD_KEEPALIVE {
            // 2 = waiting for the user's touch
            if r[7] == 2 && !touch_shown {
                touch_shown = true;
                if let Some(ui) = ui {
                    ui.touch();
                }
            }
            continue;
        }
        let mut data = r[7..(7 + len).min(REPORT)].to_vec();
        let mut seq = 0u8;
        while data.len() < len {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(FidoError::Timeout);
            }
            let Some(c) = dev.read_report(left.min(Duration::from_millis(500))).map_err(io)? else { continue };
            if c[..4] != cid {
                continue;
            }
            if seq > 127 {
                return Err(FidoError::Device("CTAPHID sequence".into()));
            }
            if c[4] != seq {
                return Err(FidoError::Device("CTAPHID sequence".into()));
            }
            seq += 1;
            let n = (len - data.len()).min(REPORT - 5);
            data.extend_from_slice(&c[5..5 + n]);
        }
        if cmd == CMD_ERROR {
            return Err(FidoError::Device(format!("CTAPHID error {:#04x}", data.first().copied().unwrap_or(0))));
        }
        return Ok((cmd, data));
    }
}

impl<'a> Channel<'a> {
    pub fn open(dev: &'a mut dyn HidDevice) -> Result<Channel<'a>, FidoError> {
        let nonce: [u8; 8] = rand::random();
        send(dev, [0xff; 4], CMD_INIT, &nonce)?;
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let (cmd, data) = receive(dev, [0xff; 4], deadline, None)?;
            if cmd != CMD_INIT || data.len() < 17 || data[..8] != nonce {
                continue;
            }
            let cid = [data[8], data[9], data[10], data[11]];
            return Ok(Channel { dev, cid, caps: data[16] });
        }
    }

    pub fn has_cbor(&self) -> bool {
        self.caps & CAP_CBOR != 0
    }
    fn has_msg(&self) -> bool {
        self.caps & CAP_NMSG == 0
    }

    fn transact(&mut self, cmd: u8, data: &[u8], timeout: Duration, ui: Option<&dyn Ui>) -> Result<Vec<u8>, FidoError> {
        send(self.dev, self.cid, cmd, data)?;
        match receive(self.dev, self.cid, Instant::now() + timeout, ui) {
            Err(FidoError::Timeout) => {
                let _ = send(self.dev, self.cid, CMD_CANCEL, &[]);
                Err(FidoError::Timeout)
            }
            Ok((c, d)) if c == cmd => Ok(d),
            Ok((c, _)) => Err(FidoError::Device(format!("unexpected CTAPHID reply {c:#04x}"))),
            Err(e) => Err(e),
        }
    }

    /// CTAP2 command; returns the decoded response map (or the status code as an error).
    fn cbor(&mut self, command: u8, params: Option<&Value>, timeout: Duration, ui: Option<&dyn Ui>) -> Result<Value, Ctap2Status> {
        let mut msg = vec![command];
        if let Some(p) = params {
            msg.extend_from_slice(&cbor::encode(p));
        }
        let reply = self.transact(CMD_CBOR, &msg, timeout, ui).map_err(Ctap2Status::Transport)?;
        match reply.first() {
            Some(0) if reply.len() == 1 => Ok(Value::Map(Default::default())),
            Some(0) => cbor::decode(&reply[1..]).map_err(|e| Ctap2Status::Transport(FidoError::Device(e))),
            Some(&code) => Err(Ctap2Status::Code(code)),
            None => Err(Ctap2Status::Transport(FidoError::Device("empty CTAP2 reply".into()))),
        }
    }

    /// U2F APDU (extended length); returns the data and the status word.
    fn apdu(&mut self, ins: u8, p1: u8, data: &[u8]) -> Result<(Vec<u8>, u16), FidoError> {
        let mut apdu = vec![0x00, ins, p1, 0x00, 0x00];
        apdu.extend_from_slice(&(data.len() as u16).to_be_bytes());
        apdu.extend_from_slice(data);
        apdu.extend_from_slice(&[0x00, 0x00]);
        let mut reply = self.transact(CMD_MSG, &apdu, Duration::from_secs(3), None)?;
        if reply.len() < 2 {
            return Err(FidoError::Device("short U2F reply".into()));
        }
        let sw = u16::from_be_bytes([reply[reply.len() - 2], reply[reply.len() - 1]]);
        reply.truncate(reply.len() - 2);
        Ok((reply, sw))
    }
}

#[derive(Debug)]
enum Ctap2Status {
    Code(u8),
    Transport(FidoError),
}

impl Ctap2Status {
    fn into_error(self) -> FidoError {
        match self {
            Ctap2Status::Transport(e) => e,
            Ctap2Status::Code(ERR_NO_CREDENTIALS) => FidoError::NotThisKey,
            Ctap2Status::Code(ERR_KEEPALIVE_CANCEL | ERR_ACTION_TIMEOUT | ERR_USER_ACTION_TIMEOUT) => FidoError::Timeout,
            Ctap2Status::Code(ERR_OPERATION_DENIED) => FidoError::Cancelled,
            Ctap2Status::Code(ERR_PIN_BLOCKED | ERR_PIN_AUTH_BLOCKED) => FidoError::PinBlocked,
            Ctap2Status::Code(ERR_UV_BLOCKED) => FidoError::PinBlocked,
            Ctap2Status::Code(ERR_PIN_NOT_SET) => FidoError::PinNotSet,
            Ctap2Status::Code(c) => FidoError::Device(format!("CTAP2 error {c:#04x}")),
        }
    }
}

struct Info {
    client_pin: bool,
    builtin_uv: bool,
    /// PIN / UV protocols the key offers, preferred first (2 before 1)
    protocols: Vec<u8>,
    /// CTAP 2.1 PIN token with permissions (clientPIN subcommand 0x09)
    token_with_permissions: bool,
}

fn get_info(ch: &mut Channel) -> Result<Info, FidoError> {
    let info = ch.cbor(CTAP2_GET_INFO, None, Duration::from_secs(3), None).map_err(Ctap2Status::into_error)?;
    let opt = |name: &str| info.get(4).and_then(|o| o.get(name)).and_then(Value::as_bool);
    let offered: Vec<i64> = info.get(6).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_int).collect()).unwrap_or_default();
    let mut protocols = Vec::new();
    if offered.contains(&2) {
        protocols.push(2);
    }
    if offered.is_empty() || offered.contains(&1) {
        protocols.push(1);
    }
    Ok(Info {
        client_pin: opt("clientPin") == Some(true),
        builtin_uv: opt("uv") == Some(true),
        protocols,
        token_with_permissions: opt("pinUvAuthToken") == Some(true),
    })
}

fn aes256_cbc(key: &[u8], iv: &[u8; 16], data: &[u8], encrypt: bool) -> Vec<u8> {
    use cbc::cipher::{block_padding::NoPadding, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
    let mut buf = data.to_vec();
    if encrypt {
        let n = buf.len();
        cbc::Encryptor::<aes::Aes256>::new_from_slices(key, iv).unwrap().encrypt_padded_mut::<NoPadding>(&mut buf, n).unwrap();
    } else {
        cbc::Decryptor::<aes::Aes256>::new_from_slices(key, iv).unwrap().decrypt_padded_mut::<NoPadding>(&mut buf).unwrap();
    }
    buf
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = <hmac::Hmac<Sha256> as hmac::Mac>::new_from_slice(key).expect("HMAC key");
    hmac::Mac::update(&mut mac, data);
    hmac::Mac::finalize(mac).into_bytes().into()
}

fn cose_key(point: &p256::EncodedPoint) -> Value {
    Value::map(vec![
        (Key::Int(1), Value::Int(2)),
        (Key::Int(3), Value::Int(-25)),
        (Key::Int(-1), Value::Int(1)),
        (Key::Int(-2), Value::Bytes(point.x().unwrap().to_vec())),
        (Key::Int(-3), Value::Bytes(point.y().unwrap().to_vec())),
    ])
}

/// Shared secret of a PIN / UV protocol (CTAP 2.1 §6.5.6 / §6.5.7).
pub(crate) struct PinProtocol {
    version: u8,
    /// v1: SHA-256(Z); v2: the AES key of the HKDF pair (the HMAC key is not needed here – the
    /// PIN token authenticates the requests)
    aes_key: zeroize::Zeroizing<Vec<u8>>,
}

impl PinProtocol {
    pub(crate) fn from_shared_point(version: u8, z: &[u8]) -> PinProtocol {
        if version == 2 {
            let hk = hkdf::Hkdf::<Sha256>::new(Some(&[0u8; 32]), z);
            let mut aes_key = zeroize::Zeroizing::new(vec![0u8; 32]);
            hk.expand(b"CTAP2 AES key", &mut aes_key).expect("HKDF");
            PinProtocol { version, aes_key }
        } else {
            PinProtocol { version, aes_key: zeroize::Zeroizing::new(Sha256::digest(z).to_vec()) }
        }
    }

    pub(crate) fn encrypt(&self, data: &[u8]) -> Vec<u8> {
        if self.version == 2 {
            let iv: [u8; 16] = rand::random();
            let mut out = iv.to_vec();
            out.extend_from_slice(&aes256_cbc(&self.aes_key, &iv, data, true));
            out
        } else {
            aes256_cbc(&self.aes_key, &[0u8; 16], data, true)
        }
    }

    pub(crate) fn decrypt(&self, data: &[u8]) -> Option<Vec<u8>> {
        let (iv, body) = if self.version == 2 {
            if data.len() < 16 {
                return None;
            }
            (<[u8; 16]>::try_from(&data[..16]).ok()?, &data[16..])
        } else {
            ([0u8; 16], data)
        };
        (!body.is_empty() && body.len() % 16 == 0).then(|| aes256_cbc(&self.aes_key, &iv, body, false))
    }

    /// pinUvAuthParam: v1 the first 16 bytes of the HMAC, v2 all 32.
    pub(crate) fn authenticate(version: u8, key: &[u8], data: &[u8]) -> Vec<u8> {
        let tag = hmac_sha256(key, data);
        if version == 2 { tag.to_vec() } else { tag[..16].to_vec() }
    }
}

/// PIN token: key agreement, then the token for the PIN (with the getAssertion permission for
/// this application on CTAP 2.1 keys).
fn pin_token(ch: &mut Channel, info: &Info, req: &Request, pin: &str) -> Result<(u8, zeroize::Zeroizing<Vec<u8>>), Ctap2Status> {
    let version = *info.protocols.first().ok_or(Ctap2Status::Transport(FidoError::Device("no PIN protocol".into())))?;
    let agreement = ch.cbor(
        CTAP2_CLIENT_PIN,
        Some(&Value::map(vec![(1i64, Value::Int(version as i64)), (2i64, Value::Int(2))])),
        Duration::from_secs(5),
        None,
    )?;
    let bad = || Ctap2Status::Transport(FidoError::Device("PIN key agreement".into()));
    let ka = agreement.get(1).ok_or_else(bad)?;
    let (x, y) = (ka.get(-2).and_then(Value::as_bytes).ok_or_else(bad)?, ka.get(-3).and_then(Value::as_bytes).ok_or_else(bad)?);
    if x.len() != 32 || y.len() != 32 {
        return Err(bad());
    }
    let peer = p256::EncodedPoint::from_affine_coordinates(x.into(), y.into(), false);
    let peer = p256::PublicKey::from_sec1_bytes(peer.as_bytes()).map_err(|_| bad())?;
    let mine = p256::ecdh::EphemeralSecret::random(&mut rand::rngs::OsRng);
    let my_point = p256::EncodedPoint::from(mine.public_key());
    let z = mine.diffie_hellman(&peer);
    let shared = PinProtocol::from_shared_point(version, z.raw_secret_bytes());
    // The PIN hash unlocks the PIN token by itself – wiped like the PIN
    let pin_hash = zeroize::Zeroizing::new(<[u8; 32]>::from(Sha256::digest(pin.as_bytes())));
    let mut params = vec![
        (1i64, Value::Int(version as i64)),
        (2i64, Value::Int(if info.token_with_permissions { 9 } else { 5 })),
        (3i64, cose_key(&my_point)),
        (6i64, Value::Bytes(shared.encrypt(&pin_hash[..16]))),
    ];
    if info.token_with_permissions {
        params.push((9i64, Value::Int(0x02))); // getAssertion
        params.push((10i64, Value::text(&req.application)));
    }
    let reply = ch.cbor(CTAP2_CLIENT_PIN, Some(&Value::map(params)), Duration::from_secs(5), None)?;
    let enc = reply.get(2).and_then(Value::as_bytes).ok_or_else(bad)?;
    let token = shared.decrypt(enc).ok_or_else(bad)?;
    Ok((version, zeroize::Zeroizing::new(token)))
}

fn pin_retries(ch: &mut Channel, version: u8) -> Option<u32> {
    ch.cbor(CTAP2_CLIENT_PIN, Some(&Value::map(vec![(1i64, Value::Int(version as i64)), (2i64, Value::Int(1))])), Duration::from_secs(3), None)
        .ok()
        .and_then(|r| r.get(3).and_then(Value::as_int))
        .map(|n| n as u32)
}

enum Uv<'t> {
    None,
    Builtin,
    Token(u8, &'t [u8]),
}

fn ctap2_assert(ch: &mut Channel, req: &Request, cdh: &[u8; 32], up: bool, uv: Uv, ui: Option<&dyn Ui>) -> Result<Assertion, Ctap2Status> {
    let mut options = vec![(Key::Text("up".into()), Value::Bool(up))];
    if matches!(uv, Uv::Builtin) {
        options.push((Key::Text("uv".into()), Value::Bool(true)));
    }
    let mut params = vec![
        (Key::Int(1), Value::text(&req.application)),
        (Key::Int(2), Value::Bytes(cdh.to_vec())),
        (
            Key::Int(3),
            Value::Array(vec![Value::map(vec![
                (Key::Text("id".into()), Value::Bytes(req.key_handle.clone())),
                (Key::Text("type".into()), Value::text("public-key")),
            ])]),
        ),
        (Key::Int(5), Value::map(options)),
    ];
    if let Uv::Token(version, token) = uv {
        params.push((Key::Int(6), Value::Bytes(PinProtocol::authenticate(version, token, cdh))));
        params.push((Key::Int(7), Value::Int(version as i64)));
    }
    let reply = ch.cbor(CTAP2_GET_ASSERTION, Some(&Value::map(params)), if up { TOUCH_TIMEOUT } else { Duration::from_secs(5) }, ui)?;
    let bad = |what: &str| Ctap2Status::Transport(FidoError::Device(format!("assertion: {what}")));
    let auth_data = reply.get(2).and_then(Value::as_bytes).ok_or_else(|| bad("authData"))?;
    let signature = reply.get(3).and_then(Value::as_bytes).ok_or_else(|| bad("signature"))?;
    Assertion::from_auth_data(&req.application, auth_data, signature.to_vec()).map_err(Ctap2Status::Transport)
}

/// The whole CTAP2 flow on one device: user verification when the key (or the key file's
/// flags) needs it – the built-in biometrics first, the PIN when there are none, when they fail
/// or when the key wants a PIN token; the PIN is asked through `ui` (a wrong PIN asked again).
fn ctap2_sign(ch: &mut Channel, req: &Request, cdh: &[u8; 32], ui: &dyn Ui, device: &str) -> Result<Assertion, FidoError> {
    let info = get_info(ch)?;
    let mut need_uv = req.user_verification;
    let mut try_builtin = true;
    loop {
        let builtin = need_uv && info.builtin_uv && try_builtin;
        if !need_uv || builtin {
            let uv = if builtin { Uv::Builtin } else { Uv::None };
            match ctap2_assert(ch, req, cdh, req.user_presence, uv, Some(ui)) {
                Ok(a) => return Ok(a),
                // The key requires verification (alwaysUv) – verify, then try again
                Err(Ctap2Status::Code(ERR_PUAT_REQUIRED | ERR_PIN_POLICY_VIOLATION)) if !need_uv => {
                    need_uv = true;
                    continue;
                }
                // Biometrics failed, are blocked or not accepted inline – the PIN instead
                Err(Ctap2Status::Code(ERR_UV_INVALID | ERR_UV_BLOCKED | ERR_PUAT_REQUIRED | ERR_INVALID_OPTION | ERR_UNSUPPORTED_OPTION))
                    if builtin && info.client_pin =>
                {
                    try_builtin = false;
                    continue;
                }
                Err(e) => return Err(e.into_error()),
            }
        }
        if !info.client_pin {
            return Err(FidoError::PinNotSet);
        }
        if info.protocols.is_empty() {
            return Err(FidoError::Device("no supported PIN protocol".into()));
        }
        let mut retries = None;
        loop {
            let pin = ui.pin(retries, device).ok_or(FidoError::Cancelled)?;
            match pin_token(ch, &info, req, &pin) {
                Ok((version, token)) => match ctap2_assert(ch, req, cdh, req.user_presence, Uv::Token(version, &token), Some(ui)) {
                    Ok(a) => return Ok(a),
                    Err(e) => return Err(e.into_error()),
                },
                Err(Ctap2Status::Code(ERR_PIN_INVALID)) => {
                    retries = pin_retries(ch, info.protocols[0]).or(Some(0));
                    if retries == Some(0) {
                        return Err(FidoError::PinBlocked);
                    }
                }
                Err(e) => return Err(e.into_error()),
            }
        }
    }
}

/// U2F (CTAP1): only ECDSA P-256 keys; user presence is asked by polling while the key answers
/// "conditions not satisfied".
fn u2f_sign(ch: &mut Channel, req: &Request, cdh: &[u8; 32], ui: &dyn Ui, check_only: bool) -> Result<Assertion, FidoError> {
    if req.key_handle.len() > 255 {
        return Err(FidoError::NotThisKey);
    }
    let app = Sha256::digest(req.application.as_bytes());
    let mut data = Vec::with_capacity(65 + req.key_handle.len());
    data.extend_from_slice(cdh);
    data.extend_from_slice(&app);
    data.push(req.key_handle.len() as u8);
    data.extend_from_slice(&req.key_handle);
    let p1 = if check_only { 0x07 } else if req.user_presence { 0x03 } else { 0x08 };
    let deadline = Instant::now() + TOUCH_TIMEOUT;
    let mut shown = false;
    loop {
        let (reply, sw) = ch.apdu(0x02, p1, &data)?;
        match sw {
            0x9000 if !check_only && reply.len() > 5 => {
                return Ok(Assertion {
                    flags: reply[0],
                    counter: u32::from_be_bytes([reply[1], reply[2], reply[3], reply[4]]),
                    signature: reply[5..].to_vec(),
                })
            }
            // check-only: "presence needed" means the key handle belongs to this key
            0x6985 if check_only => return Ok(Assertion { flags: 0, counter: 0, signature: Vec::new() }),
            0x6985 => {
                if !shown {
                    shown = true;
                    ui.touch();
                }
                if Instant::now() > deadline {
                    return Err(FidoError::Timeout);
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            0x6a80 => return Err(FidoError::NotThisKey),
            other => return Err(FidoError::Device(format!("U2F status {other:#06x}"))),
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Holds {
    Yes,
    No,
    /// The key did not say (verification needed first, option refused …)
    Unknown,
}

/// Does this device hold the key? (silent check, no touch)
fn holds_key(dev: &mut dyn HidDevice, req: &Request, cdh: &[u8; 32]) -> Holds {
    let Ok(mut ch) = Channel::open(dev) else { return Holds::No };
    if ch.has_cbor() {
        match ctap2_assert(&mut ch, req, cdh, false, Uv::None, None) {
            Ok(_) => Holds::Yes,
            Err(Ctap2Status::Code(ERR_NO_CREDENTIALS)) | Err(Ctap2Status::Transport(_)) => Holds::No,
            // alwaysUv keys answer "verification required" before looking at the credential, older
            // keys refuse up=false – neither says whether the credential is there
            Err(Ctap2Status::Code(_)) => Holds::Unknown,
        }
    } else if ch.has_msg() && u2f_sign(&mut ch, req, cdh, &NoUi, true).is_ok() {
        Holds::Yes
    } else {
        Holds::No
    }
}

struct NoUi;
impl Ui for NoUi {
    fn touch(&self) {}
    fn pin(&self, _: Option<u32>, _: &str) -> Option<zeroize::Zeroizing<String>> {
        None
    }
}

/// Signs `message` with the security key that holds `req.key_handle` among `devices`.
pub fn sign(devices: &mut [Box<dyn HidDevice>], req: &Request, message: &[u8], ui: &dyn Ui) -> Result<Assertion, FidoError> {
    if devices.is_empty() {
        return Err(FidoError::NoDevice);
    }
    let cdh: [u8; 32] = Sha256::digest(message).into();
    let index = if devices.len() == 1 {
        // One key: no check first. Keys made with verify-required usually hide the credential
        // until the PIN is given (credProtect), so a silent check would wrongly say "not this
        // key"; the PIN window names the key instead.
        0
    } else {
        let answers: Vec<Holds> = devices.iter_mut().map(|d| holds_key(d.as_mut(), req, &cdh)).collect();
        match answers.iter().position(|h| *h == Holds::Yes).or_else(|| answers.iter().position(|h| *h == Holds::Unknown)) {
            Some(i) => i,
            // A verify-required key hides its credential from the silent check – the first key
            None if req.user_verification => 0,
            None => return Err(FidoError::NotThisKey),
        }
    };
    let dev = devices[index].as_mut();
    let device = dev.name();
    let mut ch = Channel::open(dev)?;
    if ch.has_cbor() {
        ctap2_sign(&mut ch, req, &cdh, ui, &device)
    } else if ch.has_msg() {
        u2f_sign(&mut ch, req, &cdh, ui, false)
    } else {
        Err(FidoError::Device("neither CTAP2 nor U2F".into()))
    }
}

#[cfg(test)]
pub(crate) mod soft {
    //! Software authenticator speaking CTAPHID (CTAP2 with PIN protocol 1, or U2F only).
    //! Key handles are the private keys, like OpenSSH's sk-dummy provider: 64 bytes = Ed25519
    //! (seed + public key), otherwise a PEM "EC PRIVATE KEY" (P-256).
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    pub struct SoftKey {
        pub u2f_only: bool,
        pub pin: Option<String>,
        pub always_uv: bool,
        pub counter: u32,
        pub retries: u32,
        out: VecDeque<[u8; REPORT]>,
        inbuf: Vec<u8>,
        expect: usize,
        cmd: u8,
        cid: [u8; 4],
        secret: Option<p256::SecretKey>,
        token: [u8; 32],
        /// Number of "presence needed" answers before a U2F sign succeeds
        pub u2f_wait: u32,
        pub log: Arc<Mutex<Vec<String>>>,
        /// PIN protocols offered (getInfo 0x06)
        pub protocols: Vec<i64>,
        /// CTAP 2.1: PIN token with permissions (subcommand 9) required
        pub token_permissions: bool,
        /// Built-in biometrics: Some(works?)
        pub builtin_uv: Option<bool>,
        /// Protocol of the current shared secret
        proto: u8,
        /// Only this key handle is known (None: every well-formed handle)
        pub only: Option<Vec<u8>>,
    }

    impl SoftKey {
        pub fn new() -> SoftKey {
            SoftKey {
                u2f_only: false,
                pin: None,
                always_uv: false,
                counter: 7,
                retries: 8,
                out: VecDeque::new(),
                inbuf: Vec::new(),
                expect: 0,
                cmd: 0,
                cid: [0; 4],
                secret: None,
                token: rand::random(),
                u2f_wait: 2,
                log: Arc::new(Mutex::new(Vec::new())),
                protocols: vec![1],
                token_permissions: false,
                builtin_uv: None,
                proto: 1,
                only: None,
            }
        }

        fn reply(&mut self, cmd: u8, data: &[u8]) {
            let cid = self.cid;
            let mut first = [0u8; REPORT];
            first[..4].copy_from_slice(&cid);
            first[4] = 0x80 | cmd;
            first[5..7].copy_from_slice(&(data.len() as u16).to_be_bytes());
            let n = data.len().min(REPORT - 7);
            first[7..7 + n].copy_from_slice(&data[..n]);
            self.out.push_back(first);
            let mut rest = &data[n..];
            let mut seq = 0;
            while !rest.is_empty() {
                let mut r = [0u8; REPORT];
                r[..4].copy_from_slice(&cid);
                r[4] = seq;
                let m = rest.len().min(REPORT - 5);
                r[5..5 + m].copy_from_slice(&rest[..m]);
                self.out.push_back(r);
                rest = &rest[m..];
                seq += 1;
            }
        }

        fn sign_with(handle: &[u8], data: &[u8]) -> Option<Vec<u8>> {
            if handle.len() == 64 {
                use ed25519_dalek::Signer;
                let sk = ed25519_dalek::SigningKey::from_bytes(handle[..32].try_into().ok()?);
                Some(sk.sign(data).to_bytes().to_vec())
            } else {
                use p256::ecdsa::signature::Signer;
                let pem = std::str::from_utf8(handle).ok()?;
                let sk = p256::SecretKey::from_sec1_pem(pem).ok()?;
                let sig: p256::ecdsa::Signature = p256::ecdsa::SigningKey::from(sk).sign(data);
                Some(sig.to_der().as_bytes().to_vec())
            }
        }

        fn status(&mut self, code: u8, body: Option<Value>) {
            let mut d = vec![code];
            if let Some(b) = body {
                d.extend_from_slice(&cbor::encode(&b));
            }
            self.reply(CMD_CBOR, &d);
        }

        fn handle_cbor(&mut self, msg: &[u8]) {
            let params = if msg.len() > 1 { cbor::decode(&msg[1..]).unwrap() } else { Value::Null };
            match msg[0] {
                CTAP2_GET_INFO => {
                    let mut opts = vec![(Key::Text("clientPin".into()), Value::Bool(self.pin.is_some()))];
                    if self.token_permissions {
                        opts.push((Key::Text("pinUvAuthToken".into()), Value::Bool(true)));
                    }
                    if self.builtin_uv.is_some() {
                        opts.push((Key::Text("uv".into()), Value::Bool(true)));
                    }
                    let protos = Value::Array(self.protocols.iter().map(|p| Value::Int(*p)).collect());
                    self.status(0, Some(Value::map(vec![(1i64, Value::Array(vec![Value::text("FIDO_2_1")])), (4, Value::map(opts)), (6, protos)])));
                }
                CTAP2_CLIENT_PIN => match params.get(2).and_then(Value::as_int) {
                    Some(1) => {
                        let r = self.retries;
                        self.status(0, Some(Value::map(vec![(3i64, Value::Int(r as i64))])))
                    }
                    Some(2) => {
                        let sk = p256::SecretKey::random(&mut rand::rngs::OsRng);
                        let pt = p256::EncodedPoint::from(sk.public_key());
                        self.secret = Some(sk);
                        self.status(0, Some(Value::map(vec![(1i64, cose_key(&pt))])));
                    }
                    Some(sub @ (5 | 9)) => {
                        let proto = params.get(1).and_then(Value::as_int).unwrap() as u8;
                        if !self.protocols.contains(&(proto as i64)) || (sub == 5 && self.token_permissions) || (sub == 9 && !self.token_permissions) {
                            return self.status(0x01, None);
                        }
                        if sub == 9 && (params.get(9).and_then(Value::as_int) != Some(2) || params.get(10).and_then(Value::as_text).is_none()) {
                            return self.status(0x02, None);
                        }
                        self.proto = proto;
                        let ka = params.get(3).unwrap();
                        let (x, y) = (ka.get(-2).and_then(Value::as_bytes).unwrap(), ka.get(-3).and_then(Value::as_bytes).unwrap());
                        let peer = p256::PublicKey::from_sec1_bytes(p256::EncodedPoint::from_affine_coordinates(x.into(), y.into(), false).as_bytes()).unwrap();
                        let z = p256::ecdh::diffie_hellman(self.secret.as_ref().unwrap().to_nonzero_scalar(), peer.as_affine());
                        let shared = PinProtocol::from_shared_point(proto, z.raw_secret_bytes());
                        let got = shared.decrypt(params.get(6).and_then(Value::as_bytes).unwrap()).unwrap();
                        let want = Sha256::digest(self.pin.clone().unwrap_or_default().as_bytes());
                        if got[..] != want[..16] {
                            self.retries = self.retries.saturating_sub(1);
                            return self.status(if self.retries == 0 { ERR_PIN_BLOCKED } else { ERR_PIN_INVALID }, None);
                        }
                        let token = self.token;
                        self.status(0, Some(Value::map(vec![(2i64, Value::Bytes(shared.encrypt(&token)))])));
                    }
                    _ => self.status(0x01, None),
                },
                CTAP2_GET_ASSERTION => {
                    let rp = params.get(1).and_then(Value::as_text).unwrap().to_string();
                    let cdh = params.get(2).and_then(Value::as_bytes).unwrap().to_vec();
                    let id = params.get(3).and_then(Value::as_array).and_then(|a| a[0].get("id")).and_then(Value::as_bytes).unwrap().to_vec();
                    let up = params.get(5).and_then(|o| o.get("up")).and_then(Value::as_bool).unwrap_or(true);
                    let mut flags = 0u8;
                    let inline_uv = params.get(5).and_then(|o| o.get("uv")).and_then(Value::as_bool) == Some(true);
                    if let Some(tag) = params.get(6).and_then(Value::as_bytes) {
                        let proto = params.get(7).and_then(Value::as_int).unwrap_or(1) as u8;
                        if proto != self.proto || PinProtocol::authenticate(proto, &self.token, &cdh) != tag {
                            return self.status(ERR_PIN_AUTH_INVALID, None);
                        }
                        flags |= 0x04;
                    } else if inline_uv {
                        match self.builtin_uv {
                            Some(true) => flags |= 0x04,
                            Some(false) => return self.status(ERR_UV_INVALID, None),
                            None => return self.status(ERR_INVALID_OPTION, None),
                        }
                    } else if self.always_uv {
                        // alwaysUv: refused before the credential is even looked up
                        return self.status(ERR_PUAT_REQUIRED, None);
                    }
                    if (id.len() != 64 && !id.starts_with(b"-----BEGIN")) || self.only.as_ref().is_some_and(|o| *o != id) {
                        return self.status(ERR_NO_CREDENTIALS, None);
                    }
                    if up {
                        flags |= 0x01;
                        // waiting for the touch
                        let mut ka = [0u8; REPORT];
                        ka[..4].copy_from_slice(&self.cid);
                        ka[4] = 0x80 | CMD_KEEPALIVE;
                        ka[6] = 1;
                        ka[7] = 2;
                        self.out.push_back(ka);
                    }
                    self.counter += 1;
                    let mut auth = Sha256::digest(rp.as_bytes()).to_vec();
                    auth.push(flags);
                    auth.extend_from_slice(&self.counter.to_be_bytes());
                    let mut signed = auth.clone();
                    signed.extend_from_slice(&cdh);
                    let sig = Self::sign_with(&id, &signed).unwrap();
                    self.log.lock().unwrap().push(format!("assert up={up} flags={flags}"));
                    self.status(0, Some(Value::map(vec![(2i64, Value::Bytes(auth)), (3, Value::Bytes(sig))])));
                }
                _ => self.status(0x01, None),
            }
        }

        fn handle_msg(&mut self, apdu: &[u8]) {
            // 00 INS P1 P2 00 Lc(2) data Le(2)
            let (ins, p1) = (apdu[1], apdu[2]);
            let lc = u16::from_be_bytes([apdu[5], apdu[6]]) as usize;
            let data = &apdu[7..7 + lc];
            let sw = |s: &mut SoftKey, d: &[u8], code: u16| {
                let mut v = d.to_vec();
                v.extend_from_slice(&code.to_be_bytes());
                s.reply(CMD_MSG, &v);
            };
            if ins != 0x02 {
                return sw(self, &[], 0x6d00);
            }
            let (chal, app, l) = (&data[..32], &data[32..64], data[64] as usize);
            let kh = data[65..65 + l].to_vec();
            if !kh.starts_with(b"-----BEGIN") {
                return sw(self, &[], 0x6a80);
            }
            if p1 == 0x07 {
                return sw(self, &[], 0x6985);
            }
            if p1 == 0x03 && self.u2f_wait > 0 {
                self.u2f_wait -= 1;
                return sw(self, &[], 0x6985);
            }
            self.counter += 1;
            let up = if p1 == 0x03 { 1u8 } else { 0 };
            let mut signed = app.to_vec();
            signed.push(up);
            signed.extend_from_slice(&self.counter.to_be_bytes());
            signed.extend_from_slice(chal);
            let sig = Self::sign_with(&kh, &signed).unwrap();
            let mut d = vec![up];
            d.extend_from_slice(&self.counter.to_be_bytes());
            d.extend_from_slice(&sig);
            sw(self, &d, 0x9000);
        }

        fn complete(&mut self) {
            let msg = std::mem::take(&mut self.inbuf);
            match self.cmd {
                CMD_INIT => {
                    self.cid = [1, 2, 3, 4];
                    let mut d = msg[..8].to_vec();
                    d.extend_from_slice(&self.cid);
                    d.extend_from_slice(&[2, 1, 0, 0]);
                    d.push(if self.u2f_only { 0 } else { CAP_CBOR });
                    let saved = self.cid;
                    self.cid = [0xff; 4];
                    self.reply(CMD_INIT, &d);
                    self.cid = saved;
                }
                CMD_CBOR if !self.u2f_only => self.handle_cbor(&msg),
                CMD_MSG => self.handle_msg(&msg),
                CMD_CANCEL => {}
                _ => self.reply(CMD_ERROR, &[0x01]),
            }
        }
    }

    impl HidDevice for SoftKey {
        fn write_report(&mut self, r: &[u8; REPORT]) -> std::io::Result<()> {
            if r[4] & 0x80 != 0 {
                self.cmd = r[4] & 0x7f;
                self.expect = u16::from_be_bytes([r[5], r[6]]) as usize;
                self.inbuf = r[7..(7 + self.expect).min(REPORT)].to_vec();
            } else {
                let n = (self.expect - self.inbuf.len()).min(REPORT - 5);
                self.inbuf.extend_from_slice(&r[5..5 + n]);
            }
            if self.inbuf.len() >= self.expect {
                self.complete();
            }
            Ok(())
        }
        fn read_report(&mut self, _timeout: Duration) -> std::io::Result<Option<[u8; REPORT]>> {
            Ok(self.out.pop_front())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::soft::SoftKey;
    use super::*;
    use std::cell::RefCell;

    pub struct TestUi {
        pub pins: RefCell<Vec<&'static str>>,
        pub touched: RefCell<u32>,
        pub asked: RefCell<Vec<Option<u32>>>,
    }
    impl Ui for TestUi {
        fn touch(&self) {
            *self.touched.borrow_mut() += 1;
        }
        fn pin(&self, retries: Option<u32>, _device: &str) -> Option<zeroize::Zeroizing<String>> {
            self.asked.borrow_mut().push(retries);
            let mut p = self.pins.borrow_mut();
            (!p.is_empty()).then(|| zeroize::Zeroizing::new(p.remove(0).to_string()))
        }
    }
    fn ui(pins: Vec<&'static str>) -> TestUi {
        TestUi { pins: RefCell::new(pins), touched: RefCell::new(0), asked: RefCell::new(Vec::new()) }
    }

    fn ed_handle() -> (Vec<u8>, ed25519_dalek::VerifyingKey) {
        let sk = ed25519_dalek::SigningKey::from_bytes(&rand::random());
        let mut h = sk.to_bytes().to_vec();
        h.extend_from_slice(sk.verifying_key().as_bytes());
        (h, sk.verifying_key())
    }
    fn ec_handle() -> (Vec<u8>, p256::PublicKey) {
        use p256::pkcs8::LineEnding;
        let sk = p256::SecretKey::random(&mut rand::rngs::OsRng);
        (sk.to_sec1_pem(LineEnding::LF).unwrap().as_bytes().to_vec(), sk.public_key())
    }
    fn req(handle: Vec<u8>, uv: bool) -> Request {
        Request { application: "ssh:".into(), key_handle: handle, user_presence: true, user_verification: uv }
    }
    /// What the SSH server checks: signature over SHA256(app) | flags | counter | SHA256(message)
    fn signed_data(a: &Assertion, msg: &[u8]) -> Vec<u8> {
        let mut d = Sha256::digest(b"ssh:").to_vec();
        d.push(a.flags);
        d.extend_from_slice(&a.counter.to_be_bytes());
        d.extend_from_slice(&Sha256::digest(msg));
        d
    }

    #[test]
    fn ctap2_ed25519_with_touch() {
        let (h, vk) = ed_handle();
        let ui = ui(vec![]);
        let mut devs: Vec<Box<dyn HidDevice>> = vec![Box::new(SoftKey::new())];
        let a = sign(&mut devs, &req(h, false), b"session data", &ui).unwrap();
        assert_eq!(a.flags & 1, 1);
        assert_eq!(*ui.touched.borrow(), 1);
        let sig = ed25519_dalek::Signature::from_slice(&a.signature).unwrap();
        vk.verify_strict(&signed_data(&a, b"session data"), &sig).unwrap();
    }

    #[test]
    fn ctap2_ecdsa_with_pin_and_retry() {
        use p256::ecdsa::signature::Verifier;
        let (h, pk) = ec_handle();
        let mut key = SoftKey::new();
        key.pin = Some("1234".into());
        let ui = ui(vec!["0000", "1234"]);
        let mut devs: Vec<Box<dyn HidDevice>> = vec![Box::new(key)];
        let a = sign(&mut devs, &req(h, true), b"m", &ui).unwrap();
        assert_eq!(a.flags & 0x05, 0x05, "presence and verification");
        assert_eq!(*ui.asked.borrow(), vec![None, Some(7)]);
        let sig = p256::ecdsa::Signature::from_der(&a.signature).unwrap();
        p256::ecdsa::VerifyingKey::from(pk).verify(&signed_data(&a, b"m"), &sig).unwrap();
    }

    #[test]
    fn always_uv_key_asks_for_the_pin_and_cancel_stops() {
        let (h, _) = ed_handle();
        let mut key = SoftKey::new();
        key.pin = Some("9876".into());
        key.always_uv = true;
        let mut devs: Vec<Box<dyn HidDevice>> = vec![Box::new(key)];
        let ok = ui(vec!["9876"]);
        assert!(sign(&mut devs, &req(h.clone(), false), b"x", &ok).is_ok());
        let cancel = ui(vec![]);
        assert!(matches!(sign(&mut devs, &req(h, false), b"x", &cancel), Err(FidoError::Cancelled)));
    }

    #[test]
    fn pin_protocol_2_with_token_permissions() {
        let (h, vk) = ed_handle();
        let mut key = SoftKey::new();
        key.pin = Some("4321".into());
        key.protocols = vec![2];
        key.token_permissions = true;
        let ui = ui(vec!["4321"]);
        let mut devs: Vec<Box<dyn HidDevice>> = vec![Box::new(key)];
        let a = sign(&mut devs, &req(h, true), b"p2", &ui).unwrap();
        assert_eq!(a.flags & 0x05, 0x05);
        vk.verify_strict(&signed_data(&a, b"p2"), &ed25519_dalek::Signature::from_slice(&a.signature).unwrap()).unwrap();
    }

    #[test]
    fn a_definite_answer_beats_an_always_uv_key() {
        let (h, _) = ed_handle();
        // first key: alwaysUv, does not hold the credential but cannot say so silently
        let mut other = SoftKey::new();
        other.always_uv = true;
        other.pin = Some("0000".into());
        other.only = Some(vec![1; 64]);
        let other_log = other.log.clone();
        let mut holder = SoftKey::new();
        holder.only = Some(h.clone());
        let ui = ui(vec![]);
        let mut devs: Vec<Box<dyn HidDevice>> = vec![Box::new(other), Box::new(holder)];
        assert!(sign(&mut devs, &req(h, false), b"two", &ui).is_ok());
        assert!(ui.asked.borrow().is_empty(), "no PIN for the wrong key");
        assert!(other_log.lock().unwrap().is_empty(), "nothing signed on the wrong key");
    }

    #[test]
    fn failed_biometrics_fall_back_to_the_pin() {
        let (h, _) = ed_handle();
        let mut key = SoftKey::new();
        key.pin = Some("1111".into());
        key.builtin_uv = Some(false);
        let ui = ui(vec!["1111"]);
        let mut devs: Vec<Box<dyn HidDevice>> = vec![Box::new(key)];
        assert!(sign(&mut devs, &req(h.clone(), true), b"bio", &ui).is_ok());
        assert_eq!(ui.asked.borrow().len(), 1, "PIN asked after the failed fingerprint");
        // Working biometrics: no PIN
        let mut ok = SoftKey::new();
        ok.pin = Some("1111".into());
        ok.builtin_uv = Some(true);
        let ui2 = self::ui(vec![]);
        let mut devs: Vec<Box<dyn HidDevice>> = vec![Box::new(ok)];
        assert!(sign(&mut devs, &req(h, true), b"bio", &ui2).is_ok());
        assert!(ui2.asked.borrow().is_empty());
    }

    #[test]
    fn oversized_or_stalled_messages_end_with_an_error() {
        // An init packet announcing more than one CTAPHID message can hold
        struct Bad(u16, bool);
        impl HidDevice for Bad {
            fn write_report(&mut self, _: &[u8; REPORT]) -> std::io::Result<()> {
                Ok(())
            }
            fn read_report(&mut self, _: Duration) -> std::io::Result<Option<[u8; REPORT]>> {
                if self.1 {
                    return Ok(None); // nothing more ever comes
                }
                self.1 = true;
                let mut r = [0u8; REPORT];
                r[..4].copy_from_slice(&[9, 9, 9, 9]);
                r[4] = 0x80 | CMD_CBOR;
                r[5..7].copy_from_slice(&self.0.to_be_bytes());
                Ok(Some(r))
            }
        }
        let deadline = Instant::now() + Duration::from_millis(300);
        assert!(matches!(receive(&mut Bad(60000, false), [9, 9, 9, 9], deadline, None), Err(FidoError::Device(_))));
        let deadline = Instant::now() + Duration::from_millis(300);
        assert!(matches!(receive(&mut Bad(500, false), [9, 9, 9, 9], deadline, None), Err(FidoError::Timeout)));
    }

    #[test]
    fn u2f_only_key_polls_for_presence() {
        use p256::ecdsa::signature::Verifier;
        let (h, pk) = ec_handle();
        let mut key = SoftKey::new();
        key.u2f_only = true;
        let ui = ui(vec![]);
        let mut devs: Vec<Box<dyn HidDevice>> = vec![Box::new(key)];
        let a = sign(&mut devs, &req(h, false), b"u2f", &ui).unwrap();
        assert_eq!(a.flags, 1);
        assert_eq!(*ui.touched.borrow(), 1);
        let sig = p256::ecdsa::Signature::from_der(&a.signature).unwrap();
        p256::ecdsa::VerifyingKey::from(pk).verify(&signed_data(&a, b"u2f"), &sig).unwrap();
    }

    #[test]
    fn picks_the_device_that_holds_the_key() {
        let (h, _) = ec_handle();
        // first device answers "no credentials", the second holds the key
        struct Refuse(SoftKey);
        impl HidDevice for Refuse {
            fn write_report(&mut self, r: &[u8; REPORT]) -> std::io::Result<()> {
                self.0.write_report(r)
            }
            fn read_report(&mut self, t: Duration) -> std::io::Result<Option<[u8; REPORT]>> {
                let r = self.0.read_report(t)?;
                Ok(r.map(|mut r| {
                    // turn a successful CBOR reply into "no credentials"
                    if r[4] == 0x80 | CMD_CBOR && r[7] == 0 && u16::from_be_bytes([r[5], r[6]]) > 1 {
                        r[5] = 0;
                        r[6] = 1;
                        r[7] = ERR_NO_CREDENTIALS;
                    }
                    r
                }))
            }
        }
        let other = SoftKey::new();
        let holder = SoftKey::new();
        let log = holder.log.clone();
        let ui = ui(vec![]);
        let mut devs: Vec<Box<dyn HidDevice>> = vec![Box::new(Refuse(other)), Box::new(holder)];
        let a = sign(&mut devs, &req(h, false), b"multi", &ui).unwrap();
        assert_eq!(a.flags & 1, 1);
        // silent check on the holder (up=false), then the real signature
        assert_eq!(*log.lock().unwrap(), vec!["assert up=false flags=0".to_string(), "assert up=true flags=1".to_string()]);
    }
}
