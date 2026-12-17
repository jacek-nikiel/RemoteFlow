use crate::vault::cipher::fingerprint_from_digest;
use crate::vault::known_hosts::HostTrust;
use std::io::{Read, Write};
use std::net::ToSocketAddrs;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};

/// Checks a server identity against the trusted-hosts store: "SHA256:…" (RDP certificate) or
/// "<key type> SHA256:…" (SSH host key).
#[derive(Clone)]
pub struct HostKeyVerifier(pub Arc<dyn Fn(&str) -> Result<HostTrust, String> + Send + Sync>);

impl std::fmt::Debug for HostKeyVerifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HostKeyVerifier")
    }
}

#[derive(Clone)]
pub struct SshConnectionConfig {
    pub auth_type: String,
    pub certificate: Option<String>,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: Option<String>,
    pub private_key: Option<String>,
    pub passphrase: Option<String>,
    /// Mandatory: the server's host key is verified BEFORE any credentials are sent.
    pub host_key_verifier: HostKeyVerifier,
    /// Jump host (ProxyJump): the connection is made through this server (which may itself
    /// have a jump host). Its name is shown in errors.
    pub jump: Option<Box<JumpHost>>,
}

/// A saved SSH connection used as a jump host.
#[derive(Clone, Debug)]
pub struct JumpHost {
    pub name: String,
    pub config: SshConnectionConfig,
}

/// Secrets are wiped from memory when a config (or any clone of it) is dropped.
impl Drop for SshConnectionConfig {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        for secret in [&mut self.password, &mut self.private_key, &mut self.passphrase].into_iter().flatten() {
            secret.zeroize();
        }
    }
}

/// Never prints the secrets.
impl std::fmt::Debug for SshConnectionConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshConnectionConfig")
            .field("auth_type", &self.auth_type)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("jump", &self.jump.as_ref().map(|j| j.name.as_str()))
            .finish_non_exhaustive()
    }
}

pub enum SshWorkerCommand {
    Input(Vec<u8>),
    Resize(u32, u32),
    /// Flow control from the terminal: stop reading output while xterm.js is behind (the SSH
    /// window then fills and the server waits), continue when it caught up.
    Pause(bool),
    /// Current directory of the terminal's shell (SFTP "directory from the terminal")
    Cwd(std::sync::mpsc::Sender<Result<crate::session::terminal_cwd::TerminalCwd, String>>),
    Close,
}

/// Folder for the rare Windows fallback in [`ssh_connect_raw`] (per-user, not shared %TEMP%).
#[cfg(not(test))]
fn key_tmp_dir() -> std::path::PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("RemoteFlow")
        .join("ssh-tmp")
}

/// Tests never touch the user's real folder (the sweep would delete its files).
#[cfg(test)]
fn key_tmp_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("remoteflow-test-ssh-tmp-{}", std::process::id()))
}

/// Overwrites a file with zeros before deleting it (best effort – SSD wear levelling may keep
/// old blocks, which is why this path is only a last-resort fallback).
fn wipe_file(path: &std::path::Path) {
    if let Ok(meta) = std::fs::metadata(path) {
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(path) {
            let zeros = vec![0u8; meta.len() as usize];
            let _ = f.write_all(&zeros);
            let _ = f.sync_all();
        }
    }
    let _ = std::fs::remove_file(path);
}

/// Removes key files left behind by a crash or a killed process (called at startup).
pub fn sweep_stale_key_files() {
    // Files from versions before 1.1.2 were written to %TEMP%
    let legacy = std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten();
    let current = std::fs::read_dir(key_tmp_dir()).into_iter().flatten().flatten();
    for entry in legacy.chain(current) {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("rf_ssh_") && name.ends_with(".tmp") {
            wipe_file(&entry.path());
        }
    }
}

/// Private key written to disk only for the duration of one authentication; wiped on drop.
#[cfg_attr(not(windows), allow(dead_code))]
struct TempKeyFile {
    path: std::path::PathBuf,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl TempKeyFile {
    fn create(content: &[u8]) -> std::io::Result<Self> {
        let dir = key_tmp_dir();
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("rf_ssh_{}.tmp", uuid::Uuid::new_v4()));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true); // never follow / reuse an existing file
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&path)?;
        let guard = TempKeyFile { path };
        f.write_all(content)?;
        f.sync_all()?;
        Ok(guard)
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TempKeyFile {
    fn drop(&mut self) {
        wipe_file(&self.path);
    }
}

/// Public-key authentication with a key held in memory.
/// On Unix the `ssh2` crate exposes this. On Windows the libssh2 function is called directly
/// (written when libssh2 used WinCNG there, where the crate hid the method; now OpenSSL is used
/// on every platform and both ways reach the same libssh2 call).
pub(crate) fn pubkey_from_memory(sess: &ssh2::Session, username: &str, public_key: Option<&str>, key: &str, passphrase: Option<&str>) -> bool {
    #[cfg(not(windows))]
    {
        sess.userauth_pubkey_memory(username, public_key, key, passphrase).is_ok()
    }
    #[cfg(windows)]
    {
        // NUL-terminated copies for C; the key and passphrase copies are wiped on drop.
        fn c_bytes(s: &str) -> Option<zeroize::Zeroizing<Vec<u8>>> {
            if s.as_bytes().contains(&0) {
                return None;
            }
            let mut v = zeroize::Zeroizing::new(Vec::with_capacity(s.len() + 1));
            v.extend_from_slice(s.as_bytes());
            v.push(0);
            Some(v)
        }
        let (Some(user), Some(priv_key)) = (c_bytes(username), c_bytes(key)) else {
            return false;
        };
        let pass = match passphrase.map(c_bytes) {
            Some(Some(p)) => Some(p),
            Some(None) => return false,
            None => None,
        };
        let public = match public_key.map(c_bytes) {
            Some(Some(p)) => Some(p),
            Some(None) => return false,
            None => None,
        };
        let mut raw = sess.raw();
        let rc = unsafe {
            libssh2_sys::libssh2_userauth_publickey_frommemory(
                &mut *raw,
                user.as_ptr() as *const _,
                username.len() as _,
                public.as_ref().map(|p| p.as_ptr() as *const _).unwrap_or(std::ptr::null()),
                public_key.map(str::len).unwrap_or(0),
                priv_key.as_ptr() as *const _,
                key.len() as _,
                pass.as_ref().map(|p| p.as_ptr() as *const _).unwrap_or(std::ptr::null()),
            )
        };
        rc == 0
    }
}

/// Time limit for the SSH handshake and authentication. Without it a server that accepts the
/// TCP connection but never answers would block the thread forever (closing the tab did not help).
#[cfg(not(test))]
const HANDSHAKE_TIMEOUT_MS: u32 = 20_000;
#[cfg(test)]
const HANDSHAKE_TIMEOUT_MS: u32 = 1_500;

/// Host key type name as kept with a trusted host ("ssh-ed25519 SHA256:…").
fn host_key_type_name(t: ssh2::HostKeyType) -> Option<&'static str> {
    Some(match t {
        ssh2::HostKeyType::Rsa => "ssh-rsa",
        ssh2::HostKeyType::Dss => "ssh-dss",
        ssh2::HostKeyType::Ecdsa256 => "ecdsa-sha2-nistp256",
        ssh2::HostKeyType::Ecdsa384 => "ecdsa-sha2-nistp384",
        ssh2::HostKeyType::Ecdsa521 => "ecdsa-sha2-nistp521",
        ssh2::HostKeyType::Ed25519 => "ssh-ed25519",
        _ => return None,
    })
}

/// Host key algorithms that produce a key of the given type.
fn host_key_algorithms(key_type: &str) -> &'static [&'static str] {
    match key_type {
        "ssh-rsa" => &["rsa-sha2-512", "rsa-sha2-256", "ssh-rsa"],
        "ssh-dss" => &["ssh-dss"],
        "ecdsa-sha2-nistp256" => &["ecdsa-sha2-nistp256"],
        "ecdsa-sha2-nistp384" => &["ecdsa-sha2-nistp384"],
        "ecdsa-sha2-nistp521" => &["ecdsa-sha2-nistp521"],
        "ssh-ed25519" => &["ssh-ed25519"],
        _ => &[],
    }
}

