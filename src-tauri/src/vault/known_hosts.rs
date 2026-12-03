//! Trust-on-first-use store of server identities (SSH host keys, RDP TLS certificates).
//! Entries live inside the vault and are covered by its integrity MAC.

use crate::vault::storage::{load_vault_verified, lock_io, save_vault_signed};
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Trusted hosts as last read from an integrity-verified vault (unlock, connection while
/// unlocked, Settings). Used while the vault is locked: the file itself cannot be verified then,
/// and someone able to modify it could otherwise plant a fingerprint for a reconnecting tunnel.
static VERIFIED_HOSTS: Mutex<Option<BTreeMap<String, String>>> = Mutex::new(None);

/// Remembers the trusted hosts of a vault that was just verified with the master key.
pub fn remember_verified(hosts: &BTreeMap<String, String>) {
    if let Ok(mut g) = VERIFIED_HOSTS.lock() {
        *g = Some(hosts.clone());
    }
}

/// Forgets the remembered list (vault reset / replaced).
pub fn forget_verified() {
    if let Ok(mut g) = VERIFIED_HOSTS.lock() {
        *g = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostTrust {
    /// Fingerprint matches the remembered one.
    Known,
    /// First connection – fingerprint has just been remembered.
    NewlyTrusted,
}

pub fn host_id(kind: &str, host: &str, port: u16) -> String {
    format!("{}:{}:{}", kind, host.trim().to_lowercase(), port)
}

fn mismatch_error(kind: &str, host: &str, port: u16, expected: &str, got: &str) -> String {
    let what = if kind == "rdp" { tr!("Certyfikat TLS serwera RDP", "The RDP server's TLS certificate") } else { tr!("Klucz hosta SSH", "The SSH host key") };
    tr!(
        "UWAGA – MOŻLIWY ATAK MITM! {} {}:{} różni się od zapamiętanego.\n\
         Zapamiętany: {}\nOtrzymany:   {}\n\
         Połączenie przerwano, hasło NIE zostało wysłane. Jeśli zmiana jest zamierzona \
         (np. reinstalacja serwera lub nowy certyfikat), usuń wpis w Ustawienia → Zaufane hosty.",
        "WARNING – POSSIBLE MITM ATTACK! {} {}:{} differs from the remembered one.\n\
         Remembered: {}\nReceived:   {}\n\
         The connection was stopped, the password was NOT sent. If the change is intended \
         (e.g. the server was reinstalled or has a new certificate), remove the entry in Settings → Trusted hosts.",
        what, host, port, expected, got
    )
}

/// A remembered identity: "SHA256:…" (RDP, or SSH entries saved before key types were kept) or
/// "<key type> SHA256:…" (SSH, e.g. "ssh-ed25519 SHA256:…").
fn split_entry(entry: &str) -> (Option<&str>, &str) {
    match entry.trim().rsplit_once(' ') {
        Some((t, fp)) => (Some(t.trim()), fp),
        None => (None, entry.trim()),
    }
}

/// Same identity: equal fingerprints and – when both are known – equal key types.
fn same_identity(stored: &str, presented: &str) -> bool {
    let (st, sfp) = split_entry(stored);
    let (pt, pfp) = split_entry(presented);
    sfp == pfp && (st.is_none() || pt.is_none() || st == pt)
}

/// The SSH host key remembered for a server.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredHostKey {
    /// None for entries saved before key types were kept.
    pub key_type: Option<String>,
    pub fingerprint: String,
}

/// The host key remembered for host:port (from the list read from the verified vault), used to
/// ask the server for the same key type. The check itself is done by `check_host`.
pub fn stored_ssh_key(host: &str, port: u16) -> Option<StoredHostKey> {
    let id = host_id("ssh", host, port);
    let entry = VERIFIED_HOSTS.lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&id).cloned()))?;
    let (t, fp) = split_entry(&entry);
    Some(StoredHostKey { key_type: t.map(str::to_string), fingerprint: fp.to_string() })
}

/// Verifies `fingerprint` against the vault.
/// * `key = Some(..)` (vault unlocked): integrity-checked read, unknown hosts are remembered (TOFU).
/// * `key = None` (vault locked, e.g. a tunnel reconnecting): only an exact, already remembered
///   match is accepted – nothing is written.
pub fn check_host(
    key: Option<&[u8; 32]>,
    kind: &str,
    host: &str,
    port: u16,
    fingerprint: &str,
) -> Result<HostTrust, String> {
    let id = host_id(kind, host, port);

    let Some(key) = key else {
        // Locked: only the list verified earlier in this run counts – never the unverified file.
        let known = VERIFIED_HOSTS.lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&id).cloned()));
        let verified_available = VERIFIED_HOSTS.lock().map(|g| g.is_some()).unwrap_or(false);
        if !verified_available {
            return Err(tr!(
                "Sejf jest zablokowany – nie można sprawdzić tożsamości serwera {}:{}. Odblokuj sejf i połącz się ponownie.",
                "The vault is locked – the identity of server {}:{} cannot be checked. Unlock the vault and connect again.",
                host, port
            ));
        }
        return match known.as_ref() {
            Some(fp) if same_identity(fp, fingerprint) => Ok(HostTrust::Known),
            Some(fp) => Err(mismatch_error(kind, host, port, fp, fingerprint)),
            None => Err(tr!(
                "Serwer {}:{} nie jest jeszcze zaufany, a sejf jest zablokowany. Odblokuj sejf i połącz się ponownie.", "Server {}:{} is not trusted yet and the vault is locked. Unlock the vault and connect again.",
                host, port
            )),
        };
    };

    let _guard = lock_io();
    let mut vault = load_vault_verified(key)?;
    remember_verified(&vault.metadata.known_hosts);
    match vault.metadata.known_hosts.get(&id).cloned() {
        Some(fp) if same_identity(&fp, fingerprint) => {
            // Older entry without the key type: completed, so the server is asked for the same
            // key type from now on
            if fp != fingerprint && split_entry(&fp).0.is_none() && split_entry(fingerprint).0.is_some() {
                vault.metadata.known_hosts.insert(id, fingerprint.to_string());
                save_vault_signed(&mut vault, key)?;
                remember_verified(&vault.metadata.known_hosts);
            }
            Ok(HostTrust::Known)
        }
        Some(fp) => Err(mismatch_error(kind, host, port, &fp, fingerprint)),
        None => {
            vault.metadata.known_hosts.insert(id, fingerprint.to_string());
            save_vault_signed(&mut vault, key)?;
            remember_verified(&vault.metadata.known_hosts);
            eprintln!("[RemoteFlow] Zaufano nowemu serwerowi {}:{} ({}) – {}", host, port, kind, fingerprint);
            Ok(HostTrust::NewlyTrusted)
        }
    }
}
