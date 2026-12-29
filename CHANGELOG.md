# Changelog – RemoteFlow

🇵🇱 [Wersja polska](CHANGELOG.pl.md)

Version number: `MAJOR.MINOR.PATCH`. Every change bumps at least the PATCH number.
The version is kept in three files that must match (checked by the `version_tests` test in `src-tauri/src/lib.rs`):
`package.json` (shown in the app), `src-tauri/tauri.conf.json` (installer) and `src-tauri/Cargo.toml`.

Each release has a section for the same version (`## X.Y.Z – …`) in this file and in `CHANGELOG.pl.md`; both go into the
release notes, and the in-app update notice shows the one in the interface language.

## 1.27.3 – AES round keys wiped after use

### Security
- **AES round keys and the GHASH key are wiped after use** ([#15](https://github.com/jacek-nikiel/RemoteFlow/issues/15) – thanks for the follow-up): the `zeroize` features of the `aes` and `aes-gcm` crates are switched on, so the expanded key of every cipher used for the vault is cleared when it is dropped. On x86 with AES-NI the first two round keys are the master key itself, so these short-lived copies no longer stay behind in freed memory. No new dependency.

## 1.27.2 – master key kept out of swap

### Security
- **The unlocked master key no longer ends up in swap / the page file** ([#15](https://github.com/jacek-nikiel/RemoteFlow/issues/15) – thanks for the report): while the vault is unlocked the key is held in a memory page of its own that the system is asked to keep in RAM (`mlock` on Linux, `VirtualLock` on Windows); on Linux that page is also left out of core dumps. The page is wiped before it is released (lock, lock to PIN, exit). Previously the key could be paged out to the disk, and wiping it in memory did not remove that copy – relevant mainly on an unencrypted disk with auto-lock turned off. When the system refuses the lock (memory lock limit) the vault works as before. Hibernation (the whole RAM written to disk) is not covered – full-disk encryption remains the recommendation.

## 1.27.1 – right-click option in SSH terminal settings, clearer "no SSH greeting" error

### Changed
- **SSH terminal: the "Right mouse button in the SSH terminal" option moved to Settings → SSH terminal** (it was under Colour theme, where it was hard to find – [#13](https://github.com/jacek-nikiel/RemoteFlow/issues/13)).

### Fixed
- **SSH: a clear message when the server sends no SSH greeting** ("Failed getting banner", e.g. a VPN adapter, firewall or proxy takes the connection, or the port is not SSH – [#12](https://github.com/jacek-nikiel/RemoteFlow/issues/12)): the error now says that the TCP connection was opened but closed without an SSH greeting, and what to check.

## 1.27.0 – right-click copy/paste in the SSH terminal, keyboard-interactive login

### Added
- **SSH terminal: right mouse button copies or pastes** (optional, Settings → Colour theme → "Right mouse button in the SSH terminal", [#13](https://github.com/jacek-nikiel/RemoteFlow/issues/13)): like PuTTY and mintty, a right click copies the selection, or pastes the clipboard when nothing is selected; Ctrl or Alt + right click opens the menu. When a program reads the mouse itself (mc, vim, tmux), the click goes to it – with Shift it copies or pastes. The context menu stays the default.

### Fixed
- **SSH: password login to servers that allow only keyboard-interactive** (e.g. old OpenSSH with PAM offering `publickey,keyboard-interactive`, [#12](https://github.com/jacek-nikiel/RemoteFlow/issues/12)): when the server does not offer the "password" method or rejects the password there, the saved password is given as the answer to the server's password prompt. It is sent only once and only to a single hidden question – never as the answer to another question such as a one-time code.

## 1.26.2 – fixed RDP resolution in a separate FreeRDP window

### Fixed
- **RDP: a fixed resolution changed to the monitor resolution in a separate FreeRDP window** (Linux, e.g. Hyprland, Sway, i3 – [#11](https://github.com/jacek-nikiel/RemoteFlow/issues/11)): the separate FreeRDP window (opened from the session toolbar, and connections through an RD Gateway) always used dynamic resolution, so as soon as a tiling window manager stretched the window over the whole screen, the remote desktop followed it (e.g. 4K instead of 1920 × 1080). With a fixed resolution the desktop now keeps the chosen size and FreeRDP scales it to the window (smart sizing).

## 1.26.1 – SSH to old servers that advertise AES-GCM without supporting it

### Fixed
- **SSH: "Session(-8)" with old servers that advertise AES-GCM without supporting it** (e.g. OpenSSH 6.2 on FreeBSD 9.2 with OpenSSL 0.9.8, [#12](https://github.com/jacek-nikiel/RemoteFlow/issues/12) – thanks for the detailed analysis): the SSH library preferred AES-GCM over AES-CTR, and such a server ends the connection when AES-GCM is chosen. Ciphers and MACs are now offered in OpenSSH's own order – chacha20-poly1305, AES-CTR, AES-GCM; encrypt-then-MAC MACs first. No algorithm was removed; modern servers keep chacha20-poly1305. The error now also explains that the server aborted the key exchange.

## 1.26.0 – fixed resolution for RDP connections

### Added
- **Fixed resolution for RDP connections** (RDP settings of a connection: "Fit to window (Auto)" or "Fixed resolution"): with a fixed resolution the embedded client starts with the width × height of the connection and scales the picture to the window (also sizes that are not in the toolbar list); FreeRDP inside the app window (Linux) does the same (smart sizing, following the window size); `mstsc` opens a window of that size. Previously the embedded client always started in Auto, so e.g. on a 4K screen the desktop had the full screen resolution although 1920 × 1080 was set. Connections saved before keep Auto.

## 1.25.0 – RD Gateway (Remote Desktop Gateway) for RDP connections

### Added
- **RD Gateway (Remote Desktop Gateway) for RDP connections** (RDP settings of a connection): gateway address separate from the server, the RDP credentials reused or separate gateway credentials (user, domain, password stored encrypted in the vault, exported and re-encrypted like other secrets). With the gateway switched off the connection goes directly. Gateway sessions open in the system client – Windows: `mstsc` (it asks for the gateway credentials itself), Linux: FreeRDP 2 / 3 in its own window or inside the app window; the passwords go to FreeRDP through a pipe, never on the command line. The embedded client has no gateway support. A jump host is not used together with a gateway.

## 1.24.2 – no grey screen after connecting to RDP

### Fixed
- **Embedded RDP client: the local clipboard was sent before the server's clipboard channel was ready.** Since 1.23.0 text or files copied before connecting went to the session 400 ms after connecting – usually before Windows started the clipboard channel (it starts with the user's session, often seconds later). This is the likely cause of a grey screen after connecting that needed a reconnect. The clipboard now goes to the session only after the server reports the channel ready.
- Files copied before connecting are offered again after a reconnect (they were taken as already sent).

## 1.24.1 – lower CPU use during large SSH output, Ctrl+C works at once during a flood

### Fixed
- **CPU peaks during large SSH output bursts ([#8](https://github.com/jacek-nikiel/RemoteFlow/issues/8)):** output was read in 4 KiB pieces and every piece went to the terminal as a separate message (about 2,500 for 10 MB). It is now read in 64 KiB blocks and a burst is collected for a moment (12 ms) and passed on together – in a test 10.9 MB arrived in 39 messages instead of over 2,600. Typing echo is passed on immediately as before.
- **Flood of output with Ctrl+C:** the terminal now tells the program when it is behind; reading pauses (the server waits) until it catches up. Output no longer piles up in memory and the effect of Ctrl+C appears right away.

## 1.24.0 – closing several connections from the open connections list, lower CPU use

### Added
- **Close all in the open connections list:** at the bottom of the list (while searching it closes the connections found).

### Changed
- **Closing from the open connections list:** the confirmation appears in the list itself (in the row, **Enter** confirms, **Esc** withdraws) instead of a separate dialog that closed the list – several connections can be closed one after another.

### Fixed
- **CPU use with the window idle (Linux, [#7](https://github.com/jacek-nikiel/RemoteFlow/issues/7)):** the session counter in the header had an endless pulsing animation that kept WebKitGTK repainting. The dot is now static, still coloured by state; a tab with a connection error no longer bounces endlessly either.
- **CPU use while an SSH terminal scrolls fast ([#8](https://github.com/jacek-nikiel/RemoteFlow/issues/8)):** visible terminals are drawn with WebGL (GPU) instead of HTML elements. Hidden terminals release WebGL; without WebGL, or if it fails repeatedly, the previous renderer is used.

## 1.23.1 – no false MITM warnings after 1.23.0, vaults from other versions open

### Fixed
- **"The vault file was modified outside the application" after opening a different version:** a vault saved by a newer version (e.g. with the classic RDP graphics option from 1.23.0) was rejected by an older one, because fields it did not know were left out of the integrity check. The check now also covers the text as read, so vaults from newer versions open (from this version on). Fields unknown to this version are dropped when it saves.
- **"Accept changes" for a vault modified outside the application** did nothing in the current vault format: the vault now opens if its encrypted part still decrypts with the Master Password; as before, the PIN, automatic lock and trusted hosts are reset.
- **False "POSSIBLE MITM ATTACK" warning after 1.23.0 on Windows:** servers have several host keys (RSA, ECDSA, Ed25519). With OpenSSL the server offered a different one (e.g. Ed25519 instead of RSA, the only type the previous Windows build had) than the one remembered. A trusted host now keeps the key type ("ssh-rsa SHA256:…") and the server is asked for that type first. For older entries without the type, the program finds the remembered key among the server's other keys and completes the entry. A connection is refused as before only if none of the server's keys matches.
- The host-key and certificate mismatch warning is also shown in English.

## 1.23.0 – SSH from Windows to OpenSSH 10 servers (Ubuntu 26.04), copied files no longer delay RDP connections, classic RDP graphics

### Added
- **Classic graphics for the embedded RDP client** (RDP settings of a connection): bitmap updates instead of the graphics pipeline (GFX) – for servers where no picture appears or the first logon hangs. The statistics panel shows which one a session uses.

### Fixed
- **SSH on Windows to servers with only modern key exchange** (OpenSSH 10, e.g. Ubuntu 26.04): "Unable to exchange encryption keys". The Windows build now uses OpenSSL in the SSH library instead of Windows CNG, adding curve25519, ECDH (nistp256/384/521) and Ed25519 host keys. Building on Windows now needs Strawberry Perl.
- **Copied files no longer delay an RDP connection:** files copied on the computer go to the embedded RDP client's clipboard only after the session connects, in the background (progress in the toolbar for larger sets); a newer copy or a disconnect cancels the preparation. They are no longer also copied to the RemoteFlow_Shared folder.

## 1.22.0 – close connections from the open connections list, search in trusted hosts

### Added
- **Closing a connection from the open connections list:** **×** next to each session (or **Delete** on a selected row); the list stays open to close more (unless the close confirmation opens).
- **Search in Settings → Trusted hosts:** by host, port, SSH / RDP or a part of the fingerprint.

## 1.21.0 – security fixes, more reliable FIDO2 keys (PIN protocol 2, queued logins), quick connections saved with their password, import and export fixes

### Changed
- **CI:** a light workflow (translations, TypeScript build, Rust tests) runs on every push to `main` and on pull requests – also on Dependabot's.
- **Release workflow:** GitHub Actions updated (checkout 7, setup-node 7, github-script 9, tauri-action 1). The update file `latest.json` keeps plain download links – tauri-action 1 would write GitHub API links, which count against a per-IP limit of 60 requests an hour (a problem for many users behind one office address).

### Fixed
- **Security review fixes:**
  - Windows: `webauthn.dll` (FIDO2 keys) is loaded only from System32 – a planted DLL next to a portable copy (Downloads, USB stick) can no longer be loaded; the API is loaded once; empty results are checked.
  - The security key PIN window closes and the waiting connection is cancelled when the vault locks; it never shows above the lock screen. The PIN hash is wiped from memory.
  - The local port for FreeRDP / mstsc through a jump host accepts at most 2 connections at a time and stops after 3 failed jump host logins in a row (no open relay for other local programs, no account lockout on the bastion).
  - Sending a folder (SFTP, RDP files) skips RemoteFlow's own data inside it (vault, backups), and a downloaded folder can no longer write into it.
  - Every lock forgets scanned import passwords; a full lock also the quick connections; an import forgets its scan. Resolved credentials are wiped from memory.
  - *Open folder* refuses network (UNC) paths and works only while the vault is unlocked.
  - Release workflow: read-only permissions by default, write access only for the jobs that build the release.
- **Security keys (FIDO2) more reliable:**
  - The login time limit pauses while RemoteFlow waits for the touch or the PIN (and grows with every jump host) – typing a PIN no longer ends the connection. An abandoned login closes its PIN window and never logs in later.
  - Several tabs logging in with one key at the same time are queued (no "channel busy", no overlapping Windows Security windows). PIN requests are queued too, and the window names the key.
  - The SFTP window and RDP through a jump host show *Touch your security key* as a notice (they have no terminal).
  - CTAP 2.1: PIN protocol 2 and PIN tokens with permissions; when the fingerprint fails or is blocked, the PIN is asked instead; with several keys plugged in, a key that cannot answer silently no longer wins over the one that holds the credential.
  - USB reading: a signal (e.g. a FreeRDP window closing) no longer breaks the wait for the touch; damaged or endless messages end with an error. Windows: a missing key is reported as such.
- **Connection window:** Esc closes it; marked as a dialog for screen readers; a credential profile with the SSH agent is labelled *SSH agent*; switching an existing connection to a private key opens the file choice.
- **Shortcuts** Ctrl+L / Ctrl+B / Ctrl+R / F5 no longer act inside text fields, the file editor or dialogs (the Ctrl+Shift variants work everywhere).
- **Quick connection saved in the vault** keeps its password (when none was typed) and its open tabs now belong to the saved connection; the SFTP folder pin is disabled for quick connections.
- **Export of chosen folders** brings the jump hosts of the exported connections along (with their folders).
- **Import from OpenSSH:** a multi-hop ProxyJump through a named Host keeps the whole route (a copy of that host goes through the previous hop); `CertificateFile` is imported (certificate login); encrypted key files ask for their passphrase when connecting. A jump host with an encrypted key and no saved passphrase gets a clear message also when the key comes from a credential profile.
- **Tests** no longer touch the real temporary key folder.
- **Drop-down lists on Linux** (e.g. the RDP resolution list) look the same as on Windows – WebKitGTK drew them as grey GTK buttons with their own arrow.

## 1.20.0 – FIDO2 security keys without the agent (Windows WebAuthn, Linux USB with PIN), translated starter folders, review fixes

### Added
- **FIDO2 / U2F security keys without the agent:** a key file made with `ssh-keygen -t ed25519-sk` (or `ecdsa-sk`) works directly with *Private key* login – the security key signs. On Windows through the system WebAuthn API (the Windows Security window asks for the PIN and the touch, no administrator rights needed); on Linux over USB (CTAP2, older U2F-only keys too) – the terminal asks you to touch the key and RemoteFlow asks for the PIN when the key requires verification (`-O verify-required` or a key that always asks). With several keys plugged in, the one that holds the SSH key is used.

### Changed
- **Release workflow:** GitHub Actions pinned to commit SHAs; Dependabot proposes their updates.
- **Connection window** split into one component per tab (no visible change).

### Fixed
- **Starter folders in English** (issue #5): the three folders of a new vault (*Production (Linux/SSH)*, *Windows servers (RDP)*, *Tunnels & bastion*) are created and shown in the interface language – also in existing vaults, as long as they keep their original names.
- **Jump host that asks for its password or key passphrase when connecting** – a clear message says to save it in the jump host's settings (before: a general login error).
- **Jump host field**: opening the list again after a search highlights the current choice; an SSH error shown from the status message is not repeated after a language switch.
- **Import from `~/.ssh/config`**: a file that includes itself through a wildcard (`Include *`) and host patterns with many `*` can no longer make the scan hang.

## 1.19.0 – jump host for SSH and RDP, PuTTY .ppk keys, import from OpenSSH/PuTTY/WinSCP, FIDO2 keys via the SSH agent

### Added
- **Jump host (ProxyJump, like `ssh -J`):** an SSH connection can go through another saved SSH connection (bastion), which logs in with its own credentials. Chains (A through B through C) work; a loop or a non-SSH jump host is refused when saving. The form shows the route (this computer → bastion → target). Terminal, SFTP and tunnels all go through the jump host. Deleting a connection that others use as a jump host makes them connect directly (the confirmation says which).
- **RDP through a jump host (SSH tunnel):** the same field in RDP connections. The embedded client connects through the bastion's channel directly (no open local port); FreeRDP and mstsc get a local port on 127.0.0.1 that leads through the bastion. The server certificate stays bound to the real server address.
- **FIDO2 / U2F security keys (YubiKey, `sk-ssh-ed25519`, `sk-ecdsa-sha2-nistp256`) through the SSH agent:** with *SSH agent* login, keys held by the OpenSSH agent (Windows 10/11 or Linux) work; the terminal asks you to touch the key. libssh2 dropped part of the security-key signature (flags and counter), so the server refused the login – these keys are now signed through the agent directly.
- **PuTTY keys (.ppk) work directly:** formats 2 and 3, RSA, Ed25519 and ECDSA, also encrypted (the key passphrase is used). The key is converted to OpenSSH in memory at each connection – the file stays as it is. **Save as OpenSSH…** in the key fields writes a converted copy (with the same passphrase).
- **Import from OpenSSH, PuTTY and WinSCP** (Import / Export → OpenSSH / PuTTY / WinSCP): `~/.ssh/config` (Host, HostName, User, Port, IdentityFile, ProxyJump / `ProxyCommand ssh -W`, Local/Remote/DynamicForward, Include, wildcard defaults), PuTTY sessions (Windows registry, `~/.putty/sessions` or a .reg file; keys and tunnels) and WinSCP sites (registry, WinSCP.ini or a .reg file; folders, saved passwords, the SSH tunnel as a jump host). A preview list with check boxes; entries already in the vault are marked and not chosen; target folder or a new one. Passwords read from WinSCP never pass through the user interface – they are encrypted with the vault key.
- **Searching the jump host list**: the jump host field has a search box (name, address, user, folder, tags) and keyboard navigation – handy with many servers.

### Fixed
- **An SSH error that came at once** (e.g. a refused connection) is shown in the terminal again – before, the tab only turned red.
- **Copying a password from the connection tree** now works like copying it from a tab: a message confirms it, the password is removed from the clipboard after 30 seconds and (Windows) it is kept out of the clipboard history. Copying the login also shows a confirmation.

## 1.18.0 – command palette and Quick Connect, SFTP rename/move/permissions, restore previous sessions

### Added
- **Command palette (Ctrl+K, in a session Ctrl+Shift+K)** – also the **Search** button in the header. Fuzzy search over saved connections by name, host, user, tags and folder (e.g. "prod db", "wp1"); Enter connects or switches to the open tab, Shift+Enter opens another tab. Only connections are listed, so the list stays short.
- **Quick Connect:** type `ssh root@10.0.0.15:2222`, `ssh -p 2222 deploy@web1`, `rdp admin@srv01` or `user@host` in the palette and connect without saving the connection. Password or SSH agent; the password is kept only in memory until the tab is closed or the vault is locked with the Master Password. Host keys and RDP certificates are checked as usual. The tab menu has **Save the connection in the vault…** (opens the connection form pre-filled).
- **SFTP: rename (F2)** in place in both panes, **Move to…** (folder dialog, or drag items onto a folder in the same pane) and **Permissions…** on the server (rwx checkboxes, octal value, SUID/SGID/sticky, optionally recursive for files and folders, files only or folders only; symbolic links are skipped). Nothing is ever overwritten. The row tooltip on the server shows the permissions.
- **Restore previous sessions** (Settings → Confirmations, off by default): after unlocking, the tabs, the layout and the panes of the last run are opened again. The list is kept in the encrypted vault and updated while you work, so it also survives a crash or a shutdown; quick connections are not kept.

### Fixed
- **Folders:** a folder can no longer be placed inside its own subfolder (this used to hang the sidebar). Existing cycles are repaired when the vault opens. Deleting a folder moves its subfolders one level up instead of hiding them.
- **Shortcuts in sessions:** Ctrl+L, Ctrl+B, Ctrl+R and F5 now reach the RDP session (Ctrl+L used to lock RemoteFlow). New **Ctrl+Shift+L** (lock) and **Ctrl+Shift+B** (sidebar) work everywhere, also inside a session.
- **Credentials:** the form has the same key options as the connection form: key file path, ask for the passphrase at connect, SSH certificate (file or text) and SSH agent. Editing a credential no longer clears fields that were not shown.
- **PIN:** 4–12 digits everywhere; the dots follow the typed digits; an empty PIN is refused with a message.
- **Lock with FreeRDP:** embedded FreeRDP windows are hidden as soon as the vault locks (also on Windows lock / sleep), so nothing shows over the lock screen.
- **RDP folder browser:** "up" and "Send this folder" work on Windows paths too.
- **Tabs opened quickly one after another** (e.g. restored) could land in the wrong pane of a split layout.

### Changed
- **Dropping files works on Windows:** drag files or folders onto the SSH terminal or the RDP picture (native drops). In the terminal they go to the shell's current folder with the same transfer as the SFTP window (progress on the Files button, Stop in the window). Ctrl+V of copied files in the terminal does the same.
- **Nothing is skipped:** folders like `.git`, `node_modules` or `target` are sent too – for example to a build server.
- **Faster and lighter RDP file staging:** files are copied by path and sent as raw bytes, without Base64. Limits: 5000 files, 1 GB per file; you get a message about skipped files.

## 1.17.0 – SSH tunnels list, background SFTP transfers, sharp RDP Auto picture, security hardening
- **Embedded RDP client updated** to IronRDP 0.8 / iron-remote-desktop 0.12.
- **RDP picture in 32-bit color.** The embedded client now asks for the color depth of the connection settings (32-bit); IronRDP's own default was 16-bit, which spoiled anti-aliased text (ClearType) on colored backgrounds. The RDP statistics panel shows the graphics mode and color depth.
- **Fix: broken letters in the RDP "Auto" mode** (single rows or columns of pixels missing, e.g. "Ten" shown as "Ien"; Full HD at 100% was fine). The 1:1 picture was centred in the viewer at half pixels (the area is a pixel or two larger than the desktop) and moved back onto whole pixels with a transform, which made the browser resample it. It is now placed with margins exactly on screen pixels, without a transform. Also: the desktop size is rounded down, a desktop at most 2 screen pixels larger than the area is shown 1:1 instead of slightly scaled down (blurred), the placement is checked again every second, and the statistics panel shows a 1:1 picture that is not aligned to screen pixels.
- **SFTP transfer visible with the window closed.** A transfer keeps running when the SFTP window is closed; the **Files (SFTP)** button of the terminal now shows it: amber with a spinner and the amount transferred so far (the tooltip has the current file and the number of files done; a click opens the window with the progress and the Stop button). When the transfer ends with the window closed, the button stays green (done) or red (error or cancelled, with the summary in the tooltip) until the window is opened – for 30 seconds or 2 minutes after an error.
- **SSH tunnels list.** The **Tunnels (N)** button of an SSH tab now opens a compact list of the tab's tunnels right under the button, like "Open connections" (before, it only had a tooltip). Each tunnel shows where it listens and where it leads, whether it works – active, an error with the reason (e.g. a busy local port, a remote port the server refused) or a remote tunnel waiting for the server connection – and how many connections go through it now. The address of a local or SOCKS5 tunnel can be copied, and a local tunnel opened in the browser. The list also shows whether the SSH connection that carries the tunnels is up.
- **RDP statistics: picture row.** The RDP statistics panel shows the size of the remote desktop, the size and scaling requested from the server, the viewer area in screen pixels and whether the picture is shown 1:1 or scaled – to find the cause of a blurry picture.
- Translations: the send button of the key sequence menu read "Upload" in English (now "Send keys"); "Ready:" next to a file prepared for Windows, "Loading…" in the folder browser of the RDP files window and the list of active tunnels in the SSH terminal were in Polish in the English interface.
- **Export and .rdp file: "Save as" dialog.** The vault export (`.rfvault` / `.json`) and the `.rdp` file of an RDP session are saved where you choose in the system "Save as" dialog, and the message shows the full path. Before, they went silently to the downloads folder (also a plain export with passwords in clear text). On Unix the file is owner-only; the program's own data cannot be overwritten this way. Linux without zenity/kdialog: saved in the downloads folder (or the home folder) under a free name.
- **Connection editor: numbers limited to their range.** A port (also of SSH tunnels) cannot be typed above 65535, the RDP width/height above 8192; an empty or too small value is reported when saving instead of an error about "u16". Before, e.g. port 5559595959 failed with a technical message.
- Settings → vault backups: the number of kept backups ("10 ostatnich") was shown in Polish in the English interface.

Security hardening after an external code review (none of these could be used from outside without first running code inside the application window, which the content security policy prevents):
- **Local files only while unlocked, the program's own data protected.** The commands of the SFTP window, the file preview/editor and the RDP file exchange that work on this computer's files now require an unlocked vault. The vault file, its backups and `display.json` can no longer be previewed, edited, overwritten, deleted or sent to a server from these windows (also not through a symbolic link), and a folder containing them cannot be deleted. Other files – also `~/.ssh` – stay accessible as before.
- **RDP file exchange:** the target folder for files downloaded from a Windows session is taken from the connection in the vault, not from the window. `~/RemoteFlow_Shared` is owner-only on Linux (0700, also an existing folder); without a home folder there is no fallback to the world-writable `/tmp`.
- **Copied passwords** (tab menu, RDP session bar) are cleared from the clipboard after 30 seconds if they are still there; on Windows they are kept out of the clipboard history (Win+V) and cloud clipboard sync.
- **Text dropped onto the SSH terminal** is pasted like Ctrl+V (bracketed paste) – a dropped multi-line text is no longer executed line by line right away.
- **Downloaded .rdp file:** line breaks are removed from the host, user name and domain (an imported connection could otherwise add its own settings to the file), IPv6 addresses are written in brackets, no drive is shared.
- **Key files** set in a connection or credential (possibly from an imported file) are read only when they look like a private key and are at most 64 KB – the same checks as a key picked in the dialog.
- **Secrets in memory:** decrypted passwords and keys of SSH/RDP connections are wiped from memory when no longer needed (also after an encrypted export), and connection settings never print them in logs.
- **Vault reset:** the copy of the old vault gets a unique name (milliseconds, plus a counter), so two resets close together can never overwrite it. A custom backup folder is created owner-only and only after the vault is unlocked.

## 1.16.1 – Sharp RDP picture with display scaling
- **Fix: blurry RDP picture with display scaling** (e.g. 4K screens, Windows scaling 150–200%). In the "Fit to window (Auto)" mode the remote desktop was requested in scaled pixels (about 1920 × 1080 on a 4K screen at 200%) and stretched to the screen. It now gets the full screen resolution and the server receives the scaling factor (Display Control), so text keeps its size but is sharp – as in the Microsoft client. The picture is also shown pixel for pixel, on any display scaling (also 100%): before, it was stretched by a fraction of a percent to fill the area, which blurred text. The "Fit / 100%" switch is now two buttons showing the active mode (before, one button showed the current mode and was easy to read as the action), and only for a fixed resolution (in Auto both looked the same). "Fit" scales the desktop to the window, also up (a smaller resolution was only centred); "100% (1:1)" means one remote pixel per screen pixel (it was 2× enlarged at 200%). Moving the window to a monitor with different scaling updates the desktop. Fixed resolutions from the list are unchanged.

## 1.16.0 – Arch Linux package, settings save fix, F3 closes the viewer
- **Fix: settings could not be saved with the default terminal history buffer.** The field accepted only values like 9,100 or 10,100 (steps of 1,000 counted from the minimum 100), so the default 10,000 blocked the Save button with "enter a valid value". It now goes in steps of 100.
- **SFTP: F3 again closes the viewer** (as in Total Commander's lister) – for a file opened read-only (F3, the eye icon). While editing, F3 does nothing; Esc still closes in both cases.
- **Arch Linux package** (`remoteflow-X.Y.Z-1-x86_64.pkg.tar.zst`) in releases, installed with `sudo pacman -U`. It is built by the release workflow from the same program as the other Linux packages (`scripts/build-arch-pkg.sh`, also in the Docker build), in a step without access to the signing key. The program recognises a pacman installation (also an AUR package) and does not update itself – the update notice links to the releases page instead of trying a .deb/.rpm install. Suggested by [9M2PJU](https://github.com/9M2PJU).
- Three remaining hard-coded PL/EN texts (copy name, export scope error, cancelled connection) now go through the translations – thanks to [9M2PJU](https://github.com/9M2PJU).
- **Update notes in your language:** the release notes contain an English and a Polish part, and the update notice shows the one matching the interface language (English as fallback). Versions up to 1.15.1 still show both parts when updating to this version.
- Release workflow: GitHub actions updated to versions running on Node.js 24 (checkout v5, setup-node v5, github-script v8).

## 1.15.1 – SFTP: F3 view, F4 edit; Ctrl+Z fix in the editor
- **SFTP: F3 – view, F4 – edit** (as in Total Commander / Midnight Commander). F3 and the eye icon open a file read-only – an accidental key press changes nothing; the **Edit** button (or F4) in the viewer unlocks editing without reopening the file. F4 opens a file ready for editing with the cursor in the text. The context menu has separate "View (F3)" and "Edit (F4)" items; a new file opens for editing. Before, both keys did the same.
- **Fix: Ctrl+Z in the editor no longer undoes loading the file.** Pressing Ctrl+Z several times after opening a file could clear the whole text (undoing the "load"), and saving would then write an empty file.

## 1.15.0 – SFTP: file preview and editing, new file, local delete to the Recycle Bin
- **SFTP: new file** – a toolbar button and a "New file" context-menu item on both sides (server and this computer). Creates an empty file (never overwrites an existing one) and opens it in the editor right away.
- **SFTP: file preview and editing** on both sides – **F3**/**F4**, the eye icon in the toolbar or the context menu (double-click still transfers the file).
  - **Text:** CodeMirror editor with line numbers, find and replace (Ctrl+F), undo and line wrapping; the encoding is detected automatically (UTF-8, BOM, UTF-16, otherwise Windows-1250) and can be changed by hand (also ISO-8859-2, Windows-1252).
  - **Editing and saving (Ctrl+S)** of text files up to 5 MB: the encoding, BOM, line endings (LF/CRLF/CR) and permissions are kept; saving goes through a temporary file that replaces the original only when complete (on the server the same code as uploads, locally keeping symbolic links); the program checks whether the file changed since it was opened (size and modification time) and asks before overwriting; a character missing from the file's encoding blocks saving with a message; closing with unsaved changes asks to save.
  - Larger text files – view only, loaded 1 MB at a time.
  - The preview header buttons do not move when switching Text / HEX / Image.
  - **HEX:** offset, 16 bytes per row, ASCII column; files of any size read in 64 KB chunks while scrolling, go to offset, byte value.
  - **Images** (PNG, JPG, GIF, WebP, BMP, ICO, SVG up to 20 MB; SVG in `<img>`, no scripts run).
  - Backend: `preview_stat`, `preview_read` (raw bytes, max. 4 MB per chunk), `preview_save` (content as the raw request body). The editor is loaded on first use.
  - Tests: chunked reads, saving with permissions and links kept, change detection (locally and – e2e test – on an SFTP server).
- **SFTP: deleting files and folders on this computer.** The left pane has a trash button, the **Delete** key and a "Move to trash" context-menu item (before: server side only). Files go to the Windows Recycle Bin / the desktop trash on Linux (freedesktop), so they can be restored. On Windows the move to the Recycle Bin is done by the system PowerShell (Windows shell API), not by the program itself – done directly by a new, unsigned program it was blocked by behaviour-based antivirus as ransomware behaviour (F-Secure DeepGuard: *CryptoRansomwareBehavior*). The Recycle Bin is used on fixed drives only – on a network or removable drive the program asks before deleting permanently. When there is no trash, the program asks separately before deleting the remaining items permanently. A symbolic link is removed itself – never its target. The home folder, drive roots and relative paths cannot be deleted.
- Test: permanent delete (with a link to a folder outside the deleted folder) and refusing the home folder / drive roots.

## 1.14.0 – portable builds in releases with self-update, Polish plural forms
- **Portable builds in releases and their updates.** The release workflow also publishes the bare program without an installer: `remoteflow_X.Y.Z_x64-portable.exe` (Windows) and `remoteflow_X.Y.Z_amd64-portable` (Linux), signed with the update key and added to `latest.json` (`windows-x86_64-portable`, `linux-x86_64-portable`). A portable copy downloads this build instead of the installer, verifies the signature, replaces its own file in the same folder (Windows: the old file stays as `remoteflow.exe.old` and is removed at the next start) and restarts. When the folder is read-only or the release has no portable build, the notice links to the releases page.
- An AppImage with a `remoteflow.portable` file next to it is updated like a normal AppImage (the `.AppImage` file is replaced).
- Tests: installation type detection, replacing the program file (keeping the executable bit).
- **Correct Polish plural forms** in counters and messages (1 element, 2–4 elementy, 5 elementów…); in English "1 item" instead of "1 items". New `tn(count, [one, few, many])` helper in `src/i18n`; `scripts/check-i18n.mjs` also checks the translations of all forms.
- New screenshots in the README and wiki (version 1.13.3).

## Older versions
Versions 1.0.1 – 1.13.3 are described (in Polish) in [CHANGELOG.pl.md](CHANGELOG.pl.md#1133--potwierdzenie-klonowania-aktualizacje-kopii-przenośnych).