/// Host key preference: the algorithms of `first` (when supported), then the rest in libssh2's
/// order. The server takes the first algorithm of the client's list it also has, so a server with
/// several host keys keeps presenting the one remembered for it.
fn host_key_preference(supported: &[String], first: &str) -> String {
    let first = host_key_algorithms(first);
    let mut list: Vec<&str> = first.iter().copied().filter(|a| supported.iter().any(|s| s == a)).collect();
    list.extend(supported.iter().map(String::as_str).filter(|a| !first.contains(a)));
    list.join(",")
}

/// Transport ciphers in OpenSSH's own order: chacha20-poly1305, AES-CTR, then AES-GCM. libssh2
/// (1.11+) puts AES-GCM ahead of AES-CTR; OpenSSH 6.2 built against OpenSSL < 1.0 (e.g. FreeBSD
/// 9.2) advertises AES-GCM without implementing it and drops the connection when it is chosen
/// ("matching cipher is not supported", issue #12). All of them are considered secure; nothing is
/// removed, only the order changes.
const CIPHER_ORDER: &[&str] = &[
    "chacha20-poly1305@openssh.com",
    "aes128-ctr",
    "aes192-ctr",
    "aes256-ctr",
    "aes128-gcm@openssh.com",
    "aes256-gcm@openssh.com",
];

/// MACs in OpenSSH's order: encrypt-then-MAC first (libssh2 lists the older encrypt-and-MAC
/// variants first). Matters with AES-CTR; chacha20-poly1305 and AES-GCM have their own.
const MAC_ORDER: &[&str] = &[
    "hmac-sha2-256-etm@openssh.com",
    "hmac-sha2-512-etm@openssh.com",
    "hmac-sha1-etm@openssh.com",
    "hmac-sha2-256",
    "hmac-sha2-512",
    "hmac-sha1",
];

/// `order` first (only what this build supports), then everything else in libssh2's order.
fn method_preference(supported: &[String], order: &[&str]) -> String {
    let mut list: Vec<&str> = order.iter().copied().filter(|a| supported.iter().any(|s| s == a)).collect();
    list.extend(supported.iter().map(String::as_str).filter(|a| !order.contains(a)));
    list.join(",")
}

/// Fingerprint ("SHA256:…") and key type of the host key the server presented.
fn presented_host_key(sess: &ssh2::Session) -> Result<(String, Option<&'static str>), String> {
    let digest = sess
        .host_key_hash(ssh2::HashType::Sha256)
        .ok_or_else(|| tr!("Serwer SSH nie przedstawił klucza hosta", "The SSH server did not present a host key").to_string())?;
    let key_type = sess.host_key().and_then(|(_, t)| host_key_type_name(t));
    Ok((fingerprint_from_digest(digest), key_type))
}

/// Connects (directly or through the jump host) and runs the SSH handshake. `host_key_first`:
/// host key type to ask the server for first; `host_key_only`: the only host key type accepted.
fn open_session(config: &SshConnectionConfig, host_key_first: Option<&str>, host_key_only: Option<&str>) -> Result<ssh2::Session, String> {
    // Host and port go to the resolver separately – "host:port" broke IPv6 literals (::1 -> "::1:22")
    let host = crate::session::bare_host(&config.host);
    let addr_str = crate::session::host_port(&config.host, config.port);
    let mut tcp_stream = None;
    let mut connected_addr = None;

    if let Some(jump) = &config.jump {
        // Through the jump host: a channel to host:port on it, joined to a local socket that
        // this session uses like a TCP connection (see jump.rs)
        tcp_stream = Some(crate::session::jump::connect_via(jump, host, config.port)?);
    } else if let Ok(addrs) = (host, config.port).to_socket_addrs() {
        for addr in addrs {
            if let Ok(stream) = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(4)) {
                let _ = stream.set_nodelay(true);

                // Enable OS-level TCP KeepAlive so NAT gateways and firewalls never drop idle TCP state
                let socket = socket2::Socket::from(stream);
                let keepalive = socket2::TcpKeepalive::new()
                    .with_time(std::time::Duration::from_secs(15))
                    .with_interval(std::time::Duration::from_secs(5));
                let _ = socket.set_tcp_keepalive(&keepalive);
                let stream: std::net::TcpStream = socket.into();

                tcp_stream = Some(stream);
                connected_addr = Some(addr);
                break;
            }
        }
    }

    let tcp = tcp_stream.ok_or_else(|| {
        tr!("Nie udało się połączyć z hostem '{}': brak odpowiedzi (sprawdź adres IP i port)", "Could not connect to host '{}': no response (check the IP address and port)", addr_str)
    })?;

    let mut sess = ssh2::Session::new().map_err(|e| tr!("Błąd inicjalizacji biblioteki SSH: {}", "SSH library initialisation error: {}", e))?;
    sess.set_tcp_stream(tcp);
    // Covers the handshake, the host key check and authentication; callers set their own
    // timeout (or non-blocking mode) for the rest of the session.
    sess.set_timeout(HANDSHAKE_TIMEOUT_MS);
    // Ciphers and MACs in OpenSSH's order, both directions (see CIPHER_ORDER / MAC_ORDER)
    for (t, order) in [
        (ssh2::MethodType::CryptCs, CIPHER_ORDER),
        (ssh2::MethodType::CryptSc, CIPHER_ORDER),
        (ssh2::MethodType::MacCs, MAC_ORDER),
        (ssh2::MethodType::MacSc, MAC_ORDER),
    ] {
        let supported: Vec<String> = sess.supported_algs(t).map(|v| v.into_iter().map(str::to_string).collect()).unwrap_or_default();
        if !supported.is_empty() {
            sess.method_pref(t, &method_preference(&supported, order))
                .map_err(|e| tr!("Błąd inicjalizacji biblioteki SSH: {}", "SSH library initialisation error: {}", e))?;
        }
    }
    if let Some(only) = host_key_only {
        sess.method_pref(ssh2::MethodType::HostKey, &host_key_algorithms(only).join(","))
            .map_err(|e| tr!("Błąd inicjalizacji biblioteki SSH: {}", "SSH library initialisation error: {}", e))?;
    } else if let Some(first) = host_key_first {
        let supported: Vec<String> = sess.supported_algs(ssh2::MethodType::HostKey).map(|v| v.into_iter().map(str::to_string).collect()).unwrap_or_default();
        let _ = sess.method_pref(ssh2::MethodType::HostKey, &host_key_preference(&supported, first));
    }
    if let Err(e) = sess.handshake() {
        let mut msg = tr!("Błąd negocjacji SSH (Handshake): {}", "SSH handshake error: {}", e);
        // KEX failure: no common algorithm – say which ones the server offers (see ssh_algos.rs)
        if e.code() == ssh2::ErrorCode::Session(-5) {
            if let Some(addr) = connected_addr {
                if let Ok(server) = crate::session::ssh_algos::probe(addr, std::time::Duration::from_secs(5)) {
                    if let Some(why) = crate::session::ssh_algos::explain(&server, &crate::session::ssh_algos::supported(&sess)) {
                        msg = format!("{msg}\n{why}");
                    }
                }
            }
        }
        // The server ended the key exchange itself (it agreed on an algorithm it then could not
        // use, or refused the client): nothing more to be learned from the client side
        if e.code() == ssh2::ErrorCode::Session(-8) {
            msg = format!(
                "{msg}\n{}",
                tr!(
                    "Serwer przerwał wymianę kluczy. Częsta przyczyna: bardzo stary serwer SSH, który ogłasza algorytm, którego nie obsługuje – szczegóły są w dzienniku serwera (np. „matching cipher is not supported”).",
                    "The server aborted the key exchange. A common cause: a very old SSH server that advertises an algorithm it does not support – the server's log has the details (e.g. \"matching cipher is not supported\")."
                )
            );
        }
        // The TCP connection was accepted but no SSH greeting came (e.g. a VPN adapter or a
        // firewall/proxy took the connection, or the port is not SSH) – #12
        // (Session(-13) after a clean close, Session(-43) after a reset – the message is the same)
        if e.message().contains("getting banner") {
            msg = format!(
                "{msg}\n{}",
                tr!(
                    "Połączenie TCP zostało nawiązane, ale serwer nie przysłał powitania SSH i je zamknął. Sprawdź, czy pod tym portem działa SSH oraz czy połączenia nie przejmuje VPN, zapora lub serwer proxy.",
                    "The TCP connection was opened, but the server sent no SSH greeting and closed it. Check that SSH runs on this port and that a VPN, firewall or proxy does not take over the connection."
                )
            );
        }
        return Err(msg);
    }
    Ok(sess)
}

