//! Linux: FIDO security keys as hidraw devices (`/dev/hidraw*` whose HID report descriptor has
//! the FIDO usage page 0xF1D0). Access needs the usual udev rules (systemd's `uaccess` tag for
//! FIDO devices, or the rules shipped with libfido2).

use super::ctap::{HidDevice, REPORT};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::time::Duration;

struct Hidraw {
    file: File,
    name: String,
}

impl HidDevice for Hidraw {
    fn write_report(&mut self, report: &[u8; REPORT]) -> std::io::Result<()> {
        // Report id 0 first (FIDO devices use no numbered reports)
        let mut buf = [0u8; REPORT + 1];
        buf[1..].copy_from_slice(report);
        self.file.write_all(&buf)
    }

    fn read_report(&mut self, timeout: Duration) -> std::io::Result<Option<[u8; REPORT]>> {
        let deadline = std::time::Instant::now() + timeout;
        let n = loop {
            let mut fds = libc::pollfd { fd: self.file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            let ms = deadline.saturating_duration_since(std::time::Instant::now()).as_millis().min(i32::MAX as u128) as i32;
            // SAFETY: one valid pollfd for the duration of the call
            let n = unsafe { libc::poll(&mut fds, 1, ms) };
            if n >= 0 {
                break n;
            }
            let err = std::io::Error::last_os_error();
            // A signal (e.g. SIGCHLD of a FreeRDP process ending) only interrupts the wait
            if err.kind() != std::io::ErrorKind::Interrupted {
                return Err(err);
            }
        };
        if n == 0 {
            return Ok(None);
        }
        let mut buf = [0u8; REPORT];
        let got = loop {
            match self.file.read(&mut buf) {
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                other => break other?,
            }
        };
        if got == 0 {
            return Err(std::io::Error::other("device removed"));
        }
        Ok(Some(buf))
    }

    fn name(&self) -> String {
        self.name.clone()
    }
}

/// Usage page 0xF1D0 (FIDO Alliance) in a report descriptor: item `06 D0 F1`.
fn is_fido_descriptor(desc: &[u8]) -> bool {
    let mut i = 0;
    while i < desc.len() {
        let prefix = desc[i];
        if prefix == 0xfe {
            // long item
            let size = desc.get(i + 1).copied().unwrap_or(0) as usize;
            i += 3 + size;
            continue;
        }
        let size = match prefix & 0x03 {
            3 => 4,
            n => n as usize,
        };
        // Usage Page (global, tag 0) with 2 bytes of data
        if prefix & 0xfc == 0x04 && size == 2 && desc.get(i + 1..i + 3) == Some(&[0xd0, 0xf1]) {
            return true;
        }
        i += 1 + size;
    }
    false
}

/// The security keys plugged in (and readable by this user).
pub fn devices() -> Vec<Box<dyn HidDevice>> {
    let mut out: Vec<Box<dyn HidDevice>> = Vec::new();
    let Ok(entries) = std::fs::read_dir("/sys/class/hidraw") else { return out };
    let mut names: Vec<String> = entries.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    names.sort();
    for dev in names {
        let sys = Path::new("/sys/class/hidraw").join(&dev).join("device");
        let Ok(desc) = std::fs::read(sys.join("report_descriptor")) else { continue };
        if !is_fido_descriptor(&desc) {
            continue;
        }
        let name = std::fs::read_to_string(sys.join("uevent"))
            .ok()
            .and_then(|u| u.lines().find_map(|l| l.strip_prefix("HID_NAME=").map(str::to_string)))
            .unwrap_or_else(|| dev.clone());
        match OpenOptions::new().read(true).write(true).open(Path::new("/dev").join(&dev)) {
            Ok(file) => out.push(Box::new(Hidraw { file, name })),
            Err(e) => eprintln!("[RemoteFlow] FIDO {dev} ({name}): {e}"),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_the_fido_usage_page() {
        // YubiKey FIDO interface: Usage Page (0xF1D0), Usage (0x01), Collection …
        let yubikey = [0x06, 0xd0, 0xf1, 0x09, 0x01, 0xa1, 0x01, 0x09, 0x20, 0x15, 0x00, 0x26, 0xff, 0x00];
        assert!(super::is_fido_descriptor(&yubikey));
        // Keyboard: Usage Page (Generic Desktop), Usage (Keyboard)
        let keyboard = [0x05, 0x01, 0x09, 0x06, 0xa1, 0x01, 0x05, 0x07];
        assert!(!super::is_fido_descriptor(&keyboard));
    }
}
