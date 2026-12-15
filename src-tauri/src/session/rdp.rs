use crate::vault::models::RdpSettings;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc::Receiver;
use tauri::{AppHandle, Emitter};

pub struct RdpConnectionConfig {
    pub connection_id: String,
    pub certificate_fingerprint: Option<String>,
    pub title: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: Option<String>,
    pub domain: Option<String>,
    pub rdp_settings: Option<RdpSettings>,
    /// Linux/X11: draw the session inside this native window of RemoteFlow (FreeRDP
    /// `/parent-window`) instead of a separate window.
    pub embed: Option<EmbedTarget>,
    /// Jump host (SSH): the client connects to a local port that leads through it.
    pub jump: Option<Box<crate::session::ssh::JumpHost>>,
    /// Remote Desktop Gateway the session goes through (None = direct)
    pub gateway: Option<RdpGatewayConfig>,
}

/// RD Gateway of a session. `username` None = the gateway gets the RDP credentials.
#[derive(Clone)]
pub struct RdpGatewayConfig {
    /// host or host:port
    pub host: String,
    pub username: Option<String>,
    pub domain: Option<String>,
    pub password: Option<String>,
}

impl Drop for RdpGatewayConfig {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        if let Some(p) = &mut self.password {
            p.zeroize();
        }
    }
}

/// The password is wiped from memory when the config is dropped.
impl Drop for RdpConnectionConfig {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        if let Some(p) = &mut self.password {
            p.zeroize();
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EmbedTarget {
    /// X11 window id of the container window
    pub parent_xid: u64,
    /// initial size in device pixels
    pub width: u32,
    pub height: u32,
}

/// Splits the RDP login into the account name and the domain the way Windows does.
///
/// Accepted forms (the domain field of the connection is optional):
/// - `jan` + domain `CORP`            → `jan` / `CORP`
/// - `CORP\jan` (domain field ignored) → `jan` / `CORP`
/// - `jan@corp.local` (UPN)            → `jan@corp.local` / no domain (the UPN already identifies the domain)
/// - `.\jan` or domain `.`             → `jan` / no domain (local account of the target machine)
///
/// IronRDP (sspi) rejects a user name containing `\` or `@` when a separate domain is also given
/// ("invalid username"), so the two must never be sent together.
pub fn normalize_rdp_identity(username: &str, domain: Option<&str>) -> (String, Option<String>) {
    let user = username.trim();
    let mut dom = domain.map(str::trim).filter(|d| !d.is_empty()).map(str::to_string);

    let (user, from_user) = match user.split_once('\\') {
        Some((d, u)) => (u.trim().to_string(), Some(d.trim().to_string())),
        None => (user.to_string(), None),
    };
    if let Some(d) = from_user {
        // The domain typed together with the user name wins over the separate field
        dom = Some(d).filter(|d| !d.is_empty());
    } else if user.contains('@') {
        // User principal name – it already carries the domain
        dom = None;
    }
    // "." means the local machine: no domain for NTLM/CredSSP
    if dom.as_deref() == Some(".") {
        dom = None;
    }
    // A domain may be entered as NetBIOS (CORP) or DNS name (corp.local); both are accepted by Windows.
    // Characters that can never appear in it are dropped instead of failing the whole login.
    let dom = dom.map(|d| d.replace(['\\', '@'], "")).filter(|d| !d.is_empty());
    (user, dom)
}

/// Login shown to the user / passed to clients that expect a single string (`DOMAIN\user` or UPN).
pub fn display_rdp_login(username: &str, domain: Option<&str>) -> String {
    match domain {
        Some(d) if !d.is_empty() => format!("{}\\{}", d, username),
        _ => username.to_string(),
    }
}

/// RD Gateway address as typed ("gw.example.com", "gw.example.com:8443", "10.0.0.5",
/// "[2001:db8::1]:443") in the form the clients take. Anything else is refused: the value goes
/// into an .rdp file and a FreeRDP option list, where line breaks, commas or quotes would change
/// other settings.
pub fn gateway_address(raw: &str) -> Result<String, String> {
    let invalid = || tr!(
        "Nieprawidłowy adres bramy RD „{}” – podaj nazwę hosta lub adres IP, opcjonalnie z portem (np. brama.firma.pl:443).",
        "Invalid RD Gateway address “{}” – give a host name or IP address, optionally with a port (e.g. gateway.example.com:443).",
        raw
    );
    let s = raw.trim();
    let (host, port) = if let Some(rest) = s.strip_prefix('[') {
        let (h, after) = rest.split_once(']').ok_or_else(invalid)?;
        let port = match after {
            "" => None,
            p => Some(p.strip_prefix(':').ok_or_else(invalid)?),
        };
        (h, port)
    } else if s.matches(':').count() > 1 {
        (s, None) // bare IPv6 address
    } else {
        match s.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (s, None),
        }
    };
    let host_ok = !host.is_empty()
        && host.len() <= 253
        && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
        && !host.starts_with(['-', '.']);
    if !host_ok {
        return Err(invalid());
    }
    let port = match port {
        Some(p) => Some(p.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(invalid)?),
        None => None,
    };
    Ok(match port {
        Some(p) => crate::session::host_port(host, p),
        None if host.contains(':') => format!("[{}]", host),
        None => host.to_string(),
    })
}

/// A value inside FreeRDP 3's comma-separated `/gateway:` options: quoted, with `\` and `"`
/// escaped, so commas or quotes in it stay part of the value.
fn freerdp_option_value(key: &str, value: &str) -> String {
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{}:{}\"", key, escaped)
}

