//! Cross-platform single-instance guard with second-launch window activation.
//!
//! Mirrors `tauri-plugin-single-instance`: first process holds an OS lock and
//! listens on a loopback-only TCP socket; a second launch sends `"show"` to that
//! socket and exits, causing the running instance to `show + unminimize + focus`.
//! Uses its own lock filename so it does not collide with unrelated ports.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::Duration;

use crate::settings;

static ACTIVATION_RX: OnceLock<Mutex<mpsc::Receiver<()>>> = OnceLock::new();

#[cfg(unix)]
static LOCK_FILE: OnceLock<std::fs::File> = OnceLock::new();

#[cfg(windows)]
static MUTEX_HANDLE: OnceLock<usize> = OnceLock::new();

fn port_file_path() -> Option<std::path::PathBuf> {
    Some(settings::settings_dir()?.join("portview-gpui.port"))
}

/// Returns `true` if this process is the primary instance and should start UI.
/// Returns `false` after notifying the existing instance to show its window.
pub fn acquire_or_activate() -> bool {
    if !try_acquire_os_lock() {
        notify_existing_instance();
        return false;
    }
    start_activation_server();
    true
}

/// Non-blocking check for pending activation messages from second launches.
pub fn poll_activation_request() -> bool {
    let Some(rx) = ACTIVATION_RX.get() else {
        return false;
    };
    let guard = rx.lock().unwrap_or_else(|p| p.into_inner());
    let mut any = false;
    while guard.try_recv().is_ok() {
        any = true;
    }
    any
}

#[cfg(unix)]
fn try_acquire_os_lock() -> bool {
    use std::fs::OpenOptions;
    use std::os::unix::io::AsRawFd;

    let Some(lock_path) = settings::settings_dir().map(|dir| dir.join("portview-gpui.lock")) else {
        return true;
    };
    let file = match OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
    {
        Ok(file) => file,
        Err(err) => {
            eprintln!(
                "Failed to open single-instance lock file {:?}: {}",
                lock_path, err
            );
            return true; // Fail open on filesystem errors so app remains usable.
        }
    };

    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        let _ = LOCK_FILE.set(file);
        return true;
    }

    let err = std::io::Error::last_os_error();
    if matches!(err.raw_os_error(), Some(code) if code == libc::EWOULDBLOCK || code == libc::EAGAIN)
    {
        return false;
    }
    eprintln!("flock failed with unexpected error (continuing): {}", err);
    true
}

#[cfg(windows)]
fn try_acquire_os_lock() -> bool {
    use winapi::um::errhandlingapi::GetLastError;
    use winapi::um::synchapi::CreateMutexW;

    // ERROR_ALREADY_EXISTS = 183
    const ERROR_ALREADY_EXISTS: u32 = 183;
    let name: Vec<u16> = "Local\\com.vcyang.portview.gpui.singleinstance"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let handle = CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr());
        if handle.is_null() {
            return true;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // Close this extra handle to the existing mutex and signal secondary.
            let _ = winapi::um::handleapi::CloseHandle(handle);
            return false;
        }
        let _ = MUTEX_HANDLE.set(handle as usize);
        true
    }
}

fn start_activation_server() {
    let listener = match TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))) {
        Ok(l) => l,
        Err(err) => {
            eprintln!("Failed to bind single-instance activation socket: {}", err);
            return;
        }
    };
    let port = match listener.local_addr() {
        Ok(addr) => addr.port(),
        Err(err) => {
            eprintln!("Failed to read activation socket addr: {}", err);
            return;
        }
    };

    if let Some(path) = port_file_path()
        && let Ok(port_str) = std::fs::write(&path, port.to_string()).map(|_| &path)
    {
        let _ = port_str;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
    }

    let (tx, rx) = mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("portview-activation-ipc".to_string())
        .spawn(move || {
            for incoming in listener.incoming() {
                match incoming {
                    Ok(mut stream) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
                        let mut buf = [0u8; 32];
                        if let Ok(n) = stream.read(&mut buf)
                            && n > 0
                            && buf[..n].windows(4).any(|w| w == b"show")
                            && tx.send(()).is_err()
                        {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        })
        .ok();
    let _ = ACTIVATION_RX.set(Mutex::new(rx));
}

fn notify_existing_instance() {
    let Some(path) = port_file_path() else {
        return;
    };
    for _ in 0..12 {
        let port = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| s.trim().parse::<u16>().ok());
        if let Some(port) = port {
            let addr = SocketAddr::from(([127, 0, 0, 1], port));
            if let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(250)) {
                let _ = stream.write_all(b"show");
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