pub fn ssh_connect_raw(config: &SshConnectionConfig) -> Result<ssh2::Session, String> {
    validate_auth(config)?;
    let addr_str = crate::session::host_port(&config.host, config.port);
    // The server is asked first for the key type remembered for it (servers have several host
    // keys – RSA, ECDSA, Ed25519 – and present the one matching the client's preference)
    let stored = crate::vault::known_hosts::stored_ssh_key(&config.host, config.port);
    let mut sess = open_session(config, stored.as_ref().and_then(|s| s.key_type.as_deref()), None)?;
    let (mut fingerprint, mut key_type) = presented_host_key(&sess)?;

    // Entry saved before key types were kept (or by a build with fewer algorithms, e.g. WinCNG
    // on Windows that had only RSA): a different fingerprint may just be another host key of the
    // same server. Each other key type is tried; the server proves it holds the remembered key
    // in the key exchange, so a match identifies it as safely as before.
    if let Some(st) = stored.as_ref().filter(|s| s.key_type.is_none() && s.fingerprint != fingerprint) {
        for other in ["ssh-ed25519", "ecdsa-sha2-nistp256", "ecdsa-sha2-nistp384", "ecdsa-sha2-nistp521", "ssh-rsa"] {
            if Some(other) == key_type {
                continue;
            }
            let Ok(alt) = open_session(config, None, Some(other)) else { continue };
            if let Ok((fp, kt)) = presented_host_key(&alt) {
                if fp == st.fingerprint {
                    sess = alt;
                    fingerprint = fp;
                    key_type = kt;
                    break;
                }
            }
        }
    }

    // Host key verification (TOFU) – must happen before any authentication attempt,
    // otherwise a man-in-the-middle would receive the password.
    let presented = match key_type {
        Some(t) => format!("{t} {fingerprint}"),
        None => fingerprint,
    };
    (config.host_key_verifier.0)(&presented)?;
    // Abandoned by the login time limit: no credentials are sent any more
    if crate::session::agent::aborted() {
        return Err(tr!("Logowanie przerwane (limit czasu).", "Login abandoned (time limit).").to_string());
    }

    if matches!(config.auth_type.as_str(), "key" | "certificate") {
      if let Some(key_content) = &config.private_key {
        let trimmed = key_content.trim();
        if !trimmed.is_empty() {
            let passphrase = config.passphrase.as_deref().filter(|p| !p.is_empty());
            let certificate = if config.auth_type == "certificate" { config.certificate.as_deref() } else { None };
            // libssh2 expects a public certificate file for file-based authentication.
            let certificate_file = certificate.map(|c| TempKeyFile::create(c.as_bytes())).transpose()
                .map_err(|e| tr!("Nie można przygotować certyfikatu SSH: {}", "Cannot prepare the SSH certificate: {}", e))?;
            let key_path = std::path::Path::new(trimmed);
            let is_path = !trimmed.contains('\n') && key_path.is_file();
            // A one-line value naming an existing file: read with the same checks as a picked key
            // file (size limit, private key header) – never any other file
            let file_text = if is_path {
                Some(crate::session::read_private_key_file(key_path).map(zeroize::Zeroizing::new)?)
            } else {
                None
            };
            let key_text: &str = file_text.as_deref().map(String::as_str).unwrap_or(key_content);
            if let Some(msg) = crate::session::ssh_keyauth::unsupported_format_message(key_text) {
                return Err(msg);
            }
            if crate::session::ppk::is_ppk(key_text) {
                // PuTTY key (.ppk): converted to OpenSSH in memory – the file stays as it is
                let converted = crate::session::ppk::to_openssh(key_text, passphrase, None).map_err(|e| e.message())?;
                crate::session::ssh_keyauth::authenticate(&sess, &config.username, &converted, None, certificate)?;
            } else if crate::session::ssh_keyauth::is_openssh_key(key_text) {
                // OpenSSH format (default of current ssh-keygen): decoded in Rust – works on
                // Windows too (WinCNG cannot read it) and reports a wrong passphrase clearly.
                crate::session::ssh_keyauth::authenticate(&sess, &config.username, key_text, passphrase, certificate)?;
            } else if is_path {
                // The user's own key file: libssh2 reads it directly – no copy is ever written.
                let _ = sess.userauth_pubkey_file(&config.username, certificate_file.as_ref().map(TempKeyFile::path), key_path, passphrase);
            } else {
                // Key stored in the vault: authenticate from memory on every platform
                // (OpenSSL backend on Unix, WinCNG + crypt32 on Windows).
                let authed = pubkey_from_memory(&sess, &config.username, certificate, key_content, passphrase);
                #[cfg(not(windows))]
                let _ = authed;

                // WinCNG cannot decrypt passphrase-protected PEM keys held in memory, only from a
                // file. Only in that case a short-lived, owner-only file is used and wiped right away.
                #[cfg(windows)]
                {
                    if !authed && passphrase.is_some() {
                        if let Ok(tmp) = TempKeyFile::create(key_content.as_bytes()) {
                            let _ = sess.userauth_pubkey_file(&config.username, certificate_file.as_ref().map(TempKeyFile::path), tmp.path(), passphrase);
                        }
                    }
                }
            }
        }
      }
    }

    if config.auth_type == "password" {
        password_login(&sess, &config.username, config.password.as_deref().unwrap_or_default());
    }

    if config.auth_type == "agent" {
        // Also FIDO2 security keys (sk-…) held by the agent – see agent.rs
        crate::session::agent::authenticate(&sess, &config.username)?;
    }

    if !sess.authenticated() {
        return Err(tr!(
            "Niepowodzenie logowania dla użytkownika '{}' na serwerze {}. Sprawdź hasło lub klucz.", "Login failed for user '{}' on server {}. Check the password or key.",
            config.username, addr_str
        ));
    }

    Ok(sess)
}

/// Password login: the "password" method, and "keyboard-interactive" when the server does not
/// offer "password" or rejects it there (e.g. old OpenSSH / PAM setups that only allow
/// publickey,keyboard-interactive – issue #12).
fn password_login(sess: &ssh2::Session, username: &str, password: &str) {
    // The "none" request also tells which methods the server allows (None = unknown: try both)
    let methods = match sess.auth_methods(username) {
        Ok(m) => Some(m.to_string()),
        Err(_) => None,
    };
    if sess.authenticated() {
        return;
    }
    let offers = |name: &str| methods.as_deref().is_none_or(|m| m.split(',').any(|x| x.trim() == name));
    if offers("password") {
        let _ = sess.userauth_password(username, password);
    }
    if !sess.authenticated() && offers("keyboard-interactive") {
        let mut prompter = PasswordPrompter { password, answered: false };
        let _ = sess.userauth_keyboard_interactive(username, &mut prompter);
    }
}

/// Answers keyboard-interactive with the saved password – only once and only to a single hidden
/// question (the password prompt). Anything else (a one-time code, a second factor, a visible
/// question) gets an empty answer, so the password is never sent as the reply to another question.
struct PasswordPrompter<'a> {
    password: &'a str,
    answered: bool,
}

impl ssh2::KeyboardInteractivePrompt for PasswordPrompter<'_> {
    fn prompt<'b>(&mut self, _username: &str, _instructions: &str, prompts: &[ssh2::Prompt<'b>]) -> Vec<String> {
        answer_prompts(&mut self.answered, self.password, prompts.iter().map(|p| p.echo))
    }
}

fn answer_prompts(answered: &mut bool, password: &str, echo: impl ExactSizeIterator<Item = bool>) -> Vec<String> {
    let n = echo.len();
    echo.map(|visible| {
        if n == 1 && !visible && !*answered {
            *answered = true;
            password.to_string()
        } else {
            String::new()
        }
    })
    .collect()
}

#[cfg(test)]
mod banner_tests {
    use super::*;

    /// A port that accepts the TCP connection and closes it without an SSH greeting (a VPN
    /// adapter or proxy taking the connection) gets an explanation, not only "Session(-13)".
    #[test]
    fn closed_without_greeting_is_explained() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                drop(stream);
            }
        });
        let config = SshConnectionConfig {
            auth_type: "password".into(),
            certificate: None,
            host: "127.0.0.1".into(),
            port,
            username: "nobody".into(),
            password: Some("x".into()),
            private_key: None,
            passphrase: None,
            host_key_verifier: HostKeyVerifier(Arc::new(|_| Ok(HostTrust::Known))),
            jump: None,
        };
        let err = ssh_connect_raw(&config).err().expect("must fail");
        assert!(err.contains("SSH greeting") || err.contains("powitania SSH"), "{err}");
    }
}

