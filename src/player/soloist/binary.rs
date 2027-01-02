use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use chrono::{NaiveDate, Utc};
use tracing::{info, warn};

const CDN_BASE: &str = "https://soloist-builds.spotifycdn.com";

pub static DOWNLOAD_IN_PROGRESS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

struct DownloadGuard;

impl Drop for DownloadGuard {
    fn drop(&mut self) {
        DOWNLOAD_IN_PROGRESS.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}
const BUILD_LIFETIME_DAYS: i64 = 90;
const REFRESH_THRESHOLD_DAYS: i64 = 14;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BinaryStatus {
    Missing,
    Ready { days_left: i64 },
    ExpiringSoon { days_left: i64 },
    Expired,
    Broken,
}

pub fn binary_dir() -> Result<PathBuf> {
    let base = dirs::data_dir().context("no data dir")?;
    Ok(base.join("isi-music").join("bin"))
}

pub fn binary_path() -> Result<PathBuf> {
    let name = if cfg!(windows) {
        "soloist.exe"
    } else {
        "soloist"
    };
    Ok(binary_dir()?.join(name))
}

pub fn pin_path() -> Result<PathBuf> {
    Ok(binary_dir()?.join("soloist.sha256"))
}

pub async fn sha256_file(path: &std::path::Path) -> Result<String> {
    use sha2::Digest;
    let bytes = tokio::fs::read(path)
        .await
        .with_context(|| format!("reading {} for hashing", path.display()))?;
    let digest = sha2::Sha256::digest(&bytes);
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

async fn read_pin() -> Option<String> {
    let path = pin_path().ok()?;
    let text = tokio::fs::read_to_string(path).await.ok()?;
    let hash = text.trim().to_string();
    if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hash)
    } else {
        None
    }
}

async fn write_pin(hash: &str) {
    if let Ok(path) = pin_path() {
        let _ = tokio::fs::write(path, format!("{hash}\n")).await;
    }
}

fn archive_name() -> Result<&'static str> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Ok("soloist_release_x86_64.tar.gz")
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Ok("soloist_release_arm64.tar.gz")
    } else if cfg!(all(target_os = "linux", target_arch = "arm")) {
        Ok("soloist_release_arm32.tar.gz")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Ok("soloist_release_osx_arm64.tar.gz")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Ok("soloist_release_windows_x86_64.zip")
    } else {
        bail!("no soloist build for this platform")
    }
}

pub fn parse_build_date(version_output: &str) -> Option<NaiveDate> {
    let mut rest = version_output;
    while let Some(open) = rest.find('(') {
        let after = &rest[open + 1..];
        let close = after.find(')')?;
        let digits = &after[..close];
        if digits.len() == 8
            && digits.bytes().all(|b| b.is_ascii_digit())
            && let Ok(d) = NaiveDate::parse_from_str(digits, "%Y%m%d")
        {
            return Some(d);
        }
        rest = &after[close..];
    }
    None
}

pub fn days_left(build: NaiveDate) -> i64 {
    let today = Utc::now().date_naive();
    BUILD_LIFETIME_DAYS - (today - build).num_days()
}

async fn probe(path: &std::path::Path) -> BinaryStatus {
    if !path.exists() {
        return BinaryStatus::Missing;
    }
    let out = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        tokio::process::Command::new(path).arg("--version").output(),
    )
    .await;
    let Ok(Ok(out)) = out else {
        return BinaryStatus::Broken;
    };
    if !out.status.success() {
        return BinaryStatus::Broken;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    match parse_build_date(&text) {
        Some(build) => {
            let left = days_left(build);
            if left <= 0 {
                BinaryStatus::Expired
            } else if left <= REFRESH_THRESHOLD_DAYS {
                BinaryStatus::ExpiringSoon { days_left: left }
            } else {
                BinaryStatus::Ready { days_left: left }
            }
        }
        None => BinaryStatus::Broken,
    }
}

async fn download_archive(http: &reqwest::Client) -> Result<Vec<u8>> {
    let url = format!("{CDN_BASE}/{}", archive_name()?);
    let resp = http
        .get(&url)
        .send()
        .await
        .with_context(|| format!("soloist download failed: {url}"))?;
    if !resp.status().is_success() {
        bail!("soloist download: server returned {}", resp.status());
    }
    const MAX_ARCHIVE_BYTES: u64 = 200 * 1024 * 1024;
    if resp.content_length().is_some_and(|l| l > MAX_ARCHIVE_BYTES) {
        bail!("soloist download: archive too large");
    }
    let bytes = resp
        .bytes()
        .await
        .context("soloist download body")?
        .to_vec();
    if bytes.len() as u64 > MAX_ARCHIVE_BYTES {
        bail!("soloist download: archive too large");
    }
    Ok(bytes)
}

fn extract_binary(archive: &[u8]) -> Result<Vec<u8>> {
    if cfg!(windows) {
        let cursor = std::io::Cursor::new(archive);
        let mut zip = zip::ZipArchive::new(cursor).context("reading soloist zip")?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).context("corrupt soloist zip entry")?;
            let is_soloist = entry
                .name()
                .ok()
                .and_then(|full| full.rsplit(['/', '\\']).next().map(str::to_owned))
                .map(|n| n.eq_ignore_ascii_case("soloist.exe") || n == "soloist")
                .unwrap_or(false);
            if is_soloist {
                let mut buf = Vec::new();
                std::io::Read::read_to_end(&mut entry, &mut buf)
                    .context("extracting soloist binary")?;
                return Ok(buf);
            }
        }
        bail!("soloist binary not found inside archive");
    }
    let gz = flate2::read::GzDecoder::new(archive);
    let mut ar = tar::Archive::new(gz);
    for entry in ar.entries().context("reading soloist tarball")? {
        let mut entry = entry.context("corrupt soloist tarball entry")?;
        let name = entry
            .path()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
        if name.as_deref() == Some("soloist") {
            let mut buf = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut buf)
                .context("extracting soloist binary")?;
            return Ok(buf);
        }
    }
    bail!("soloist binary not found inside archive")
}

