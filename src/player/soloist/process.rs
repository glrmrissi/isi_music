use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::process::{Child, Command};
use tracing::info;

use super::binary;

pub struct SoloistProcess {
    child: Child,
    pub ws_port: u16,
    _lock: std::fs::File,
}

impl SoloistProcess {
    pub async fn spawn(binary_path: &std::path::Path, device_name: &str) -> Result<Self> {
        use fs2::FileExt;
        let data_dir = binary::data_dir();
        tokio::fs::create_dir_all(&data_dir).await.ok();
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(data_dir.join("isi-soloist.lock"))
            .context("opening soloist instance lock")?;
        if lock.try_lock_exclusive().is_err() {
            bail!("another isi-music instance is already running soloist");
        }
        let port_file = data_dir.join("ws.port");
        tokio::fs::remove_file(&port_file).await.ok();

        reap_orphaned_soloists(binary_path);

        let stderr_path = dirs::cache_dir().map(|d| d.join("isi-music").join("soloist.stderr.log"));
        let stderr_offset = stderr_path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok().map(|m| m.len()))
            .unwrap_or(0);
        let stderr: std::process::Stdio = stderr_path
            .as_ref()
            .and_then(|path| {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).ok()?;
                }
                let f = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                    .ok()?;
                Some(std::process::Stdio::from(f))
            })
            .unwrap_or(std::process::Stdio::null());

        let mut cmd = Command::new(binary_path);
        cmd.arg("-n")
            .arg(device_name)
            .arg("--data-dir")
            .arg(&data_dir)
            .arg("--ws")
            .arg("127.0.0.1:0")
            .arg("--initial-volume")
            .arg("80")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(stderr)
            .kill_on_drop(true);
        #[cfg(unix)]
        unsafe {
            cmd.pre_exec(|| {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = cmd.spawn().context("spawning soloist process")?;

        let mut attempts = 0;
        let ws_port = loop {
            if let Ok(Some(status)) = child.try_wait() {
                let code = status.code().unwrap_or(-1);
                if code == 10 {
                    bail!("soloist build expired (exit 10)");
                }
                if let Some(detail) = read_stderr_since(stderr_path.as_deref(), stderr_offset) {
                    if detail.contains("API key setup is incomplete") {
                        bail!("soloist API key not configured. Run: isi-music setup-soloist");
                    }
                    bail!("soloist exited during startup (code {code}): {detail}");
                }
                bail!("soloist exited during startup (code {code})");
            }
            if let Ok(text) = tokio::fs::read_to_string(&port_file).await
                && let Ok(port) = text.trim().parse::<u16>()
            {
                break port;
            }
            attempts += 1;
            if attempts > 50 {
                let _ = child.kill().await;
                bail!("soloist did not write ws.port within 5s");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        info!("soloist up: ws port {ws_port}");
        Ok(Self {
            child,
            ws_port,
            _lock: lock,
        })
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for SoloistProcess {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

fn read_stderr_since(path: Option<&std::path::Path>, offset: u64) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path?).ok()?;
    f.seek(SeekFrom::Start(offset)).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    text.lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_string)
}

#[cfg(unix)]
fn reap_orphaned_soloists(binary_path: &std::path::Path) {
    let Ok(target) = binary_path.canonicalize() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        if pid == std::process::id() {
            continue;
        }
        let Ok(exe) = std::fs::read_link(entry.path().join("exe")) else {
            continue;
        };
        if exe != target {
            continue;
        }
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        let Some(rparen) = stat.rfind(')') else {
            continue;
        };
        let fields: Vec<&str> = stat[rparen + 1..].split_whitespace().collect();
        let Some(ppid) = fields.get(1).and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        if ppid == 1 {
            tracing::warn!("reaping orphaned soloist (pid {pid}) from a previous crashed session");
            unsafe {
                libc::kill(pid as i32, libc::SIGTERM);
            }
        }
    }
}

#[cfg(windows)]
fn matching_soloist_path(exe: &std::path::Path, target: &std::path::Path) -> bool {
    let Ok(exe) = exe.canonicalize() else {
        return false;
    };
    exe.to_string_lossy()
        .eq_ignore_ascii_case(&target.to_string_lossy())
}

#[cfg(windows)]
fn reap_orphaned_soloists(binary_path: &std::path::Path) {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let Ok(target) = binary_path.canonicalize() else {
        return;
    };
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
    );
    let self_pid = Pid::from_u32(std::process::id());
    for (pid, proc_info) in sys.processes() {
        if *pid == self_pid {
            continue;
        }
        let Some(exe) = proc_info.exe() else {
            continue;
        };
        if !matching_soloist_path(exe, &target) {
            continue;
        }
        let is_orphan = proc_info
            .parent()
            .is_none_or(|ppid| sys.process(ppid).is_none());
        if is_orphan {
            tracing::warn!("reaping orphaned soloist (pid {pid}) from a previous crashed session");
            let _ = proc_info.kill();
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn reap_orphaned_soloists(_binary_path: &std::path::Path) {}

pub async fn store_api_key(key: &str) -> Result<()> {
    let path = binary::binary_path()?;
    if !path.exists() {
        bail!("soloist binary not installed yet");
    }
    let data_dir = binary::data_dir();
    let mut child = Command::new(&path)
        .arg("setup-api-key")
        .arg("--data-dir")
        .arg(&data_dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .context("spawning soloist setup-api-key")?;
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        stdin
            .write_all(key.as_bytes())
            .await
            .context("writing api key to soloist stdin")?;
        stdin.write_all(b"\n").await.ok();
        drop(stdin);
    }
    let out = child
        .wait_with_output()
        .await
        .context("waiting for setup-api-key")?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if stderr.contains("lock") {
            bail!("another soloist instance is running; close isi-music first");
        }
        if stderr.is_empty() {
            bail!("soloist setup-api-key exited with {}", out.status);
        }
        bail!("soloist setup-api-key failed: {stderr}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let key_file = binary::data_dir().join("credentials").join("api_key");
        if key_file.exists() {
            let _ = std::fs::set_permissions(&key_file, std::fs::Permissions::from_mode(0o600));
        }
    }
    Ok(())
}

pub fn soloist_process_running() -> bool {
    #[cfg(unix)]
    {
        let Ok(target) = binary::binary_path().and_then(|p| {
            p.canonicalize()
                .map_err(|e| anyhow::anyhow!("canonicalize: {e}"))
        }) else {
            return false;
        };
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return false;
        };
        for entry in entries.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.parse::<u32>().ok())
            else {
                continue;
            };
            if pid == std::process::id() {
                continue;
            }
            let Ok(exe) = std::fs::read_link(entry.path().join("exe")) else {
                continue;
            };
            if exe == target {
                return true;
            }
        }
    }
    #[cfg(windows)]
    {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        let Ok(target) = binary::binary_path().and_then(|p| {
            p.canonicalize()
                .map_err(|e| anyhow::anyhow!("canonicalize: {e}"))
        }) else {
            return false;
        };
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
        );
        let self_pid = Pid::from_u32(std::process::id());
        sys.processes().iter().any(|(pid, proc_info)| {
            *pid != self_pid
                && proc_info
                    .exe()
                    .is_some_and(|exe| matching_soloist_path(exe, &target))
        })
    }
    #[cfg(not(windows))]
    false
}

pub async fn run_pair_mode() -> Result<()> {
    let path = binary::binary_path()?;
    if !path.exists() {
        bail!("soloist binary not installed yet");
    }
    if soloist_process_running() {
        bail!("close isi-music before pairing (the soloist daemon is running)");
    }
    println!("soloist is now waiting for pairing (2 minute timeout).");
    println!("Open the Spotify app on this network and select the 'isi-music' device.");
    let data_dir = binary::data_dir();
    let child = Command::new(&path)
        .args(["-n", "isi-music", "--pair"])
        .arg("--data-dir")
        .arg(&data_dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .context("spawning soloist pair mode")?;
    let res = tokio::time::timeout(
        std::time::Duration::from_secs(120),
        child.wait_with_output(),
    )
    .await;
    match res {
        Ok(Ok(out)) if out.status.success() => {
            println!("Pairing completed; the session is stored. You can start isi-music now.");
            Ok(())
        }
        Ok(Ok(out)) => bail!("pairing failed (soloist exited with {})", out.status),
        Ok(Err(e)) => Err(e).context("waiting for soloist pair mode"),
        Err(_) => bail!("pairing timed out after 2 minutes; the device was not selected"),
    }
}