#[cfg(test)]
mod keyboard_interactive_tests {
    use super::answer_prompts;

    #[test]
    fn password_goes_only_to_a_single_hidden_prompt_once() {
        let mut answered = false;
        // An informational round without questions
        assert!(answer_prompts(&mut answered, "pw", std::iter::empty()).is_empty());
        assert!(!answered);
        // The password prompt
        assert_eq!(answer_prompts(&mut answered, "pw", [false].into_iter()), vec!["pw"]);
        // A following question (e.g. a one-time code) gets no password
        assert_eq!(answer_prompts(&mut answered, "pw", [false].into_iter()), vec![""]);
    }

    #[test]
    fn visible_or_several_questions_get_no_password() {
        let mut answered = false;
        assert_eq!(answer_prompts(&mut answered, "pw", [true].into_iter()), vec![""]);
        assert_eq!(answer_prompts(&mut answered, "pw", [false, false].into_iter()), vec!["", ""]);
        assert!(!answered);
    }
}

fn validate_auth(config: &SshConnectionConfig) -> Result<(), String> {
    match config.auth_type.as_str() {
        "password" | "agent" => Ok(()),
        "key" | "certificate" => {
            if config.private_key.as_deref().is_none_or(|k| k.trim().is_empty()) {
                return Err(tr!("Brak klucza prywatnego SSH", "SSH private key is missing").into());
            }
            if config.auth_type == "certificate" && config.certificate.as_deref().is_none_or(|c| {
                !c.split_whitespace().next().is_some_and(|kind| kind.ends_with("-cert-v01@openssh.com"))
            }) {
                return Err(tr!("Brak poprawnego certyfikatu OpenSSH", "A valid OpenSSH certificate is required").into());
            }
            Ok(())
        }
        _ => Err(tr!("Nieobsługiwany typ uwierzytelnienia SSH", "Unsupported SSH authentication type").into()),
    }
}

/// Converts the complete UTF-8 prefix of `pending` to text and keeps an incomplete trailing
/// character (at most 3 bytes) for the next read. Invalid bytes are replaced (lossy).
fn take_utf8(pending: &mut Vec<u8>) -> String {
    match std::str::from_utf8(pending) {
        Ok(s) => {
            let out = s.to_string();
            pending.clear();
            out
        }
        Err(e) if e.error_len().is_none() && pending.len() - e.valid_up_to() < 4 => {
            // Incomplete character at the end – wait for the rest of it
            let valid = e.valid_up_to();
            let out = String::from_utf8_lossy(&pending[..valid]).to_string();
            pending.drain(..valid);
            out
        }
        Err(_) => {
            // Invalid bytes in the middle: convert everything except a possible incomplete tail
            let cut = incomplete_tail_start(pending);
            let out = String::from_utf8_lossy(&pending[..cut]).to_string();
            pending.drain(..cut);
            out
        }
    }
}

/// Index where a possibly incomplete UTF-8 sequence starts at the end of `bytes` (or len).
fn incomplete_tail_start(bytes: &[u8]) -> usize {
    let len = bytes.len();
    for back in 1..=3.min(len) {
        let b = bytes[len - back];
        if b & 0b1100_0000 == 0b1000_0000 {
            continue; // continuation byte – look further back
        }
        let needed = if b >= 0xF0 { 4 } else if b >= 0xE0 { 3 } else if b >= 0xC0 { 2 } else { 1 };
        return if needed > back { len - back } else { len };
    }
    len
}

pub fn spawn_ssh_session(
    session_id: String,
    config: SshConnectionConfig,
    cmd_rx: Receiver<SshWorkerCommand>,
    app: AppHandle,
) {
    std::thread::spawn(move || {
        let data_app = app.clone();
        let data_event = format!("ssh-data-{}", session_id);
        let notice_app = app.clone();
        let notice_event = data_event.clone();
        let notice: crate::session::agent::Notice = Arc::new(move |text: String| {
            let _ = notice_app.emit(&notice_event, text);
        });
        NEXT_NOTICE.with(|n| *n.borrow_mut() = Some(notice));
        run_ssh_worker(
            config,
            cmd_rx,
            move |text: String| {
                let _ = data_app.emit(&data_event, text);
            },
            move |status: &str, message: Option<String>| {
                crate::session::report_session_status(&app, &session_id, status, message)
            },
        );
    });
}

thread_local! {
    /// Notice target (the tab's terminal) handed to the login thread of this worker.
    static NEXT_NOTICE: std::cell::RefCell<Option<crate::session::agent::Notice>> = const { std::cell::RefCell::new(None) };
}

/// Connection attempt with an overall time limit. libssh2 timeouts cover waiting for the
/// network, not every step (e.g. key handling in the crypto backend); if the attempt does not
/// finish, the tab gets an error instead of staying in "connecting" forever. The abandoned
/// attempt ends on its own; its result is dropped.
fn connect_with_deadline(config: SshConnectionConfig) -> Result<ssh2::Session, String> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};
    let (tx, rx) = std::sync::mpsc::channel();
    let notice = NEXT_NOTICE.with(|n| n.borrow().clone());
    let abort = Arc::new(AtomicBool::new(false));
    let abort_thread = abort.clone();
    // Every jump host is one more login in a row
    let mut hops = 0u32;
    let mut jump = config.jump.as_deref();
    while let Some(j) = jump {
        hops += 1;
        jump = j.config.jump.as_deref();
    }
    std::thread::spawn(move || {
        crate::session::agent::set_notice(notice);
        crate::session::agent::set_abort(Some(abort_thread));
        let _ = tx.send(ssh_connect_raw(&config));
    });
    let limit = Duration::from_millis((u64::from(HANDSHAKE_TIMEOUT_MS) * 2 + 10_000) * u64::from(1 + hops));
    // Time spent waiting for the user (security key touch / PIN) is not counted, up to a cap
    let cap = limit + Duration::from_secs(300);
    let started = Instant::now();
    let mut last = started;
    let mut counted = Duration::ZERO;
    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(result) => return result,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err("login thread ended".into()),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                let now = Instant::now();
                if !crate::session::agent::someone_waits_for_user() {
                    counted += now - last;
                }
                last = now;
                if counted >= limit || now - started >= cap {
                    // The abandoned attempt must not show a PIN window or log in later
                    abort.store(true, Ordering::SeqCst);
                    return Err(tr!(
                        "Przekroczono czas logowania ({} s) – serwer lub obsługa klucza nie odpowiada.",
                        "Login timed out ({} s) – the server or key handling does not respond.",
                        limit.as_secs()
                    ));
                }
            }
        }
    }
}