async fn install_bytes(bytes: &[u8]) -> Result<PathBuf> {
    let dir = binary_dir()?;
    tokio::fs::create_dir_all(&dir)
        .await
        .context("creating soloist bin dir")?;
    let final_path = binary_path()?;
    let tmp_path = dir.join(format!(".soloist.downloading.{}", std::process::id()));
    tokio::fs::write(&tmp_path, bytes)
        .await
        .context("writing soloist binary")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o755))
            .await
            .context("chmod soloist binary")?;
    }
    tokio::fs::rename(&tmp_path, &final_path)
        .await
        .context("activating soloist binary")?;
    Ok(final_path)
}

async fn download_and_install(http: &reqwest::Client) -> Result<PathBuf> {
    info!("Downloading latest soloist build");
    DOWNLOAD_IN_PROGRESS.store(true, std::sync::atomic::Ordering::Relaxed);
    let _guard = DownloadGuard;
    let archive = download_archive(http).await?;
    let bytes = extract_binary(&archive)?;
    if bytes.len() < 1_000_000 {
        bail!("extracted soloist binary is suspiciously small");
    }
    let path = install_bytes(&bytes).await?;
    match probe(&path).await {
        BinaryStatus::Ready { .. } | BinaryStatus::ExpiringSoon { .. } => {
            if let Ok(hash) = sha256_file(&path).await {
                let previous = read_pin().await;
                match &previous {
                    Some(old) if *old != hash => {
                        warn!("soloist binary updated: sha256 changed {old} -> {hash}");
                    }
                    None => {}
                    _ => {}
                }
                write_pin(&hash).await;
            }
            Ok(path)
        }
        other => bail!("freshly installed soloist failed verification: {other:?}"),
    }
}

pub enum EnsureOutcome {
    Ready(PathBuf),
    Refreshed(PathBuf),
    ReadyOffline(PathBuf),
}

pub async fn ensure_binary(http: &reqwest::Client) -> Result<EnsureOutcome> {
    let path = binary_path()?;
    let mut st = probe(&path).await;
    if matches!(
        st,
        BinaryStatus::Ready { .. } | BinaryStatus::ExpiringSoon { .. }
    ) && let Ok(hash) = sha256_file(&path).await
    {
        match read_pin().await {
            Some(pin) if pin != hash => {
                warn!("soloist binary on disk does not match pinned sha256; treating as tampered");
                st = BinaryStatus::Broken;
            }
            None => write_pin(&hash).await,
            _ => {}
        }
    }
    let needs_download = match &st {
        BinaryStatus::Missing | BinaryStatus::Broken | BinaryStatus::Expired => true,
        BinaryStatus::ExpiringSoon { .. } => true,
        BinaryStatus::Ready { .. } => false,
    };
    if !needs_download {
        return Ok(EnsureOutcome::Ready(path));
    }
    match download_and_install(http).await {
        Ok(p) => Ok(EnsureOutcome::Refreshed(p)),
        Err(e) => {
            if matches!(st, BinaryStatus::ExpiringSoon { .. }) {
                warn!("soloist refresh failed ({e:#}); continuing with current build");
                Ok(EnsureOutcome::ReadyOffline(path))
            } else {
                Err(e.context("no usable soloist binary available"))
            }
        }
    }
}

pub fn data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("soloist")
            .join("data")
    }
    #[cfg(not(windows))]
    {
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("soloist")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_build_date_from_version_output() {
        let s = "soloist 2.0.0.24 build 1797012125 (20261211) (g9ed23c064a) (linux/x86_64)";
        let d = parse_build_date(s).expect("parse");
        assert_eq!(d, NaiveDate::from_ymd_opt(2026, 12, 11).unwrap());
    }

    #[test]
    fn rejects_malformed_version_output() {
        assert!(parse_build_date("soloist").is_none());
        assert!(parse_build_date("soloist (abc) (x)").is_none());
        assert!(parse_build_date("soloist (2026131)").is_none());
    }

    #[tokio::test]
    async fn sha256_file_is_deterministic_hex() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(tmp.path(), b"soloist-test-bytes").unwrap();
        let hash = sha256_file(tmp.path()).await.unwrap();
        assert_eq!(hash.len(), 64);
        assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));
        let again = sha256_file(tmp.path()).await.unwrap();
        assert_eq!(hash, again);
    }

    #[tokio::test]
    async fn sha256_file_detects_tampering() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(tmp.path(), b"original").unwrap();
        let before = sha256_file(tmp.path()).await.unwrap();
        std::fs::write(tmp.path(), b"tampered!").unwrap();
        let after = sha256_file(tmp.path()).await.unwrap();
        assert_ne!(before, after);
    }

    #[test]
    fn days_left_counts_down_from_build() {
        let today = Utc::now().date_naive();
        let fresh = today - chrono::Duration::days(1);
        assert_eq!(days_left(fresh), BUILD_LIFETIME_DAYS - 1);
        let old = today - chrono::Duration::days(95);
        assert!(days_left(old) < 0);
    }
}
