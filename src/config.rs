use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const OFFICIAL_CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";
pub const OFFICIAL_REDIRECT_URI: &str = "http://127.0.0.1:8898/login";
pub const CUSTOM_REDIRECT_URI: &str = "http://127.0.0.1:8888/callback";

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct AppConfig {
    #[serde(default)]
    pub spotify: SpotifyConfig,
    #[serde(default)]
    pub lastfm: LastfmConfig,
    #[serde(default)]
    pub discord: DiscordConfig,
    #[serde(default)]
    pub local: LocalConfig,
    #[serde(default)]
    pub musixmatch: MusixMatchConfig,
    #[serde(default)]
    pub options: AppOptionsConfig,
    #[serde(default)]
    pub ui: UiConfig,
    #[serde(default)]
    pub cache: CacheConfig,
    #[serde(default)]
    pub audio: AudioConfig,
    #[serde(default)]
    pub session: SessionState,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct SessionState {
    pub focus: Option<String>,
    pub active_content: Option<String>,
    pub compact_mode: Option<bool>,
    pub library_selected: Option<usize>,
    pub volume: Option<u8>,
    pub search_history: Option<Vec<String>>,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct LocalConfig {
    pub music_dir: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct DiscordConfig {
    pub enabled: Option<bool>,
    pub app_id: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct LastfmConfig {
    pub session_key: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct SpotifyConfig {
    pub client_id: Option<String>,
    /// Set to false to disable Spotify entirely (local-only mode): no auth
    /// prompt, no Spotify sections in the library, no streaming (default: true).
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Streaming backend: "librespot" (default) or "soloist".
    #[serde(default)]
    pub backend: Option<String>,
    /// Spotify Connect device name advertised by the soloist backend
    /// (default: "isi-music").
    #[serde(default)]
    pub soloist_device_name: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct MusixMatchConfig {
    pub musixmatch_api_key: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct AppOptionsConfig {
    pub show_cover_images: Option<bool>,
    pub enable_lyrics: Option<bool>,
    pub show_lyrics: Option<bool>,
    pub show_visualizer: Option<bool>,
    pub default_layout: Option<String>,
    pub compact_mode_default: Option<bool>,
    /// When the queue ends, automatically fetch and queue recommended tracks (default: true)
    pub autoplay: Option<bool>,
    pub track_thumbnails: Option<bool>,
    /// Hot-reload theme.toml and keybinds.toml on file change (default: true)
    pub hot_reload: Option<bool>,
    /// Windows System Media Transport Controls overlay (default: true)
    #[serde(default)]
    pub smtc_enabled: Option<bool>,
    /// Windows global media hotkeys (default: true)
    #[serde(default)]
    pub media_keys_enabled: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct UiConfig {
    #[serde(default)]
    pub show_cover_images: Option<bool>,
    #[serde(default)]
    pub enable_lyrics: Option<bool>,
    #[serde(default)]
    pub show_lyrics: Option<bool>,
    #[serde(default)]
    pub show_visualizer: Option<bool>,
    #[serde(default)]
    pub default_layout: Option<String>,
    #[serde(default)]
    pub compact_mode_default: Option<bool>,
    #[serde(default)]
    pub show_breadcrumb: Option<bool>,
    #[serde(default)]
    pub autoplay: Option<bool>,
    #[serde(default)]
    pub track_thumbnails: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct CacheConfig {
    pub enabled: Option<bool>,
    pub auto_cleanup: Option<bool>,
    pub max_size_mb: Option<u64>,
    pub cleanup_interval_hours: Option<u32>,
    pub keep_days: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct AudioConfig {
    /// Gapless playback for Spotify (librespot). Local files still need work.
    #[serde(default = "default_true")]
    pub gapless: bool,
    /// Spotify stream bitrate in kbps: 96, 160 or 320.
    #[serde(default = "default_bitrate")]
    pub bitrate: u16,
    #[serde(default)]
    pub mono: bool,
    #[serde(default)]
    pub eq_gains: [i8; crate::audio::eq::EQ_BANDS],
}

fn default_true() -> bool {
    true
}

fn default_bitrate() -> u16 {
    320
}

impl AudioConfig {
    pub fn librespot_bitrate(&self) -> librespot_playback::config::Bitrate {
        match self.bitrate {
            96 => librespot_playback::config::Bitrate::Bitrate96,
            160 => librespot_playback::config::Bitrate::Bitrate160,
            _ => librespot_playback::config::Bitrate::Bitrate320,
        }
    }
}

impl AppConfig {
    /// Reads ~/.config/isi-music/config.toml.
    /// Creates the file with empty values if it does not exist.
    pub fn load() -> Result<Self> {
        let path = config_path()?;

        if !path.exists() {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let empty = toml::to_string(&AppConfig::default())?;
            write_atomic_private(&path, &empty)?;
            return Ok(AppConfig::default());
        }

        let content = std::fs::read_to_string(&path)
            .with_context(|| format!("Failed to read {}", path.display()))?;
        toml::from_str(&content).with_context(|| format!("Invalid config at {}", path.display()))
    }

    /// Reads the config file if present without creating it.
    /// Returns Ok(None) when the file does not exist.
    pub fn load_existing() -> Result<Option<Self>> {
        let path = config_path()?;
        if !path.exists() {
            return Ok(None);
        }
        let content = std::fs::read_to_string(&path)
            .with_context(|| format!("Failed to read {}", path.display()))?;
        toml::from_str(&content)
            .map(Some)
            .with_context(|| format!("Invalid config at {}", path.display()))
    }

    pub fn get_client_id(&self) -> Option<String> {
        std::env::var("SPOTIFY_CLIENT_ID")
            .ok()
            .filter(|s| !s.is_empty() && s != "your_client_id_here")
            .or_else(|| {
                self.spotify
                    .client_id
                    .as_ref()
                    .filter(|s| !s.is_empty() && s.as_str() != "your_client_id_here")
                    .cloned()
            })
    }

    /// Spotify is enabled by default; only disabled if explicitly set to false.
    pub fn soloist_backend(&self) -> bool {
        self.spotify.backend.as_deref() == Some("soloist")
    }

    pub fn soloist_device_name(&self) -> String {
        self.spotify
            .soloist_device_name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "isi-music".to_string())
    }

    pub fn spotify_enabled(&self) -> bool {
        self.spotify.enabled.unwrap_or(true)
    }

    pub fn get_musixmatch_api_key(&self) -> Option<String> {
        std::env::var("MUSIXMATCH_API_KEY")
            .ok()
            .or_else(|| self.musixmatch.musixmatch_api_key.clone())
    }

    pub fn show_cover_images(&self) -> bool {
        self.ui
            .show_cover_images
            .or(self.options.show_cover_images)
            .unwrap_or(true)
    }

    pub fn enable_lyrics(&self) -> bool {
        self.ui
            .enable_lyrics
            .or(self.options.enable_lyrics)
            .unwrap_or(true)
    }

    pub fn show_lyrics(&self) -> bool {
        self.ui
            .show_lyrics
            .or(self.options.show_lyrics)
            .unwrap_or(false)
    }

    pub fn show_visualizer(&self) -> bool {
        self.ui
            .show_visualizer
            .or(self.options.show_visualizer)
            .unwrap_or(true)
    }

    pub fn track_thumbnails(&self) -> bool {
        self.ui
            .track_thumbnails
            .or(self.options.track_thumbnails)
            .unwrap_or(false)
    }

    pub fn compact_mode_default(&self) -> bool {
        self.ui
            .compact_mode_default
            .or(self.options.compact_mode_default)
            .unwrap_or(false)
    }

    pub fn show_breadcrumb(&self) -> bool {
        self.ui.show_breadcrumb.unwrap_or(false)
    }

    /// Autoplay is opt-in: disabled by default, enabled only if explicitly set.
    pub fn autoplay_enabled(&self) -> bool {
        self.ui.autoplay.or(self.options.autoplay).unwrap_or(false)
    }

    pub fn hot_reload(&self) -> bool {
        self.options.hot_reload.unwrap_or(true)
    }

    #[cfg(windows)]
    pub fn smtc_enabled(&self) -> bool {
        self.options.smtc_enabled.unwrap_or(true)
    }

    #[cfg(windows)]
    pub fn media_keys_enabled(&self) -> bool {
        self.options.media_keys_enabled.unwrap_or(true)
    }

    /// Copies values from the legacy `[options]` section into `[ui]` when `[ui]`
    /// was not explicitly set. This keeps existing user configs working.
    pub fn normalize(&mut self) {
        if self.ui.show_cover_images.is_none() {
            self.ui.show_cover_images = self.options.show_cover_images;
        }
        if self.ui.enable_lyrics.is_none() {
            self.ui.enable_lyrics = self.options.enable_lyrics;
        }
        if self.ui.show_lyrics.is_none() {
            self.ui.show_lyrics = self.options.show_lyrics;
        }
        if self.ui.show_visualizer.is_none() {
            self.ui.show_visualizer = self.options.show_visualizer;
        }
        if self.ui.default_layout.is_none() {
            self.ui.default_layout = self.options.default_layout.clone();
        }
        if self.ui.compact_mode_default.is_none() {
            self.ui.compact_mode_default = self.options.compact_mode_default;
        }
        if self.ui.autoplay.is_none() {
            self.ui.autoplay = self.options.autoplay;
        }
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&config_path()?)
    }

    pub fn save_to(&self, path: &std::path::Path) -> Result<()> {
        let content = toml::to_string_pretty(self)?;
        write_atomic_private(path, &content)
    }
}

pub fn write_atomic(path: &std::path::Path, contents: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, contents).with_context(|| format!("Failed to write {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("Failed to replace {}", path.display()))?;
    Ok(())
}

/// Like `write_atomic`, but forces owner-only permissions (0600) on the
/// resulting file. Use for credentials and other secrets on disk.
pub fn write_atomic_private(path: &std::path::Path, contents: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .with_context(|| format!("Failed to write {}", tmp.display()))?;
        std::io::Write::write_all(&mut file, contents.as_bytes())
            .with_context(|| format!("Failed to write {}", tmp.display()))?;
    }
    #[cfg(not(unix))]
    std::fs::write(&tmp, contents).with_context(|| format!("Failed to write {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("Failed to replace {}", path.display()))?;
    // Post-rename chmod also repairs files written 0644 by older versions.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn config_path() -> Result<PathBuf> {
    let base = dirs::config_dir().context("Could not determine config directory")?;
    Ok(base.join("isi-music").join("config.toml"))
}

pub fn env_path() -> Result<PathBuf> {
    let base = dirs::config_dir().context("Could not determine config directory")?;
    Ok(base.join("isi-music").join(".env"))
}

/// Credentials live in the platform *data* directory (`~/.local/share` on
/// Linux), not cache: cache cleaners legitimately wipe `~/.cache` and would
/// silently log the user out. Files are written owner-only (0600) and the
/// directory itself is 0700.
fn credentials_dir() -> Result<PathBuf> {
    let base = dirs::data_local_dir()
        .or_else(dirs::data_dir)
        .or_else(|| dirs::home_dir().map(|h| h.join(".local").join("share")))
        .context("Could not determine data directory")?;
    let dir = base.join("isi-music");
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(dir)
}

/// Pre-migration directory (`~/.cache/isi-music`).
fn legacy_token_dir() -> Option<PathBuf> {
    dirs::cache_dir().map(|b| b.join("isi-music"))
}

fn load_credential_in(dir: &Path, legacy_dir: Option<&Path>, name: &str) -> Option<String> {
    let path = dir.join(name);
    if let Ok(contents) = std::fs::read_to_string(&path) {
        let trimmed = contents.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    // Legacy ~/.cache location: read it, move it to the data dir, remove the
    // old file so the secret doesn't linger in a wipeable directory.
    let legacy = legacy_dir?.join(name);
    let contents = std::fs::read_to_string(&legacy).ok()?;
    let trimmed = contents.trim();
    if trimmed.is_empty() {
        let _ = std::fs::remove_file(&legacy);
        return None;
    }
    if write_atomic_private(&path, trimmed).is_ok() {
        let _ = std::fs::remove_file(&legacy);
    }
    Some(trimmed.to_string())
}

fn load_credential(name: &str) -> Option<String> {
    let dir = credentials_dir().ok()?;
    load_credential_in(&dir, legacy_token_dir().as_deref(), name)
}

fn save_credential_in(dir: &Path, legacy_dir: Option<&Path>, name: &str, value: &str) -> bool {
    let path = dir.join(name);
    if let Err(e) = write_atomic_private(&path, value) {
        tracing::warn!("failed to persist {name} to {}: {e}", path.display());
        return false;
    }
    if let Some(legacy_dir) = legacy_dir {
        let legacy = legacy_dir.join(name);
        // On Windows, data_local_dir and cache_dir resolve to the same
        // directory; removing the "legacy" path would delete the file just
        // written.
        if legacy != path {
            let _ = std::fs::remove_file(legacy);
        }
    }
    true
}

fn save_credential(name: &str, value: &str) -> bool {
    match credentials_dir() {
        Ok(dir) => save_credential_in(&dir, legacy_token_dir().as_deref(), name, value),
        Err(e) => {
            tracing::warn!("cannot resolve credentials dir, {name} not saved: {e:#}");
            false
        }
    }
}

fn clear_credential_in(dir: &Path, legacy_dir: Option<&Path>, name: &str) {
    let _ = std::fs::remove_file(dir.join(name));
    if let Some(legacy_dir) = legacy_dir {
        let _ = std::fs::remove_file(legacy_dir.join(name));
    }
}

fn clear_credential(name: &str) {
    match credentials_dir() {
        Ok(dir) => clear_credential_in(&dir, legacy_token_dir().as_deref(), name),
        Err(_) => {
            if let Some(legacy_dir) = legacy_token_dir() {
                let _ = std::fs::remove_file(legacy_dir.join(name));
            }
        }
    }
}

pub fn save_refresh_token(rt: &str) -> bool {
    save_credential("refresh_token", rt)
}

pub fn load_refresh_token() -> Option<String> {
    load_credential("refresh_token")
}

pub fn clear_refresh_token() {
    clear_credential("refresh_token");
}

pub fn save_streaming_refresh_token(rt: &str) -> bool {
    save_credential("streaming_refresh_token", rt)
}

pub fn load_streaming_refresh_token() -> Option<String> {
    load_credential("streaming_refresh_token")
}

pub fn clear_streaming_refresh_token() {
    clear_credential("streaming_refresh_token");
}

/// Last.fm session key: LASTFM_SESSION_KEY env var > credential store (0600).
/// The legacy config.toml `[lastfm] session_key` is migrated by callers.
pub fn load_lastfm_session_key() -> Option<String> {
    std::env::var("LASTFM_SESSION_KEY")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| load_credential("lastfm_session_key"))
}

pub fn save_lastfm_session_key(session_key: &str) -> bool {
    save_credential("lastfm_session_key", session_key)
}

pub fn clear_lastfm_session_key() {
    clear_credential("lastfm_session_key");
}

pub fn get_local_db_path() -> String {
    if let Some(mut path) = dirs::data_dir() {
        // Old versions used "isi_music" (underscore) — migrate to the hyphenated name
        let legacy = path.join("isi_music");
        path.push("isi-music");
        if legacy.exists() && !path.exists() {
            let _ = std::fs::rename(&legacy, &path);
        }

        if let Err(e) = std::fs::create_dir_all(&path) {
            eprintln!("Failed to create directory: {e}");
            return "local_files.db".into();
        }

        path.push("library.db");
        return path.to_string_lossy().to_string();
    }

    "local_files.db".into()
}

pub fn volume_path() -> Result<PathBuf> {
    let base = dirs::cache_dir().context("Could not determine cache directory")?;
    let dir = base.join("isi-music");
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join("volume"))
}

pub fn load_volume() -> u8 {
    volume_path()
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| s.trim().parse::<u8>().ok())
        .map(|v| v.min(100))
        .unwrap_or(100)
}

pub fn save_volume(volume: u8) {
    if let Ok(p) = volume_path()
        && let Err(e) = write_atomic(&p, &volume.to_string())
    {
        tracing::warn!("failed to persist volume to {}: {e}", p.display());
    }
}

pub fn log_path() -> Result<PathBuf> {
    let base = dirs::cache_dir().context("Could not determine cache directory")?;
    let dir = base.join("isi-music");
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join("isi-music.log"))
}

pub fn lyrics_cache_dir() -> Result<PathBuf> {
    let base = dirs::cache_dir().context("Could not determine cache directory")?;
    let dir = base.join("isi-music").join("lyrics");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn waveform_cache_dir() -> Result<PathBuf> {
    let base = dirs::cache_dir().context("Could not determine cache directory")?;
    let dir = base.join("isi-music").join("waveforms");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn show_lyrics_defaults_to_false() {
        assert!(!AppConfig::default().show_lyrics());
    }

    #[test]
    fn show_lyrics_reads_ui_then_options() {
        let mut cfg = AppConfig::default();
        cfg.options.show_lyrics = Some(true);
        assert!(cfg.show_lyrics());

        cfg.ui.show_lyrics = Some(false);
        assert!(!cfg.show_lyrics());
    }

    #[test]
    fn normalize_copies_options_show_lyrics_into_ui() {
        let mut cfg = AppConfig::default();
        cfg.options.show_lyrics = Some(true);
        cfg.normalize();
        assert_eq!(cfg.ui.show_lyrics, Some(true));
    }

    #[test]
    fn save_to_writes_config_and_leaves_no_temp_file() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        let mut cfg = AppConfig::default();
        cfg.local.music_dir = Some("/music".to_string());

        cfg.save_to(&path).unwrap();

        assert!(path.exists());
        assert!(!dir.path().join("config.tmp").exists());
        let loaded: AppConfig = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(loaded.local.music_dir.as_deref(), Some("/music"));
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_private_forces_owner_only_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("refresh_token");

        write_atomic_private(&path, "secret").unwrap();
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);

        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_atomic_private(&path, "secret2").unwrap();
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "secret2");
    }

    #[test]
    fn credential_migrates_from_legacy_cache() {
        let data = tempfile::TempDir::new().unwrap();
        let cache = tempfile::TempDir::new().unwrap();
        let legacy = cache.path().join("tok");
        std::fs::write(&legacy, "legtok").unwrap();

        assert_eq!(
            load_credential_in(data.path(), Some(cache.path()), "tok").as_deref(),
            Some("legtok")
        );
        assert!(!legacy.exists());
        assert_eq!(
            std::fs::read_to_string(data.path().join("tok")).unwrap(),
            "legtok"
        );
    }

    #[test]
    fn credential_roundtrip_and_clear() {
        let data = tempfile::TempDir::new().unwrap();
        save_credential_in(data.path(), None, "tok", "tok123");
        assert_eq!(
            load_credential_in(data.path(), None, "tok").as_deref(),
            Some("tok123")
        );
        clear_credential_in(data.path(), None, "tok");
        assert_eq!(load_credential_in(data.path(), None, "tok"), None);
    }

    #[test]
    fn save_credential_keeps_file_when_legacy_dir_is_same_dir() {
        let data = tempfile::TempDir::new().unwrap();

        assert!(save_credential_in(
            data.path(),
            Some(data.path()),
            "tok",
            "tok123"
        ));

        assert_eq!(
            std::fs::read_to_string(data.path().join("tok")).unwrap(),
            "tok123"
        );
    }

    #[test]
    fn clear_credential_removes_both_locations() {
        let data = tempfile::TempDir::new().unwrap();
        let cache = tempfile::TempDir::new().unwrap();
        std::fs::write(data.path().join("tok"), "new").unwrap();
        std::fs::write(cache.path().join("tok"), "old").unwrap();
        clear_credential_in(data.path(), Some(cache.path()), "tok");
        assert!(!data.path().join("tok").exists());
        assert!(!cache.path().join("tok").exists());
    }

    #[test]
    fn save_to_replaces_existing_config_atomically() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "[local]\nmusic_dir = \"/old\"\n").unwrap();

        let mut cfg = AppConfig::default();
        cfg.local.music_dir = Some("/new".to_string());
        cfg.save_to(&path).unwrap();

        let loaded: AppConfig = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(loaded.local.music_dir.as_deref(), Some("/new"));
    }
}