/// The terminal session loop: connects, starts the shell and moves data until the session ends.
/// `emit` sends terminal output to the UI, `set_status` reports connecting/connected/error/
/// disconnected (separate from Tauri so it can be tested).
fn run_ssh_worker(
    config: SshConnectionConfig,
    cmd_rx: Receiver<SshWorkerCommand>,
    emit: impl Fn(String),
    set_status: impl Fn(&str, Option<String>),
) {
    {
        let emit_error = |msg: String| {
            // Multi-line messages (e.g. the algorithm diagnosis) need CR+LF in the terminal
            let msg = msg.replace("\r\n", "\n").replace('\n', "\r\n");
            let formatted = tr!("\r\n\x1b[1;31m[RemoteFlow Błąd SSH]\x1b[0m {}\r\n", "\r\n\x1b[1;31m[RemoteFlow SSH error]\x1b[0m {}\r\n", msg);
            emit(formatted);
        };

        let sess = match connect_with_deadline(config) {
            Ok(s) => s,
            Err(e) => {
                emit_error(e.clone());
                set_status("error", Some(e));
                return;
            }
        };

        let fail = |msg: String| {
            emit_error(msg.clone());
            set_status("error", Some(msg));
        };

        // 4. Request PTY & Shell
        let mut channel = match sess.channel_session() {
            Ok(c) => c,
            Err(e) => return fail(tr!("Błąd otwierania kanału SSH: {}", "Error opening the SSH channel: {}", e)),
        };
        if let Err(e) = channel.request_pty("xterm-256color", None, Some((100, 30, 0, 0))) {
            return fail(tr!("Błąd żądania PTY: {}", "PTY request error: {}", e));
        }
        if let Err(e) = channel.shell() {
            return fail(tr!("Błąd uruchamiania powłoki: {}", "Error starting the shell: {}", e));
        }
        set_status("connected", None);

        // Blocking mode with a short timeout: a read waits at most 30 ms for data, a write sends
        // what fits into the channel window and returns how much it sent.
        sess.set_blocking(true);
        sess.set_timeout(30);
        sess.set_keepalive(false, 15);

        // 5. Main bidirectional loop
        let mut last_keepalive = std::time::Instant::now();
        // Output is read in large blocks and a burst is passed on as one message: every message
        // costs an IPC event and a parse in the web view – with 4 KiB reads a 10 MB burst made
        // ~2,500 of them (issue #8)
        let mut buffer = vec![0u8; 64 * 1024];
        const MAX_BATCH: usize = 512 * 1024;
        const BATCH_TIME: std::time::Duration = std::time::Duration::from_millis(12);
        const BATCH_FROM: usize = 512;
        // Terminal behind (flow control): output is not read; resumed by the terminal or after a
        // while at the latest, so a terminal that stopped answering cannot stall the session
        let mut paused_since: Option<std::time::Instant> = None;
        const MAX_PAUSE: std::time::Duration = std::time::Duration::from_secs(10);
        // Bytes of a UTF-8 character split between two reads (e.g. "ż" = 2 bytes)
        let mut utf8_pending: Vec<u8> = Vec::new();
        // Input not yet accepted by the channel (large paste, full window, slow link). Kept
        // until it is sent – previously `write_all` hit the 30 ms timeout and the rest was lost.
        let mut outgoing: std::collections::VecDeque<u8> = std::collections::VecDeque::new();
        const MAX_OUTGOING: usize = 16 * 1024 * 1024;

        let is_timeout = |e: &std::io::Error| matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock);
        let lost_connection = |e: &dyn std::fmt::Display| {
            let err_str = e.to_string();
            if err_str.contains("transport read")
                || err_str.contains("Broken pipe")
                || err_str.contains("Connection reset")
                || err_str.contains("WSAECONNRESET")
            {
                tr!(
                    "Połączenie SSH zostało zakończone przez serwer zdalny lub nastąpiła utrata łączności sieciowej.",
                    "The SSH connection was closed by the remote server or the network connection was lost."
                )
                .to_string()
            } else {
                tr!("Błąd kanału SSH: {}", "SSH channel error: {}", err_str)
            }
        };

        // Returns false when the session must end (Close / UI gone).
        let handle_cmd = |cmd: SshWorkerCommand, outgoing: &mut std::collections::VecDeque<u8>, channel: &mut ssh2::Channel, sess: &ssh2::Session, paused_since: &mut Option<std::time::Instant>| -> bool {
            match cmd {
                SshWorkerCommand::Input(data) => {
                    if outgoing.len() + data.len() <= MAX_OUTGOING {
                        outgoing.extend(data);
                    } else {
                        emit_error(tr!(
                            "Wklejany tekst jest zbyt duży (ponad 16 MB oczekuje na wysłanie) – pominięto.",
                            "The pasted text is too large (over 16 MB waiting to be sent) – skipped."
                        ).to_string());
                    }
                    true
                }
                SshWorkerCommand::Resize(cols, rows) => {
                    let _ = channel.request_pty_size(cols, rows, None, None);
                    true
                }
                SshWorkerCommand::Pause(pause) => {
                    *paused_since = pause.then(std::time::Instant::now);
                    true
                }
                SshWorkerCommand::Cwd(reply) => {
                    // A short extra channel on this connection; the terminal pauses for its
                    // duration (usually well under a second). Longer timeout than the 30 ms reads.
                    sess.set_timeout(8000);
                    let result = crate::session::terminal_cwd::query(sess);
                    sess.set_timeout(30);
                    let _ = reply.send(result);
                    true
                }
                SshWorkerCommand::Close => {
                    let _ = channel.close();
                    false
                }
            }
        };

        loop {
            // Periodic keepalive through NAT / firewalls – not while input is being sent (the data
            // keeps the connection alive anyway and no other packet is squeezed in between)
            if last_keepalive.elapsed() >= std::time::Duration::from_secs(5) && outgoing.is_empty() {
                let _ = sess.keepalive_send();
                last_keepalive = std::time::Instant::now();
            }

            // Commands from the UI (keystrokes, resize, close)
            loop {
                match cmd_rx.try_recv() {
                    Ok(cmd) => {
                        if !handle_cmd(cmd, &mut outgoing, &mut channel, &sess, &mut paused_since) {
                            return;
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        let _ = channel.close();
                        return;
                    }
                }
            }

            // Send pending input – whatever the channel accepts now; the rest stays queued
            if !outgoing.is_empty() {
                let (front, _) = outgoing.as_slices();
                let chunk = &front[..front.len().min(32 * 1024)];
                match channel.write(chunk) {
                    Ok(n) => {
                        outgoing.drain(..n);
                    }
                    Err(ref e) if is_timeout(e) => {}
                    Err(e) => {
                        let msg = lost_connection(&e);
                        emit_error(msg.clone());
                        set_status("error", Some(msg));
                        break;
                    }
                }
            }

            if paused_since.is_some_and(|t| t.elapsed() >= MAX_PAUSE) {
                paused_since = None;
            }
            if paused_since.is_some() {
                // Not reading: wait for input or the terminal's "continue"
                if outgoing.is_empty() {
                    match cmd_rx.recv_timeout(std::time::Duration::from_millis(15)) {
                        Ok(cmd) => {
                            if !handle_cmd(cmd, &mut outgoing, &mut channel, &sess, &mut paused_since) {
                                return;
                            }
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                            let _ = channel.close();
                            return;
                        }
                    }
                }
                continue;
            }

            // Read output from remote SSH channel
            match channel.read(&mut buffer) {
                Ok(0) => {
                    // EOF - remote server closed session
                    emit(tr!("\r\n\x1b[33m[Sesja SSH została zakończona przez serwer zdalny]\x1b[0m\r\n", "\r\n\x1b[33m[The SSH session was closed by the remote server]\x1b[0m\r\n").to_string());
                    set_status("disconnected", Some(tr!("Sesja zakończona przez serwer", "Session closed by the server").to_string()));
                    break;
                }
                Ok(n) => {
                    // Terminal queries (DA, cursor position, colour queries) are answered by xterm.js
                    // itself – answering them here too sent a second, wrong reply that showed up
                    // as stray text (e.g. "1;2c", "24;80R") and reported a dark background in the
                    // light theme.
                    utf8_pending.extend_from_slice(&buffer[..n]);
                    // Bulk output (not the echo of a keystroke): collect what follows for a
                    // moment (BATCH_TIME, well under a screen frame) and pass it on at once. The
                    // remote side writes in small pieces (a pty delivers ~4 KiB at a time), so
                    // only what had already arrived was too little to batch.
                    let mut eof = false;
                    if n >= BATCH_FROM {
                        let started = std::time::Instant::now();
                        while utf8_pending.len() < MAX_BATCH {
                            let left = BATCH_TIME.saturating_sub(started.elapsed());
                            if left.is_zero() {
                                break;
                            }
                            sess.set_timeout((left.as_millis() as u32).max(1));
                            match channel.read(&mut buffer) {
                                Ok(0) => {
                                    eof = channel.eof();
                                    break;
                                }
                                Ok(m) => utf8_pending.extend_from_slice(&buffer[..m]),
                                // Nothing more within the time, or an error the next read reports
                                Err(_) => break,
                            }
                        }
                        sess.set_timeout(30);
                    }
                    let text = take_utf8(&mut utf8_pending);
                    if !text.is_empty() {
                        emit(text);
                    }
                    if eof {
                        emit(tr!("\r\n\x1b[33m[Sesja SSH została zakończona przez serwer zdalny]\x1b[0m\r\n", "\r\n\x1b[33m[The SSH session was closed by the remote server]\x1b[0m\r\n").to_string());
                        set_status("disconnected", Some(tr!("Sesja zakończona przez serwer", "Session closed by the server").to_string()));
                        break;
                    }
                }
                Err(ref e) if is_timeout(e) => {
                    // Nothing from the server: wait briefly for user input (unless input is queued)
                    if outgoing.is_empty() {
                        match cmd_rx.recv_timeout(std::time::Duration::from_millis(15)) {
                            Ok(cmd) => {
                                if !handle_cmd(cmd, &mut outgoing, &mut channel, &sess, &mut paused_since) {
                                    return;
                                }
                            }
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                                let _ = channel.close();
                                return;
                            }
                        }
                    }
                }
                Err(e) => {
                    let msg = lost_connection(&e);
                    emit_error(msg.clone());
                    set_status("error", Some(msg));
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod handshake_timeout_tests {
    use super::*;
    use crate::vault::known_hosts::HostTrust;

    #[test]
    fn selected_auth_method_requires_its_own_material() {
        let mut cfg = SshConnectionConfig {
            auth_type: "key".into(), certificate: None, host: "localhost".into(), port: 22,
            username: "user".into(), password: Some("must not fall back".into()), private_key: None,
            passphrase: None, host_key_verifier: HostKeyVerifier(Arc::new(|_| Ok(HostTrust::Known))), jump: None,
        };
        assert!(validate_auth(&cfg).is_err());
        cfg.private_key = Some("private key".into());
        assert!(validate_auth(&cfg).is_ok());
        cfg.auth_type = "certificate".into();
        assert!(validate_auth(&cfg).is_err());
        cfg.certificate = Some("ssh-ed25519-cert-v01@openssh.com AAAA comment".into());
        assert!(validate_auth(&cfg).is_ok());
        cfg.auth_type = "unknown".into();
        assert!(validate_auth(&cfg).is_err());
    }

    /// A server that accepts TCP but never speaks SSH must not block the thread forever.
    #[test]
    fn silent_server_times_out() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let _keep: Vec<_> = l.incoming().take(1).collect(); // accept and stay silent
            std::thread::sleep(std::time::Duration::from_secs(10));
        });
        let cfg = SshConnectionConfig {
            auth_type: "password".into(),
            certificate: None,
            host: "127.0.0.1".into(),
            port,
            username: "x".into(),
            password: Some("x".into()),
            private_key: None,
            passphrase: None,
            host_key_verifier: HostKeyVerifier(Arc::new(|_| Ok(HostTrust::Known))),
            jump: None,
        };
        let t0 = std::time::Instant::now();
        assert!(ssh_connect_raw(&cfg).is_err());
        assert!(t0.elapsed() < std::time::Duration::from_secs(5), "{:?}", t0.elapsed());
    }

    #[test]
    fn ipv6_loopback_is_resolved() {
        let l = match std::net::TcpListener::bind("[::1]:0") {
            Ok(l) => l,
            Err(_) => return, // no IPv6 on this machine
        };
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let _keep: Vec<_> = l.incoming().take(1).collect();
            std::thread::sleep(std::time::Duration::from_secs(5));
        });
        let cfg = SshConnectionConfig {
            auth_type: "password".into(),
            certificate: None,
            host: "::1".into(),
            port,
            username: "x".into(),
            password: None,
            private_key: None,
            passphrase: None,
            host_key_verifier: HostKeyVerifier(Arc::new(|_| Ok(HostTrust::Known))),
            jump: None,
        };
        // TCP connects (then the silent server makes the handshake fail) – not "cannot connect"
        let err = ssh_connect_raw(&cfg).err().expect("must fail");
        assert!(err.contains("Handshake") || err.contains("handshake"), "{}", err);
    }
}