/// Major version of a FreeRDP client (from the name of FreeRDP 3 binaries, otherwise `--version`).
fn freerdp_major(binary: &str) -> u32 {
    if binary.contains("freerdp3") {
        return 3;
    }
    Command::new(binary)
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| {
            let text = String::from_utf8_lossy(&o.stdout).to_string();
            let v = text.split("version ").nth(1)?.trim().chars().next()?;
            v.to_digit(10)
        })
        .unwrap_or(2)
}

/// The connection's fixed resolution ("Fixed resolution" in its RDP settings), None for Auto.
pub(crate) fn fixed_rdp_size(settings: Option<&RdpSettings>) -> Option<(u32, u32)> {
    let s = settings?;
    (s.auto_resolution == Some(false) && (200..=8192).contains(&s.width) && (200..=8192).contains(&s.height)).then_some((s.width, s.height))
}

/// Minimal .rdp file for mstsc: address + pre-filled user name (no password).
fn write_mstsc_rdp_file(session_id: &str, host: &str, port: u16, login: &str, clipboard: bool, gateway: Option<&RdpGatewayConfig>, fixed_size: Option<(u32, u32)>) -> std::io::Result<std::path::PathBuf> {
    let dir = std::env::temp_dir().join("RemoteFlow").join("mstsc");
    std::fs::create_dir_all(&dir)?;
    let safe_id: String = session_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let path = dir.join(format!("{}.rdp", safe_id));
    let clean = |v: &str| v.replace(['\r', '\n'], "");
    let mut content = format!("full address:s:{}\r\n", crate::session::host_port(&clean(host), port));
    if !login.is_empty() {
        content.push_str(&format!("username:s:{}\r\n", clean(login)));
    }
    content.push_str("prompt for credentials:i:1\r\n");
    // Clipboard as in the connection's RDP settings; local drives are never shared with the server
    content.push_str(&format!("redirectclipboard:i:{}\r\n", u8::from(clipboard)));
    content.push_str("redirectdrives:i:0\r\ndrivestoredirect:s:\r\n");
    // "Fixed resolution" in the connection: a window of that desktop size (otherwise mstsc's own)
    if let Some((w, h)) = fixed_size {
        content.push_str(&format!("screen mode id:i:1\r\ndesktopwidth:i:{w}\r\ndesktopheight:i:{h}\r\nsmart sizing:i:1\r\n"));
    }
    if let Some(gw) = gateway {
        // Always through the gateway; mstsc asks for the gateway credentials itself (method
        // chosen there), or reuses the RDP ones when the connection says so
        content.push_str(&format!("gatewayhostname:s:{}\r\n", clean(&gw.host)));
        content.push_str("gatewayusagemethod:i:1\r\ngatewayprofileusagemethod:i:1\r\ngatewaycredentialssource:i:4\r\n");
        content.push_str(&format!("promptcredentialonce:i:{}\r\n", u8::from(gw.username.is_none())));
    }
    std::fs::write(&path, content)?;
    Ok(path)
}

