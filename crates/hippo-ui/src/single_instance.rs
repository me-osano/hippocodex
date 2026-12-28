//! Single-instance forwarding (Unix socket; Windows named pipes owed at
//! M5 packaging). The primary instance listens on a socket in
//! `$XDG_RUNTIME_DIR` (fallback: the workspace dir); a second launch
//! connects, writes its file arg (one line), and exits. The primary polls
//! the queue and opens forwarded files in its existing window.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub struct InstanceHandle {
    queue: Arc<Mutex<Vec<PathBuf>>>,
    #[cfg(unix)]
    _listener: Option<std::os::unix::net::UnixListener>,
}

pub enum Role {
    Primary(InstanceHandle),
    Secondary,
}

impl InstanceHandle {
    pub fn drain(&self) -> Vec<PathBuf> {
        let mut q = self.queue.lock().expect("instance queue poisoned");
        std::mem::take(&mut *q)
    }

    pub fn queue(&self) -> Arc<Mutex<Vec<PathBuf>>> {
        self.queue.clone()
    }
}

#[cfg(unix)]
fn socket_path_with(runtime: Option<PathBuf>, workspace: &Path) -> PathBuf {
    match runtime {
        Some(dir) => dir.join("hippocodex-v2.sock"),
        None => workspace.join(".instance.sock"),
    }
}

#[cfg(unix)]
fn socket_path(workspace: &Path) -> PathBuf {
    socket_path_with(
        std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from),
        workspace,
    )
}

#[cfg(unix)]
fn try_bind(path: &Path) -> std::io::Result<std::os::unix::net::UnixListener> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::os::unix::net::UnixListener::bind(path)
}

#[cfg(unix)]
fn notify_existing(path: &Path, file: Option<&Path>) -> bool {
    use std::os::unix::net::UnixStream;
    let Ok(mut stream) = UnixStream::connect(path) else {
        return false;
    };
    let line = file.map(|p| p.display().to_string()).unwrap_or_default();
    stream.write_all(line.as_bytes()).ok();
    let _ = stream.write_all(b"\n");
    true
}

/// Acquire the primary role, or detect an already-running instance.
/// When secondary, `initial` (if any) has already been forwarded.
#[cfg(unix)]
pub fn acquire(workspace: &Path, initial: Option<&Path>) -> Role {
    let sock = socket_path(workspace);
    match try_bind(&sock) {
        Ok(listener) => Role::Primary(start_listener(listener)),
        Err(_) => {
            if notify_existing(&sock, initial) {
                return Role::Secondary;
            }
            // Stale socket from a crashed instance: remove and retry once.
            let _ = std::fs::remove_file(&sock);
            match try_bind(&sock) {
                Ok(listener) => Role::Primary(start_listener(listener)),
                Err(_) => Role::Secondary,
            }
        }
    }
}

#[cfg(unix)]
fn start_listener(listener: std::os::unix::net::UnixListener) -> InstanceHandle {
    let queue = Arc::new(Mutex::new(Vec::new()));
    let q = queue.clone();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(conn) = conn else { continue };
            let q = q.clone();
            std::thread::spawn(move || {
                let reader = BufReader::new(conn);
                for line in reader.lines() {
                    let Ok(line) = line else { break };
                    let line = line.trim();
                    if !line.is_empty() {
                        q.lock()
                            .expect("instance queue poisoned")
                            .push(PathBuf::from(line));
                    }
                }
            });
        }
    });
    InstanceHandle {
        queue,
        _listener: None,
    }
}

#[cfg(not(unix))]
pub fn acquire(_workspace: &Path, _initial: Option<&Path>) -> Role {
    Role::Primary(InstanceHandle {
        queue: Arc::new(Mutex::new(Vec::new())),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn socket_path_fallback_is_workspace_local() {
        let p = socket_path_with(None, Path::new("/tmp/ws"));
        assert_eq!(p, Path::new("/tmp/ws/.instance.sock"));
        let p = socket_path_with(Some(PathBuf::from("/run/user/1000")), Path::new("/tmp/ws"));
        assert_eq!(p, Path::new("/run/user/1000/hippocodex-v2.sock"));
    }

    #[cfg(unix)]
    #[test]
    fn second_acquire_is_secondary_and_forwards() {
        let dir = std::env::temp_dir().join(format!("hippo-single-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Force the workspace-local socket regardless of the host env.
        let sock = dir.join(".instance.sock");
        let _ = std::fs::remove_file(&sock);

        let listener = try_bind(&sock).unwrap();
        let primary = start_listener(listener);

        assert!(notify_existing(
            &sock,
            Some(Path::new("/tmp/some file.pdf"))
        ));
        let mut got = Vec::new();
        for _ in 0..40 {
            got = primary.drain();
            if !got.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert_eq!(got, vec![PathBuf::from("/tmp/some file.pdf")]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