#[cfg(test)]
mod worker_e2e {
    use super::*;
    use crate::vault::known_hosts::HostTrust;
    use std::sync::Mutex;

    fn cfg(password: &str) -> SshConnectionConfig {
        SshConnectionConfig {
            auth_type: "password".into(),
            certificate: None,
            host: "127.0.0.1".into(),
            port: 2222,
            username: "rftest".into(),
            password: Some(password.into()),
            private_key: None,
            passphrase: None,
            host_key_verifier: HostKeyVerifier(Arc::new(|_| Ok(HostTrust::Known))),
            jump: None,
        }
    }

    /// A server with several host keys keeps being identified by the remembered one: an older
    /// entry without a key type is found among the server's keys and the type is then asked for
    /// first. Needs the local sshd (RSA and Ed25519 host keys) – `cargo test --lib remembered_host_key -- --ignored`.
    #[test]
    #[ignore]
    fn remembered_host_key_type_is_used() {
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let mut c = cfg("Test-Pass-123");
        let s2 = seen.clone();
        c.host_key_verifier = HostKeyVerifier(Arc::new(move |p| {
            s2.lock().unwrap().push(p.to_string());
            Ok(HostTrust::Known)
        }));
        // Fingerprint of the server's RSA key, remembered the old way (no type)
        let rsa = open_session(&c, None, Some("ssh-rsa")).unwrap();
        let (rsa_fp, t) = presented_host_key(&rsa).unwrap();
        assert_eq!(t, Some("ssh-rsa"));
        // Without a remembered key the server presents another key (the scenario being tested)
        let default = open_session(&c, None, None).unwrap();
        assert_ne!(presented_host_key(&default).unwrap().0, rsa_fp);
        let mut hosts = std::collections::BTreeMap::new();
        hosts.insert(crate::vault::known_hosts::host_id("ssh", "127.0.0.1", 2222), rsa_fp.clone());
        crate::vault::known_hosts::remember_verified(&hosts);
        ssh_connect_raw(&c).unwrap();
        assert_eq!(seen.lock().unwrap().last().unwrap(), &format!("ssh-rsa {rsa_fp}"));
        // Typed entry: RSA asked for first, no extra connections needed
        hosts.insert(crate::vault::known_hosts::host_id("ssh", "127.0.0.1", 2222), format!("ssh-rsa {rsa_fp}"));
        crate::vault::known_hosts::remember_verified(&hosts);
        let first = open_session(&c, Some("ssh-rsa"), None).unwrap();
        assert_eq!(presented_host_key(&first).unwrap().0, rsa_fp);
        ssh_connect_raw(&c).unwrap();
        assert_eq!(seen.lock().unwrap().last().unwrap(), &format!("ssh-rsa {rsa_fp}"));
        crate::vault::known_hosts::forget_verified();
    }

    /// Against a server without chacha20 that offers both AES-GCM and AES-CTR, AES-CTR with an
    /// encrypt-then-MAC MAC is chosen (as by ssh(1)). Needs a second local sshd on port 2223 with
    /// `-o Ciphers=aes256-gcm@openssh.com,aes128-gcm@openssh.com,aes128-ctr
    /// -o MACs=hmac-sha2-256,hmac-sha2-256-etm@openssh.com` – `cargo test --lib ctr_before_gcm_against -- --ignored`.
    #[test]
    #[ignore]
    fn ctr_before_gcm_against_a_server_without_chacha20() {
        let mut c = cfg("Test-Pass-123");
        c.port = 2223;
        let sess = open_session(&c, None, None).unwrap();
        assert_eq!(sess.methods(ssh2::MethodType::CryptCs), Some("aes128-ctr"));
        assert_eq!(sess.methods(ssh2::MethodType::CryptSc), Some("aes128-ctr"));
        assert_eq!(sess.methods(ssh2::MethodType::MacCs), Some("hmac-sha2-256-etm@openssh.com"));
        // A modern server keeps chacha20-poly1305
        c.port = 2222;
        let sess = open_session(&c, None, None).unwrap();
        assert_eq!(sess.methods(ssh2::MethodType::CryptCs), Some("chacha20-poly1305@openssh.com"));
    }

    /// A server that allows only publickey,keyboard-interactive (PAM) – the password is given as
    /// the keyboard-interactive answer (#12); a wrong one still fails. Needs a second local sshd
    /// on port 2224 with `-o PasswordAuthentication=no -o KbdInteractiveAuthentication=yes
    /// -o UsePAM=yes` – `cargo test --lib keyboard_interactive_only -- --ignored`.
    #[test]
    #[ignore]
    fn keyboard_interactive_only_server_accepts_the_password() {
        let mut c = cfg("Test-Pass-123");
        c.port = 2224;
        let sess = ssh_connect_raw(&c).unwrap();
        assert!(sess.authenticated());
        let mut c = cfg("wrong-password");
        c.port = 2224;
        assert!(ssh_connect_raw(&c).is_err());
    }