pub fn spawn_rdp_session(
    session_id: String,
    config: RdpConnectionConfig,
    kill_rx: Receiver<()>,
    app: AppHandle,
) {
    std::thread::spawn(move || {
        let sid = session_id.clone();
        let emit_log = |msg: String| {
            let _ = app.emit(&format!("rdp-data-{}", sid), msg);
        };

        emit_log(tr!(
            "▶ Inicjalizacja połączenia RDP do {}:{} (użytkownik: {})...", "▶ Starting the RDP connection to {}:{} (user: {})...",
            config.host, config.port, config.username
        ));

        // Locate available RDP binary on the system
        let binary_candidates = if config.embed.is_some() {
            // Only the X11 client can draw into another (X11) window
            vec!["xfreerdp3", "xfreerdp"]
        } else if cfg!(target_os = "windows") {
            vec!["mstsc.exe", "mstsc"]
        } else if cfg!(target_os = "macos") {
            vec!["xfreerdp3", "xfreerdp", "open"]
        } else {
            // Linux: prioritize modern FreeRDP 3 then FreeRDP 2
            vec!["xfreerdp3", "wlfreerdp3", "sdl-freerdp3", "xfreerdp", "wlfreerdp", "remmina"]
        };

        let mut found_binary: Option<String> = None;
        if cfg!(target_os = "windows") {
            let system_mstsc = std::path::Path::new(r"C:\Windows\System32\mstsc.exe");
            if system_mstsc.exists() {
                found_binary = Some(system_mstsc.to_string_lossy().to_string());
            } else {
                for bin in &binary_candidates {
                    if let Ok(output) = crate::session::winproc_where(bin) {
                        if output.status.success() {
                            found_binary = Some(bin.to_string());
                            break;
                        }
                    }
                }
            }
        } else {
            for bin in &binary_candidates {
                if let Ok(output) = Command::new("which").arg(bin).output() {
                    if output.status.success() {
                        found_binary = Some(bin.to_string());
                        break;
                    }
                }
            }
        }

        let binary = match found_binary {
            Some(b) => b,
            None => {
                emit_log(tr!("❌ Błąd: Nie znaleziono zainstalowanego klienta RDP (FreeRDP) w systemie.", "❌ Error: no installed RDP client (FreeRDP) was found.").to_string());
                emit_log(tr!("ℹ️ Wskazówka: Zainstaluj pakiet poleceniem:", "ℹ️ Tip: install the package with:").to_string());
                emit_log("   Arch/CachyOS: sudo pacman -S freerdp".to_string());
                emit_log(tr!("   Debian/Ubuntu: sudo apt install freerdp3-x11 (lub freerdp2-x11)", "   Debian/Ubuntu: sudo apt install freerdp3-x11 (or freerdp2-x11)").to_string());
                emit_log("   Fedora: sudo dnf install freerdp".to_string());
                let _ = app.emit(&format!("rdp-status-{}", sid), "error");
                return;
            }
        };

        emit_log(tr!("✓ Wykryto klienta RDP: {}", "✓ RDP client found: {}", binary));

        // Through a jump host: a local port (kept open for the life of this thread) leads there
        let mut _jump_forward = None;
        // Through an RD Gateway the gateway reaches the server; a jump host is not used then
        let gateway = match config.gateway.clone().map(|mut g| gateway_address(&g.host).map(|h| { g.host = h; g })).transpose() {
            Ok(g) => g,
            Err(e) => {
                emit_log(format!("❌ {}", e));
                let _ = app.emit(&format!("rdp-status-{}", sid), "error");
                return;
            }
        };
        if let Some(gw) = &gateway {
            emit_log(tr!("🛡 Przez bramę RD Gateway {}", "🛡 Through the RD Gateway {}", gw.host));
            if config.jump.is_some() {
                emit_log(tr!(
                    "ℹ️ Serwer pośredniczący SSH nie jest używany – połączenie idzie przez bramę RD.",
                    "ℹ️ The SSH jump host is not used – the connection goes through the RD Gateway."
                ).to_string());
            }
        }
        let jump_used = if gateway.is_some() { None } else { config.jump.as_ref() };
        let (dial_host, dial_port) = match jump_used {
            Some(jump) => {
                let log_app = app.clone();
                let log_event = format!("rdp-data-{}", sid);
                let report: std::sync::Arc<dyn Fn(String) + Send + Sync> = std::sync::Arc::new(move |m: String| {
                    let _ = log_app.emit(&log_event, format!("❌ {}", m));
                });
                match crate::session::jump::forward((**jump).clone(), config.host.clone(), config.port, report) {
                    Ok(f) => {
                        emit_log(tr!(
                            "↪ Przez serwer pośredniczący „{}” (lokalny port {})",
                            "↪ Through the jump host “{}” (local port {})",
                            jump.name, f.port
                        ));
                        let port = f.port;
                        _jump_forward = Some(f);
                        ("127.0.0.1".to_string(), port)
                    }
                    Err(e) => {
                        emit_log(format!("❌ {}", e));
                        let _ = app.emit(&format!("rdp-status-{}", sid), "error");
                        return;
                    }
                }
            }
            None => (config.host.clone(), config.port),
        };

        let mut cmd = Command::new(&binary);
        // FreeRDP drawing inside the RemoteFlow window cannot outlive it: if RemoteFlow ends
        // without closing the tab (crash, kill), the kernel ends FreeRDP too. The spawning thread
        // waits for the process for its whole life, so the signal is tied to the right thread.
        #[cfg(target_os = "linux")]
        if config.embed.is_some() {
            use std::os::unix::process::CommandExt;
            // SAFETY: prctl is async-signal-safe; nothing else runs between fork and exec.
            unsafe {
                cmd.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                    Ok(())
                });
            }
        }

        let (rdp_user, rdp_domain) = normalize_rdp_identity(&config.username, config.domain.as_deref());
        // Lines for FreeRDP's /from-stdin prompts: the RDP password, then the gateway password
        let mut stdin_lines: Option<Vec<zeroize::Zeroizing<String>>> = None;

        if binary.contains("freerdp") {
            cmd.arg(format!("/v:{}", crate::session::host_port(&dial_host, dial_port)));
            if !rdp_user.is_empty() {
                cmd.arg(format!("/u:{}", rdp_user));
            }
            // The password is never put on the command line (visible to every user via `ps`,
            // /proc/<pid>/cmdline). FreeRDP 2 and 3 read it from stdin with /from-stdin:force
            // ("Password:" prompt before connecting); it is written to the pipe after spawn.
            let mut lines = vec![zeroize::Zeroizing::new(config.password.clone().unwrap_or_default())];
            cmd.arg("/from-stdin:force");
            if let Some(dom) = &rdp_domain {
                cmd.arg(format!("/d:{}", dom));
            }
            if let Some(gw) = &gateway {
                // Own gateway credentials: user/domain as options, the password as the second
                // stdin line (FreeRDP asks for it when it reaches the gateway). Without them
                // FreeRDP uses the RDP credentials for the gateway.
                let own = gw.username.as_deref().map(|u| normalize_rdp_identity(u, gw.domain.as_deref()));
                if own.is_some() {
                    match gw.password.as_deref().filter(|p| !p.is_empty()) {
                        Some(p) => lines.push(zeroize::Zeroizing::new(p.to_string())),
                        None => {
                            emit_log(tr!(
                                "❌ Brama RD ma osobne poświadczenia, ale nie zapisano jej hasła – uzupełnij je w ustawieniach RDP połączenia.",
                                "❌ The RD Gateway has its own credentials, but no gateway password is saved – add it in the connection's RDP settings."
                            ).to_string());
                            let _ = app.emit(&format!("rdp-status-{}", sid), "error");
                            return;
                        }
                    }
                }
                if freerdp_major(&binary) >= 3 {
                    let mut opts = vec![format!("g:{}", gw.host)];
                    if let Some((user, dom)) = &own {
                        opts.push(freerdp_option_value("u", user));
                        if let Some(d) = dom {
                            opts.push(freerdp_option_value("d", d));
                        }
                    }
                    opts.push("type:auto".into());
                    cmd.arg(format!("/gateway:{}", opts.join(",")));
                } else {
                    cmd.arg(format!("/g:{}", gw.host));
                    cmd.arg("/gt:auto");
                    if let Some((user, dom)) = &own {
                        cmd.arg(format!("/gu:{}", user));
                        if let Some(d) = dom {
                            cmd.arg(format!("/gd:{}", d));
                        }
                    }
                }
            }
            stdin_lines = Some(lines);
            // Fixed resolution in the window: the desktop has the connection's size and FreeRDP
            // scales it to its window (smart sizing; rdp_embed keeps that window as large as the
            // tab area). Otherwise the desktop follows the area (dynamic resolution).
            // In a separate window the same applies: a tiling window manager (Hyprland, Sway, i3…)
            // stretches the new window over the whole monitor at once, and with dynamic resolution
            // the desktop would follow it (e.g. 4K instead of the chosen 1920x1080, issue #11).
            // wlfreerdp gets no size switches (as before).
            let fixed = fixed_rdp_size(config.rdp_settings.as_ref());
            let window_fixed = if config.embed.is_none() && !binary.contains("wlfreerdp") { fixed } else { None };
            let embed_fixed = config.embed.as_ref().and(fixed);
            if let Some(embed) = &config.embed {
                cmd.arg(format!("/parent-window:{}", embed.parent_xid));
                match embed_fixed {
                    Some((w, h)) => {
                        cmd.arg(format!("/size:{}x{}", w, h));
                        cmd.arg(format!("/smart-sizing:{}x{}", embed.width.max(320), embed.height.max(240)));
                    }
                    None => {
                        cmd.arg(format!("/size:{}x{}", embed.width.max(320), embed.height.max(240)));
                    }
                }
            } else {
                cmd.arg(format!("/t:RemoteFlow - {} ({}:{})", config.title, config.host, config.port));
            }
            // Trust-on-first-use instead of blindly accepting any certificate (MITM protection).
            // The server identity lives in the vault (shared with the embedded client): on the
            // first connection the certificate is read here and remembered, so FreeRDP is pinned
            // to it from the start instead of keeping its own, separate TOFU store.
            // Through a gateway FreeRDP checks two certificates (the gateway's and the server's);
            // a pin applies to both, so it would always fail – FreeRDP's own TOFU store is used.
            let mut pinned = if gateway.is_some() { None } else { config.certificate_fingerprint.clone() };
            if pinned.is_none() && gateway.is_none() {
                let jump = config.jump.as_deref().cloned();
                match tauri::async_runtime::block_on(crate::session::rdp_proxy::probe_certificate(&config.host, config.port, jump)) {
                    Ok(fingerprint) => {
                        let verifier = crate::session::make_host_verifier(&app, "rdp", config.host.clone(), config.port);
                        match (verifier.0)(&fingerprint) {
                            Ok(_) => {
                                emit_log(tr!(
                                    "🔐 Zapamiętano certyfikat serwera RDP (pierwsze połączenie): {}",
                                    "🔐 RDP server certificate remembered (first connection): {}",
                                    fingerprint
                                ));
                                pinned = Some(fingerprint);
                            }
                            Err(e) => {
                                emit_log(e);
                                let _ = app.emit(&format!("rdp-status-{}", sid), "error");
                                return;
                            }
                        }
                    }
                    // Unreachable server etc. – FreeRDP reports the problem itself
                    Err(e) => emit_log(tr!(
                        "⚠️ Nie udało się wcześniej odczytać certyfikatu serwera ({}). FreeRDP sprawdzi go samodzielnie (TOFU).",
                        "⚠️ Could not read the server certificate in advance ({}). FreeRDP will check it itself (TOFU).",
                        e
                    )),
                }
            }
            match pinned.as_deref().map(freerdp_certificate_arg).transpose() {
                Ok(Some(arg)) => { cmd.arg(arg); }
                Ok(None) => { cmd.arg("/cert:tofu"); }
                Err(e) => {
                    emit_log(e);
                    let _ = app.emit(&format!("rdp-status-{}", sid), "error");
                    return;
                }
            }
            // "Clipboard" in the connection's RDP settings (default on)
            let clipboard = config.rdp_settings.as_ref().is_none_or(|s| s.clipboard);
            if !clipboard {
                cmd.arg("-clipboard");
            } else if binary.contains("freerdp3") {
                cmd.arg("/clipboard:direction-to:all,files-to:all");
            } else {
                cmd.arg("+clipboard");
            }
            if embed_fixed.is_none() && window_fixed.is_none() {
                cmd.arg("+dynamic-resolution");
            }
            // Graphics pipeline (RemoteFX progressive / H.264 when the server and the FreeRDP build
            // support it) and automatic bandwidth detection – much faster than the legacy bitmap
            // updates, especially when large parts of the screen change.
            cmd.arg("/gfx");
            cmd.arg("/network:auto");

            // Only the dedicated exchange folder is shared with the remote session (visible in Windows
            // Explorer as "RemoteFlow on <hostname>" / \\tsclient\RemoteFlow). The home folder is NOT
            // shared – the server would get read/write access to all personal files (SSH keys, the vault…).
            match crate::session::shared_exchange_dir() {
                Ok(shared_dir) => {
                    cmd.arg(format!("/drive:RemoteFlow,{}", shared_dir.to_string_lossy()));
                }
                Err(e) => eprintln!("[RemoteFlow RDP] Folder wymiany niedostępny: {}", e),
            }

            if let Some(settings) = &config.rdp_settings {
                if settings.sound {
                    cmd.arg("/sound:sys:pulse");
                }
                if config.embed.is_none() && settings.width > 0 && settings.height > 0 && !binary.contains("wlfreerdp") {
                    cmd.arg(format!("/size:{}x{}", settings.width, settings.height));
                    if window_fixed.is_some() {
                        // The desktop keeps the chosen size and is scaled to the window
                        cmd.arg("/smart-sizing");
                    }
                }
            }
        } else if binary.contains("mstsc") {
            // mstsc has no command line switch for the user name: a temporary .rdp file pre-fills
            // DOMAIN\user in the login prompt (the password is never written to disk).
            let clipboard = config.rdp_settings.as_ref().is_none_or(|s| s.clipboard);
            match write_mstsc_rdp_file(&sid, &dial_host, dial_port, &display_rdp_login(&rdp_user, rdp_domain.as_deref()), clipboard, gateway.as_ref(), fixed_rdp_size(config.rdp_settings.as_ref())) {
                Ok(path) => {
                    cmd.arg(&path);
                    let cleanup = path.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_secs(30));
                        let _ = std::fs::remove_file(cleanup);
                    });
                }
                Err(e) => {
                    emit_log(tr!("⚠️ Nie udało się przygotować pliku .rdp ({}), użytkownik nie zostanie podpowiedziany.", "⚠️ Could not prepare the .rdp file ({}), the user name will not be pre-filled.", e));
                    cmd.arg(format!("/v:{}", crate::session::host_port(&dial_host, dial_port)));
                }
            }
        }

        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());
        cmd.stdin(if stdin_lines.is_some() { Stdio::piped() } else { Stdio::null() });

        let mut child = match cmd.spawn() {
            Ok(c) => {
                if config.embed.is_some() {
                    crate::session::rdp_embed::register_process(&sid, c.id());
                }
                emit_log(tr!("⚡ Uruchomiono natywne okno sesji RDP (PID: {}).", "⚡ Native RDP session window started (PID: {}).", c.id()));
                let _ = app.emit(&format!("rdp-status-{}", sid), "connected");
                c
            }
            Err(e) => {
                emit_log(tr!("❌ Błąd uruchamiania procesu RDP: {}", "❌ Error starting the RDP process: {}", e));
                let _ = app.emit(&format!("rdp-status-{}", sid), "error");
                return;
            }
        };

        // Hand the password(s) to FreeRDP through the pipe, then close it (EOF on any further prompt)
        if let (Some(lines), Some(mut stdin)) = (stdin_lines.take(), child.stdin.take()) {
            std::thread::spawn(move || {
                use std::io::Write;
                let mut data = zeroize::Zeroizing::new(Vec::new());
                for line in &lines {
                    data.extend_from_slice(line.as_bytes());
                    data.push(b'\n');
                }
                let _ = stdin.write_all(&data);
                let _ = stdin.flush();
            });
        }

        // Pipe stdout to frontend
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let sid_stdout = sid.clone();
        let app_stdout = app.clone();

        if let Some(out) = stdout {
            std::thread::spawn(move || {
                let reader = BufReader::new(out);
                for line in reader.lines().flatten() {
                    let _ = app_stdout.emit(&format!("rdp-data-{}", sid_stdout), line);
                }
            });
        }

        // Pipe stderr to frontend
        let sid_stderr = sid.clone();
        let app_stderr = app.clone();
        let certificate_event = RdpCertificateError {
            session_id: sid.clone(), connection_id: config.connection_id.clone(),
            embedded: config.embed.is_some(),
        };
        let through_gateway = gateway.is_some();
        if let Some(err) = stderr {
            std::thread::spawn(move || {
                let reader = BufReader::new(err);
                // Through a gateway the certificate is FreeRDP's own business (its TOFU store, two
                // certificates) – the dialog for the server's pinned certificate does not apply
                let mut reported = through_gateway;
                for line in reader.lines().flatten() {
                    if !reported && is_certificate_error(&line) {
                        reported = true;
                        let _ = app_stderr.emit("rdp-certificate-error", certificate_event.clone());
                        let _ = app_stderr.emit(&format!("rdp-status-{}", sid_stderr), "error");
                    }
                    let _ = app_stderr.emit(&format!("rdp-data-{}", sid_stderr), line);
                }
            });
        }

        // Wait loop: either child process exits or user closes tab (kill_rx)
        loop {
            // Check if user closed tab in RemoteFlow
            if let Ok(()) = kill_rx.try_recv() {
                emit_log(tr!("⏹ Zamykanie procesu RDP na żądanie użytkownika...", "⏹ Closing the RDP process at the user's request...").to_string());
                let _ = child.kill();
                let _ = child.wait();
                return;
            }

            // Check if RDP process exited on its own
            match child.try_wait() {
                Ok(Some(status)) => {
                    emit_log(tr!("ℹ️ Okno sesji RDP zostało zamknięte (kod: {}).", "ℹ️ The RDP session window was closed (code: {}).", status));
                    let normal = if binary.contains("freerdp") {
                        freerdp_ended_normally(status.code())
                    } else {
                        status.success()
                    };
                    let _ = app.emit(&format!("rdp-status-{}", sid), if normal { "disconnected" } else { "error" });
                    return;
                }
                Ok(None) => {
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
                Err(e) => {
                    emit_log(tr!("⚠️ Błąd monitorowania procesu RDP: {}", "⚠️ Error monitoring the RDP process: {}", e));
                    return;
                }
            }
        }
    });
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct RdpCertificateError {
    session_id: String,
    connection_id: String,
    embedded: bool,
}

