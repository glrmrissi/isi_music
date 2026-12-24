//! Cross-platform IPC between the CLI and the daemon.
//!
//! Unix: Unix domain socket at `$XDG_RUNTIME_DIR/isi-music.sock`.
//! Windows: named pipe at `\\.\pipe\isi-music` (no firewall prompt, auto-cleaned).

use anyhow::Result;

#[cfg(unix)]
pub use unix::IpcListener;

#[cfg(windows)]
pub use windows::IpcListener;

#[cfg(unix)]
pub fn socket_path() -> std::path::PathBuf {
    if let Some(runtime_dir) = dirs::runtime_dir() {
        return runtime_dir.join("isi-music.sock");
    }
    // No XDG_RUNTIME_DIR: /tmp is shared between users, use a private dir.
    let dir = dirs::cache_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join(".cache")))
        .unwrap_or_else(|| std::path::PathBuf::from("/tmp"))
        .join("isi-music")
        .join("run");
    let _ = std::fs::create_dir_all(&dir);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    dir.join("isi-music.sock")
}

#[cfg(windows)]
pub const PIPE_NAME: &str = r"\\.\pipe\isi-music";

/// Send a command to a running daemon and return its response.
pub async fn send_command(cmd: &str) -> Result<String> {
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut stream = tokio::time::timeout(Duration::from_secs(5), connect())
        .await
        .map_err(|_| anyhow::anyhow!("timed out connecting to the daemon"))??;
    tokio::time::timeout(
        Duration::from_secs(5),
        stream.write_all(format!("{cmd}\n").as_bytes()),
    )
    .await
    .map_err(|_| anyhow::anyhow!("timed out writing to the daemon"))??;
    tokio::time::timeout(Duration::from_secs(5), stream.shutdown())
        .await
        .map_err(|_| anyhow::anyhow!("timed out writing to the daemon"))??;

    let mut buf = String::new();
    tokio::time::timeout(Duration::from_secs(30), stream.read_to_string(&mut buf))
        .await
        .map_err(|_| anyhow::anyhow!("timed out waiting for daemon response"))??;
    Ok(buf.trim().to_string())
}

#[cfg(unix)]
async fn connect() -> Result<tokio::net::UnixStream> {
    tokio::net::UnixStream::connect(socket_path())
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "isi-music is not running (open the TUI or start with: isi-music --daemon)"
            )
        })
}

#[cfg(windows)]
async fn connect() -> Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    use tokio::net::windows::named_pipe::ClientOptions;

    const ERROR_PIPE_BUSY: i32 = 231;

    for attempt in 0..20 {
        match ClientOptions::new().open(PIPE_NAME) {
            Ok(client) => return Ok(client),
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && attempt < 19 => {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            Err(_) => {
                return Err(anyhow::anyhow!(
                    "isi-music is not running (open the TUI or start with: isi-music --daemon)"
                ));
            }
        }
    }
    Err(anyhow::anyhow!(
        "Daemon pipe busy — timed out waiting for connection"
    ))
}

#[cfg(unix)]
mod unix {
    use std::io;
    use tokio::net::{UnixListener as TokioListener, UnixStream};

    pub struct IpcListener {
        inner: TokioListener,
        _lock: std::fs::File,
    }

    impl IpcListener {
        pub fn bind() -> io::Result<Self> {
            let path = super::socket_path();
            let lock_path = path.with_extension("lock");
            let lock = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(&lock_path)?;
            {
                use std::os::unix::io::AsRawFd;
                let rc = unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
                if rc != 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::AddrInUse,
                        "another isi-music daemon instance is already running",
                    ));
                }
            }
            // Holding the lock means any leftover socket file is stale.
            if path.exists()
                && let Err(e) = std::fs::remove_file(&path)
            {
                tracing::warn!("failed to remove stale socket {}: {e}", path.display());
            }
            let listener = TokioListener::bind(&path).map_err(|e| {
                if e.kind() == io::ErrorKind::AddrInUse {
                    io::Error::new(
                        e.kind(),
                        format!(
                            "socket {} is still in use; remove it manually and retry",
                            path.display()
                        ),
                    )
                } else {
                    e
                }
            })?;
            // Socket perms come from umask and can be world-connectable.
            use std::os::unix::fs::PermissionsExt;
            if let Err(e) = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            {
                tracing::warn!("failed to tighten socket perms on {}: {e}", path.display());
            }
            Ok(Self {
                inner: listener,
                _lock: lock,
            })
        }

        pub async fn accept(&mut self) -> io::Result<UnixStream> {
            let (stream, _) = self.inner.accept().await?;
            Ok(stream)
        }

        /// Remove the socket file on shutdown (Unix leaves it behind).
        pub fn cleanup() {
            let path = super::socket_path();
            if let Err(e) = std::fs::remove_file(&path)
                && e.kind() != io::ErrorKind::NotFound
            {
                tracing::warn!("failed to remove socket {}: {e}", path.display());
            }
        }

        pub fn describe(&self) -> String {
            super::socket_path().display().to_string()
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::io;
    use std::os::windows::io::RawHandle;
    use tokio::net::windows::named_pipe::NamedPipeServer;
    use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, LocalFree};
    use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
    use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
    };
    use windows_sys::Win32::System::Pipes::{
        CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };

    /// SDDL: protected DACL granting full access only to the pipe owner,
    /// SYSTEM, and Administrators. Default pipe ACLs let any local user
    /// connect; this keeps CLI commands restricted to the same user.
    const PIPE_SDDL: &str = "D:P(A;;GA;;;OW)(A;;GA;;;SY)(A;;GA;;;BA)";

    fn create_server(first_instance: bool) -> io::Result<NamedPipeServer> {
        let sddl: Vec<u16> = PIPE_SDDL.encode_utf16().chain(std::iter::once(0)).collect();
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut sd,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        struct SdGuard(PSECURITY_DESCRIPTOR);
        impl Drop for SdGuard {
            fn drop(&mut self) {
                unsafe {
                    LocalFree(self.0 as _);
                }
            }
        }
        let _guard = SdGuard(sd);

        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd as _,
            bInheritHandle: 0,
        };
        let name: Vec<u16> = super::PIPE_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
        if first_instance {
            open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        let handle = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                open_mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                PIPE_UNLIMITED_INSTANCES,
                4096,
                4096,
                0,
                &sa,
            )
        };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        unsafe { NamedPipeServer::from_raw_handle(handle as RawHandle) }
    }

    /// Each client connection gets its own pipe server instance:
    /// `accept` waits for a client on the current instance, then immediately
    /// creates the next one so further CLI commands can connect.
    pub struct IpcListener {
        server: NamedPipeServer,
    }

    impl IpcListener {
        pub fn bind() -> io::Result<Self> {
            let server = create_server(true)?;
            Ok(Self { server })
        }

        pub async fn accept(&mut self) -> io::Result<NamedPipeServer> {
            self.server.connect().await?;
            let connected = std::mem::replace(&mut self.server, create_server(false)?);
            Ok(connected)
        }

        /// Named pipes vanish once all handles close — nothing to clean up.
        pub fn cleanup() {}

        pub fn describe(&self) -> String {
            super::PIPE_NAME.to_string()
        }
    }
}