    fn start(password: &str) -> (std::sync::mpsc::Sender<SshWorkerCommand>, Arc<Mutex<String>>, Arc<Mutex<Vec<String>>>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let out = Arc::new(Mutex::new(String::new()));
        let statuses = Arc::new(Mutex::new(Vec::new()));
        let (o, st) = (out.clone(), statuses.clone());
        let c = cfg(password);
        std::thread::spawn(move || {
            run_ssh_worker(c, rx, move |t| o.lock().unwrap().push_str(&t), move |s, _| st.lock().unwrap().push(s.to_string()))
        });
        (tx, out, statuses)
    }

    fn wait_for(cond: impl Fn() -> bool, secs: u64) -> bool {
        let t0 = std::time::Instant::now();
        while t0.elapsed() < std::time::Duration::from_secs(secs) {
            if cond() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        false
    }

    /// A burst of output (~10 MB) arrives completely in far fewer messages than 4 KiB reads made,
    /// and while the terminal asks for a pause nothing more is passed on.
    #[test]
    #[ignore]
    fn output_burst_is_batched_and_flow_control_pauses() {
        let (tx, rx) = std::sync::mpsc::channel();
        let out = Arc::new(Mutex::new(String::new()));
        let messages = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (o, m) = (out.clone(), messages.clone());
        let c = cfg("Test-Pass-123");
        std::thread::spawn(move || {
            run_ssh_worker(c, rx, move |t| {
                m.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                o.lock().unwrap().push_str(&t);
            }, |_, _| {})
        });
        assert!(wait_for(|| out.lock().unwrap().contains('$'), 10), "no prompt");
        let before = messages.load(std::sync::atomic::Ordering::Relaxed);
        tx.send(SshWorkerCommand::Input(b"seq 1 1500000; echo BURST-END\n".to_vec())).unwrap();
        assert!(wait_for(|| out.lock().unwrap().contains("\nBURST-END"), 60), "burst did not finish");
        let burst_messages = messages.load(std::sync::atomic::Ordering::Relaxed) - before;
        let text = out.lock().unwrap().clone();
        assert!(text.contains("\n1500000\r\n") || text.contains("\n1500000\n"), "output incomplete");
        // ~10.9 MB: 4 KiB reads made over 2,600 messages
        assert!(burst_messages < 600, "{burst_messages} messages");

        // Paused: output stays where it is; continued: it arrives
        tx.send(SshWorkerCommand::Pause(true)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let len = out.lock().unwrap().len();
        tx.send(SshWorkerCommand::Input(b"echo PAUSED-MARK\n".to_vec())).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert_eq!(out.lock().unwrap().len(), len, "output passed on while paused");
        tx.send(SshWorkerCommand::Pause(false)).unwrap();
        // The echoed command and its output
        let resumed = wait_for(|| out.lock().unwrap().matches("PAUSED-MARK").count() >= 2, 10);
        let o = out.lock().unwrap();
        assert!(resumed, "{:?}", &o[o.len().saturating_sub(300)..]);
        let _ = tx.send(SshWorkerCommand::Close);
    }

    /// A 3 MB paste arrives completely (previously `write_all` with the 30 ms timeout dropped the
    /// rest), and the state is reported only after login.
    #[test]
    #[ignore]
    fn large_paste_is_not_lost_and_status_is_reported() {
        let target = "/tmp/rf-paste-test.txt";
        let _ = std::fs::remove_file(target);
        let (tx, out, statuses) = start("Test-Pass-123");
        assert!(wait_for(|| statuses.lock().unwrap().contains(&"connected".to_string()), 15));
        // The reader starts late, so the channel window fills up and writes have to wait.
        // Raw mode: no line editing (and no terminal bell flood when the input queue is full).
        tx.send(SshWorkerCommand::Input(
            format!("stty raw -echo; sleep 1; head -c 3000000 > {}; stty sane; echo DONE-$((40+2))\n", target).into_bytes(),
        ))
        .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        let line = format!("{}\n", "x".repeat(99));
        let paste = line.repeat(30_000); // 3 000 000 bytes
        tx.send(SshWorkerCommand::Input(paste.into_bytes())).unwrap();
        assert!(wait_for(|| out.lock().unwrap().contains("DONE-42"), 90), "paste did not finish");
        assert_eq!(std::fs::metadata(target).unwrap().len(), 3_000_000);
        tx.send(SshWorkerCommand::Close).unwrap();
        let _ = std::fs::remove_file(target);
        assert_eq!(statuses.lock().unwrap().first().map(String::as_str), Some("connected"));
    }

    /// "Directory from the terminal": the deepest shell of THIS connection is found, also in a
    /// nested shell and while a program runs in the foreground; nothing is typed into the terminal.
    #[test]
    #[ignore]
    fn terminal_cwd_follows_cd_and_nested_shells() {
        let (tx, out, statuses) = start("Test-Pass-123");
        assert!(wait_for(|| statuses.lock().unwrap().contains(&"connected".to_string()), 15));
        let cwd = |tx: &std::sync::mpsc::Sender<SshWorkerCommand>| {
            let (rtx, rrx) = std::sync::mpsc::channel();
            tx.send(SshWorkerCommand::Cwd(rtx)).unwrap();
            rrx.recv_timeout(std::time::Duration::from_secs(15)).unwrap()
        };
        tx.send(SshWorkerCommand::Input(b"cd /usr/share; echo STEP-$((1+1))\n".to_vec())).unwrap();
        assert!(wait_for(|| out.lock().unwrap().contains("STEP-2"), 10));
        let before = out.lock().unwrap().len();
        assert_eq!(cwd(&tx).unwrap().path, "/usr/share");
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(out.lock().unwrap().len(), before, "nothing appears in the terminal");
        // nested shell with its own directory, and a foreground program in it
        tx.send(SshWorkerCommand::Input(b"bash --norc\n".to_vec())).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        tx.send(SshWorkerCommand::Input(b"cd /etc; echo STEP-$((2+1)); sleep 30\n".to_vec())).unwrap();
        assert!(wait_for(|| out.lock().unwrap().contains("STEP-3"), 10));
        assert_eq!(cwd(&tx).unwrap().path, "/etc");
        // a second connection in another directory does not mix in
        let (tx2, out2, st2) = start("Test-Pass-123");
        assert!(wait_for(|| st2.lock().unwrap().contains(&"connected".to_string()), 15));
        tx2.send(SshWorkerCommand::Input(b"cd /var; echo STEP-$((3+1))\n".to_vec())).unwrap();
        assert!(wait_for(|| out2.lock().unwrap().contains("STEP-4"), 10));
        assert_eq!(cwd(&tx2).unwrap().path, "/var");
        assert_eq!(cwd(&tx).unwrap().path, "/etc");
        tx.send(SshWorkerCommand::Close).unwrap();
        tx2.send(SshWorkerCommand::Close).unwrap();
    }

    #[test]
    #[ignore]
    fn wrong_password_reports_error() {
        let (_tx, _out, statuses) = start("wrong-password");
        assert!(wait_for(|| statuses.lock().unwrap().contains(&"error".to_string()), 30));
        assert!(!statuses.lock().unwrap().contains(&"connected".to_string()));
    }
}

#[cfg(test)]
mod utf8_tests {
    use super::*;

    #[test]
    fn split_characters_are_joined() {
        let bytes = "zażółć".as_bytes();
        let mut pending = Vec::new();
        let mut out = String::new();
        for chunk in bytes.chunks(1) {
            pending.extend_from_slice(chunk);
            out.push_str(&take_utf8(&mut pending));
        }
        assert_eq!(out, "zażółć");
        assert!(pending.is_empty());
    }

    #[test]
    fn invalid_bytes_do_not_block_output() {
        let mut pending = vec![b'a', 0xff, b'b', 0xC5];
        let out = take_utf8(&mut pending);
        assert_eq!(out, "a\u{fffd}b");
        assert_eq!(pending, vec![0xC5]);
        pending.push(0xBC);
        assert_eq!(take_utf8(&mut pending), "ż");
    }
}

#[cfg(test)]
mod key_file_tests {
    use super::*;

    #[test]
    fn temp_key_file_is_wiped_and_swept() {
        let tmp = TempKeyFile::create(b"-----BEGIN KEY-----secret").unwrap();
        let path = tmp.path().to_path_buf();
        assert!(path.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        drop(tmp);
        assert!(!path.exists());

        // A file left behind by a crash is removed at the next start
        let stale = key_tmp_dir().join("rf_ssh_stale-test.tmp");
        std::fs::write(&stale, b"secret").unwrap();
        sweep_stale_key_files();
        assert!(!stale.exists());
    }
}

/// Needs a local sshd on 127.0.0.1:2222 with user `rftest` whose authorized_keys contains
/// /tmp/k/id_rsa.pub (PEM, no passphrase) and /tmp/k/id_ed.pub (OpenSSH, passphrase `kp-123`).
#[cfg(test)]
mod key_auth_e2e {
    use super::*;

    fn cfg(key: String, passphrase: Option<&str>) -> SshConnectionConfig {
        SshConnectionConfig {
            auth_type: "key".into(),
            certificate: None,
            host: "127.0.0.1".into(),
            port: 2222,
            username: "rftest".into(),
            password: None,
            private_key: Some(key),
            passphrase: passphrase.map(|s| s.to_string()),
            host_key_verifier: HostKeyVerifier(Arc::new(|_| Ok(HostTrust::Known))),
            jump: None,
        }
    }

    #[test]
    #[ignore]
    fn key_from_memory_and_from_path() {
        let pem = std::fs::read_to_string("/tmp/k/id_rsa").unwrap();
        assert!(ssh_connect_raw(&cfg(pem, None)).unwrap().authenticated());
        assert!(ssh_connect_raw(&cfg("/tmp/k/id_rsa".into(), None)).unwrap().authenticated());
        let ed = std::fs::read_to_string("/tmp/k/id_ed").unwrap();
        assert!(ssh_connect_raw(&cfg(ed, Some("kp-123"))).unwrap().authenticated());
        assert!(ssh_connect_raw(&cfg("/tmp/k/id_ed".into(), Some("kp-123"))).unwrap().authenticated());
        assert!(ssh_connect_raw(&cfg("/tmp/k/id_ed".into(), Some("wrong"))).is_err());
    }
}

/// Needs a local sshd on 127.0.0.1:2222 with user `rftest` whose authorized_keys contains the
/// public keys from /tmp/keytest (generated with the passphrase `Klucz-123`).
#[cfg(test)]
mod passphrase_key_tests {
    use super::*;
    use crate::vault::known_hosts::HostTrust;

    #[test]
    #[ignore]
    fn passphrase_protected_keys_from_memory() {
        for name in ["ed", "rsa_openssh", "rsa_pem", "ecdsa", "ec384", "rsa_pkcs8"] {
            let key = std::fs::read_to_string(format!("/tmp/keytest/{name}")).unwrap();
            for (label, pass) in [("good", "Klucz-123"), ("bad", "wrong")] {
                let cfg = SshConnectionConfig {
                    auth_type: "key".into(), certificate: None, host: "127.0.0.1".into(), port: 2222,
                    username: "rftest".into(), password: None, private_key: Some(key.clone()),
                    passphrase: Some(pass.into()), host_key_verifier: HostKeyVerifier(Arc::new(|_| Ok(HostTrust::Known))), jump: None,
                };
                let t0 = std::time::Instant::now();
                let r = ssh_connect_raw(&cfg);
                eprintln!("{name} {label}: {:?} in {:?}", r.as_ref().map(|_| "OK").map_err(|e| e.clone()), t0.elapsed());
                assert_eq!(r.is_ok(), label == "good", "{name} {label}");
            }
        }
    }

    /// Certificate login with a passphrase-protected OpenSSH-format Ed25519 key (signing callback
    /// with the certificate blob). Needs sshd on 127.0.0.1:2223 with `TrustedUserCAKeys` and
    /// /tmp/certtest/user (passphrase `Klucz-123`) + user-cert.pub signed by that CA.
    #[test]
    #[ignore]
    fn certificate_with_passphrase_protected_openssh_key() {
        let cfg = SshConnectionConfig {
            auth_type: "certificate".into(),
            certificate: Some(std::fs::read_to_string("/tmp/certtest/user-cert.pub").unwrap()),
            host: "127.0.0.1".into(), port: 2223, username: "rftest".into(), password: None,
            private_key: Some(std::fs::read_to_string("/tmp/certtest/user").unwrap()),
            passphrase: Some("Klucz-123".into()), host_key_verifier: HostKeyVerifier(Arc::new(|_| Ok(HostTrust::Known))), jump: None,
        };
        assert!(ssh_connect_raw(&cfg).unwrap().authenticated());
    }
}

#[cfg(test)]
mod agent_sk_tests {
    /// Agent login with a FIDO2 key (`sk-ssh-ed25519`): run with an agent holding only such a
    /// key (`SSH_AUTH_SOCK`) and sshd on 127.0.0.1:2222 – `cargo test --lib agent_sk -- --ignored`.
    #[test]
    #[ignore]
    fn agent_sk_login() {
        use crate::session::ssh::{HostKeyVerifier, SshConnectionConfig};
        use crate::vault::known_hosts::HostTrust;
        let cfg = SshConnectionConfig {
            auth_type: "agent".into(), certificate: None, host: "127.0.0.1".into(), port: 2222, username: "rftest".into(),
            password: None, private_key: None, passphrase: None,
            host_key_verifier: HostKeyVerifier(std::sync::Arc::new(|_| Ok(HostTrust::Known))), jump: None,
        };
        let sess = crate::session::ssh::ssh_connect_raw(&cfg).unwrap();
        assert!(sess.authenticated());
    }
}

#[cfg(test)]
mod method_preference_tests {
    use super::{method_preference, CIPHER_ORDER, MAC_ORDER};

    fn v(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn ctr_before_gcm_and_nothing_is_dropped() {
        // libssh2 1.11's own order
        let supported = v(&["chacha20-poly1305@openssh.com", "aes256-gcm@openssh.com", "aes128-gcm@openssh.com", "aes256-ctr", "aes192-ctr", "aes128-ctr", "aes256-cbc", "3des-cbc"]);
        assert_eq!(
            method_preference(&supported, CIPHER_ORDER),
            "chacha20-poly1305@openssh.com,aes128-ctr,aes192-ctr,aes256-ctr,aes128-gcm@openssh.com,aes256-gcm@openssh.com,aes256-cbc,3des-cbc"
        );
    }

    #[test]
    fn etm_macs_first() {
        let supported = v(&["hmac-sha2-256", "hmac-sha2-256-etm@openssh.com", "hmac-sha2-512", "hmac-sha2-512-etm@openssh.com", "hmac-sha1", "hmac-sha1-etm@openssh.com", "hmac-sha1-96"]);
        assert_eq!(
            method_preference(&supported, MAC_ORDER),
            "hmac-sha2-256-etm@openssh.com,hmac-sha2-512-etm@openssh.com,hmac-sha1-etm@openssh.com,hmac-sha2-256,hmac-sha2-512,hmac-sha1,hmac-sha1-96"
        );
    }

    /// The build's real lists: every name it has is still offered.
    #[test]
    fn build_lists_keep_every_method() {
        let sess = ssh2::Session::new().unwrap();
        for (t, order) in [(ssh2::MethodType::CryptCs, CIPHER_ORDER), (ssh2::MethodType::MacCs, MAC_ORDER)] {
            let supported: Vec<String> = sess.supported_algs(t).unwrap().into_iter().map(str::to_string).collect();
            let pref = method_preference(&supported, order);
            let mut a: Vec<&str> = pref.split(',').collect();
            let mut b: Vec<&str> = supported.iter().map(String::as_str).collect();
            a.sort();
            b.sort();
            assert_eq!(a, b);
            sess.method_pref(t, &pref).unwrap();
        }
    }
}

#[cfg(test)]
mod host_key_preference_tests {
    #[test]
    fn remembered_key_type_goes_first() {
        let supported: Vec<String> = ["ssh-ed25519", "ecdsa-sha2-nistp256", "rsa-sha2-512", "rsa-sha2-256", "ssh-rsa"].iter().map(|s| s.to_string()).collect();
        assert_eq!(super::host_key_preference(&supported, "ssh-rsa"), "rsa-sha2-512,rsa-sha2-256,ssh-rsa,ssh-ed25519,ecdsa-sha2-nistp256");
        assert_eq!(super::host_key_preference(&supported, "ecdsa-sha2-nistp256"), "ecdsa-sha2-nistp256,ssh-ed25519,rsa-sha2-512,rsa-sha2-256,ssh-rsa");
        // Not supported by this build: the order stays as it is
        assert_eq!(super::host_key_preference(&supported, "ecdsa-sha2-nistp521"), supported.join(","));
    }
}