/// FreeRDP exit codes of a session that simply ended (xfreerdp `XF_EXIT_*`): 0 success,
/// 1 disconnect, 2 logoff, 3 idle timeout, 4 logon timeout, 5 connection replaced by another
/// session, 11/12 disconnect / logoff by the user. Everything else (e.g. 131 connection failed,
/// 132 authentication failure, 143 TLS / certificate failure, a signal) is an error.
fn freerdp_ended_normally(code: Option<i32>) -> bool {
    matches!(code, Some(0..=5) | Some(11) | Some(12))
}

fn is_certificate_error(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains("certificate not trusted") || lower.contains("tls_print_certificate_error")
        || lower.contains("remote host identification has changed") || lower.contains("certificate for") && lower.contains("has changed")
}

fn freerdp_certificate_arg(fingerprint: &str) -> Result<String, String> {
    use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};
    let digest = fingerprint.strip_prefix("SHA256:").and_then(|s| STANDARD_NO_PAD.decode(s).ok())
        .filter(|d| d.len() == 32).ok_or_else(|| tr!("Nieprawidłowy odcisk SHA-256 certyfikatu RDP zapisany w sejfie", "Invalid RDP certificate SHA-256 fingerprint stored in the vault").to_string())?;
    // FreeRDP 2 requires colon-separated bytes; FreeRDP 3 accepts both forms.
    let hex = digest.iter().map(|b| format!("{:02x}", b)).collect::<Vec<_>>().join(":");
    // A fingerprint allow-list alone still falls back to CA validation / the shared cache on
    // mismatch. Use a fresh verification name so that only the explicitly pinned certificate
    // can pass; no previously cached identity or valid certificate for the real host can win.
    let name = format!("rf-{}.{}.invalid", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    Ok(format!("/cert:deny,name:{},fingerprint:sha256:{}", name, hex))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gateway_addresses() {
        assert_eq!(gateway_address(" gw.example.com ").unwrap(), "gw.example.com");
        assert_eq!(gateway_address("gw.example.com:8443").unwrap(), "gw.example.com:8443");
        assert_eq!(gateway_address("10.0.0.5:443").unwrap(), "10.0.0.5:443");
        assert_eq!(gateway_address("[2001:db8::1]:443").unwrap(), "[2001:db8::1]:443");
        assert_eq!(gateway_address("2001:db8::1").unwrap(), "[2001:db8::1]");
        for bad in ["", "gw example", "gw,u:x", "gw\r\nfull address:s:evil", "gw:0", "gw:99999", "gw:abc", "\"gw\"", "https://gw", "-gw"] {
            assert!(gateway_address(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn mstsc_file_goes_through_the_gateway() {
        let gw = RdpGatewayConfig { host: "gw.example.com:443".into(), username: None, domain: None, password: None };
        let path = write_mstsc_rdp_file("t-gw-same", "srv.local", 3389, "DOM\\jan", true, Some(&gw), None).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(text.contains("full address:s:srv.local:3389\r\n"));
        assert!(text.contains("gatewayhostname:s:gw.example.com:443\r\n"));
        assert!(text.contains("gatewayusagemethod:i:1\r\n"));
        assert!(text.contains("promptcredentialonce:i:1\r\n"));
        let mut own = gw.clone();
        own.username = Some("gwuser".into());
        let path = write_mstsc_rdp_file("t-gw-own", "srv.local", 3389, "", true, Some(&own), Some((1920, 1080))).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(text.contains("promptcredentialonce:i:0\r\n"));
        assert!(text.contains("desktopwidth:i:1920\r\ndesktopheight:i:1080\r\n"));
        let path = write_mstsc_rdp_file("t-gw-none", "srv.local", 3389, "", true, None, None).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(!text.contains("gateway"));
    }

    #[test]
    fn gateway_option_values_are_quoted() {
        assert_eq!(freerdp_option_value("u", "jan"), "\"u:jan\"");
        assert_eq!(freerdp_option_value("u", r#"a,b"c\d"#), r#""u:a,b\"c\\d""#);
    }

    #[test]
    fn freerdp_logoff_is_not_an_error() {
        for code in [0, 1, 2, 3, 4, 5, 11, 12] {
            assert!(freerdp_ended_normally(Some(code)), "{code}");
        }
        for code in [6, 7, 131, 132, 143] {
            assert!(!freerdp_ended_normally(Some(code)), "{code}");
        }
        assert!(!freerdp_ended_normally(None), "killed by a signal");
    }

    #[test]
    fn certificate_errors_are_distinguished_from_other_tls_errors() {
        assert!(is_certificate_error("[ERROR][com.freerdp.crypto] - [tls_print_certificate_error]: The fingerprint for the host key sent by the remote host is ca:23"));
        assert!(is_certificate_error("certificate not trusted, aborting."));
        assert!(!is_certificate_error("ERRCONNECT_TLS_CONNECT_FAILED"));
    }

    #[test]
    fn explicit_freerdp_pin_is_validated_and_does_not_disable_verification() {
        let fingerprint = crate::vault::cipher::sha256_fingerprint(b"certificate");
        let arg = freerdp_certificate_arg(&fingerprint).unwrap();
        assert!(arg.starts_with("/cert:deny,name:rf-"));
        assert!(arg.contains(".invalid,fingerprint:sha256:"));
        assert_ne!(arg, freerdp_certificate_arg(&fingerprint).unwrap(), "each launch isolates cache and name validation");
        let hex = arg.split_once("fingerprint:sha256:").unwrap().1;
        assert_eq!(hex.split(':').count(), 32);
        assert!(hex.split(':').all(|byte| byte.len() == 2 && byte.chars().all(|c| c.is_ascii_hexdigit())));
        assert!(freerdp_certificate_arg("SHA256:AAAA").is_err());
        assert!(freerdp_certificate_arg("ignore").is_err());
    }

    fn n(u: &str, d: Option<&str>) -> (String, Option<String>) {
        normalize_rdp_identity(u, d)
    }

    #[test]
    fn domain_field_only() {
        assert_eq!(n("jan", Some("CORP")), ("jan".into(), Some("CORP".into())));
        assert_eq!(n(" jan ", Some(" corp.local ")), ("jan".into(), Some("corp.local".into())));
        assert_eq!(n("jan", Some("")), ("jan".into(), None));
        assert_eq!(n("jan", None), ("jan".into(), None));
    }

    #[test]
    fn down_level_name_in_username() {
        assert_eq!(n("CORP\\jan", None), ("jan".into(), Some("CORP".into())));
        // Same domain in both places (typical mRemoteNG import) – no duplicate, no error
        assert_eq!(n("CORP\\jan", Some("CORP")), ("jan".into(), Some("CORP".into())));
        // The user name prefix wins over a different domain field
        assert_eq!(n("OTHER\\jan", Some("CORP")), ("jan".into(), Some("OTHER".into())));
    }

    #[test]
    fn upn_and_local_accounts() {
        assert_eq!(n("jan@corp.local", Some("CORP")), ("jan@corp.local".into(), None));
        assert_eq!(n(".\\administrator", Some("CORP")), ("administrator".into(), None));
        assert_eq!(n("administrator", Some(".")), ("administrator".into(), None));
        assert_eq!(n("\\jan", Some("CORP")), ("jan".into(), None));
    }

    #[test]
    fn display_login() {
        assert_eq!(display_rdp_login("jan", Some("CORP")), "CORP\\jan");
        assert_eq!(display_rdp_login("jan@corp.local", None), "jan@corp.local");
    }
}
