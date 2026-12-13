use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::oneshot;

use crate::App;
use crate::app::FetchResult;
use crate::spotify::{PlaylistSummary, TrackSummary};
use crate::ui::{ActiveContent, Focus, LocalNode};

const LOCAL_FOLDER_URI_PREFIX: &str = "local:folder:";
const AUDIO_EXTENSIONS: &[&str] = &["mp3", "flac", "ogg", "wav", "aiff", "opus"];

pub fn scan_local_files(dir: &Path) -> Vec<LocalNode> {
    scan_local_files_with_cancel(dir, || false).unwrap_or_default()
}

fn scan_local_files_with_cancel(
    dir: &Path,
    mut is_cancelled: impl FnMut() -> bool,
) -> Option<Vec<LocalNode>> {
    if is_cancelled() {
        return None;
    }
    let extensions = AUDIO_EXTENSIONS;
    let db_path = crate::config::get_local_db_path();
    let conn = match rusqlite::Connection::open(&db_path) {
        Ok(c) => Some(c),
        Err(e) => {
            tracing::warn!("local scan cache disabled, cannot open {db_path}: {e}");
            None
        }
    };
    if let Some(ref c) = conn {
        let _ = c.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000; PRAGMA wal_autocheckpoint=1000;",
        );
        let _ = c.execute(
            "CREATE TABLE IF NOT EXISTS tracks (
                id INTEGER PRIMARY KEY,
                path TEXT NOT NULL UNIQUE,
                title TEXT,
                artist TEXT,
                album TEXT,
                duration_ms INTEGER,
                cover_path TEXT
            )",
            [],
        );
    }

    let mut nodes = Vec::new();
    let mut visited = std::collections::HashSet::new();
    let transaction_started = conn
        .as_ref()
        .is_some_and(|c| c.execute_batch("BEGIN TRANSACTION;").is_ok());
    let complete = scan_dir(
        dir,
        0,
        &mut nodes,
        extensions,
        &conn,
        &mut is_cancelled,
        &mut visited,
    );
    if !complete || is_cancelled() {
        if transaction_started && let Some(conn) = &conn {
            let _ = conn.execute_batch("ROLLBACK;");
        }
        return None;
    }
    if transaction_started && let Some(conn) = &conn {
        let _ = conn.execute_batch("COMMIT;");
    }
    Some(nodes)
}

/// Hard bound on directory recursion depth. Together with the `visited`
/// canonical-path set this prevents symlink cycles (e.g. `a -> ..` or
/// `a -> b -> a`) from recursing forever and overflowing the stack.
const MAX_SCAN_DEPTH: usize = 128;

fn mark_visited(dir: &Path, visited: &mut std::collections::HashSet<PathBuf>) -> bool {
    let key = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    visited.insert(key)
}

fn scan_dir(
    dir: &Path,
    depth: usize,
    nodes: &mut Vec<LocalNode>,
    extensions: &[&str],
    conn: &Option<rusqlite::Connection>,
    is_cancelled: &mut impl FnMut() -> bool,
    visited: &mut std::collections::HashSet<PathBuf>,
) -> bool {
    if is_cancelled() {
        return false;
    }
    if depth > MAX_SCAN_DEPTH || !mark_visited(dir, visited) {
        return true;
    }
    let mut subdirs: Vec<PathBuf> = Vec::new();
    let mut files: Vec<PathBuf> = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return true;
    };
    let mut entries_vec = Vec::new();
    for entry in entries {
        if is_cancelled() {
            return false;
        }
        let Ok(entry) = entry else {
            continue;
        };
        entries_vec.push(entry.path());
    }
    entries_vec.sort();
    for path in entries_vec {
        if is_cancelled() {
            return false;
        }
        if path.is_dir() {
            subdirs.push(path);
        } else if path.is_file() {
            let ext_ok = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| extensions.contains(&e.to_lowercase().as_str()))
                .unwrap_or(false);
            if ext_ok {
                files.push(path);
            }
        }
    }

    for subdir in subdirs {
        if is_cancelled() {
            return false;
        }
        let name = subdir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Unknown")
            .to_string();
        let folder_idx = nodes.len();
        nodes.push(LocalNode::Folder {
            name,
            depth,
            expanded: true,
            children_count: 0,
        });
        let before = nodes.len();
        if !scan_dir(
            &subdir,
            depth + 1,
            nodes,
            extensions,
            conn,
            is_cancelled,
            visited,
        ) {
            return false;
        }
        let added = nodes.len() - before;
        if let LocalNode::Folder { children_count, .. } = &mut nodes[folder_idx] {
            *children_count = added;
        }
        if added == 0 {
            nodes.pop();
        }
    }

    for path in files {
        if is_cancelled() {
            return false;
        }
        let uri = format!("file://{}", path.display());
        let path_str = path.to_str().unwrap_or_default();
        nodes.push(LocalNode::Track {
            track: build_track_from_path(&path, &uri, path_str, conn),
            depth,
        });
    }
    true
}

impl App {
    pub fn handle_library_item(&mut self, idx: usize) -> bool {
        if !self.spotify_enabled {
            // Spotify is disabled, only "Local Files" exists in the library
            self.load_local_files();
            return false;
        }
        if idx != 5
            && !self
                .spotify
                .authenticated
                .load(std::sync::atomic::Ordering::Relaxed)
        {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Spotify not connected - only Local Files available. Press t > Account > Spotify to connect"
                    .to_string(),
            ));
            return false;
        }
        match idx {
            0 => {
                self.state.push_nav();
                self.fetcher.cancel_all_pending(&mut self.state);
                self.state.status_msg = Some(crate::ui::StatusMsg::info(
                    "Loading Liked Songs…".to_string(),
                ));
                self.state.loading = true;
                self.state.active_playlist_uri = Some("liked_songs".to_string());
                self.state.active_playlist_id = Some("liked_songs".to_string());
                let spotify = Arc::clone(&self.spotify);
                let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
                self.fetcher.stream_rx = Some(rx);
                crate::app::fetcher::spawn_stream(tx, move |tx| async move {
                    spotify.stream_liked_tracks(tx).await
                });
            }
            1 => {
                self.state.push_nav();
                self.fetcher.cancel_all_pending(&mut self.state);
                self.state.status_msg = Some(crate::ui::StatusMsg::info(
                    "Loading saved albums…".to_string(),
                ));
                self.state.loading = true;
                self.state.active_playlist_uri = None;
                self.state.active_playlist_id = None;
                let spotify = Arc::clone(&self.spotify);
                let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
                self.fetcher.stream_rx = Some(rx);
                crate::app::fetcher::spawn_stream(tx, move |tx| async move {
                    spotify.stream_saved_albums(tx).await
                });
            }
            2 => {
                self.state.push_nav();
                self.fetcher.cancel_all_pending(&mut self.state);
                self.state.status_msg = Some(crate::ui::StatusMsg::info(
                    "Loading followed artists…".to_string(),
                ));
                self.state.loading = true;
                self.state.active_playlist_uri = None;
                self.state.active_playlist_id = None;
                let spotify = Arc::clone(&self.spotify);
                let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
                self.fetcher.stream_rx = Some(rx);
                crate::app::fetcher::spawn_stream(tx, move |tx| async move {
                    spotify.stream_followed_artists(tx).await
                });
            }
            3 => {
                self.state.push_nav();
                self.fetcher.cancel_all_pending(&mut self.state);
                self.state.status_msg = Some(crate::ui::StatusMsg::info(
                    "Loading saved shows…".to_string(),
                ));
                self.state.loading = true;
                self.state.active_playlist_uri = None;
                self.state.active_playlist_id = None;
                let spotify = Arc::clone(&self.spotify);
                let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
                self.fetcher.stream_rx = Some(rx);
                crate::app::fetcher::spawn_stream(tx, move |tx| async move {
                    spotify.stream_saved_shows(tx).await
                });
            }
            4 => {
                self.state.push_nav();
                self.fetcher.cancel_all_pending(&mut self.state);
                self.state.status_msg = Some(crate::ui::StatusMsg::info(
                    "Loading saved episodes…".to_string(),
                ));
                self.state.loading = true;
                self.state.active_playlist_uri = Some("saved_episodes".to_string());
                self.state.active_playlist_id = Some("saved_episodes".to_string());
                let spotify = Arc::clone(&self.spotify);
                let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
                self.fetcher.stream_rx = Some(rx);
                crate::app::fetcher::spawn_stream(tx, move |tx| async move {
                    spotify.stream_saved_episodes(tx).await
                });
            }
            5 => {
                self.load_local_files();
            }
            _ => {}
        }
        false
    }

    pub fn handle_playlist_item(&mut self, idx: usize) -> bool {
        let playlist = match self.state.playlists.get(idx) {
            Some(p) => p.clone(),
            None => return false,
        };

        if playlist.uri.starts_with(LOCAL_FOLDER_URI_PREFIX) {
            self.load_local_folder(&playlist);
            return false;
        }

        self.state.push_nav();
        self.fetcher.cancel_all_pending(&mut self.state);
        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
            "Loading {}…",
            playlist.name
        )));
        self.state.loading = true;
        self.state.active_playlist_uri = Some(playlist.uri.clone());
        self.state.active_playlist_id = Some(playlist.id.clone());
        let spotify = Arc::clone(&self.spotify);
        let playlist_id = playlist.id;
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.fetcher.stream_rx = Some(rx);
        crate::app::fetcher::spawn_stream(tx, move |tx| async move {
            spotify.stream_playlist_tracks(&playlist_id, tx).await
        });
        false
    }

    pub fn load_local_folder(&mut self, playlist: &PlaylistSummary) {
        self.state.push_nav();
        self.fetcher.cancel_all_pending(&mut self.state);
        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
            "Loading {}…",
            playlist.name
        )));
        self.state.loading = true;
        self.state.active_playlist_uri = Some(playlist.uri.clone());
        self.state.active_playlist_id = Some(playlist.id.clone());

        let folder_path = playlist.id.clone();
        let (tx, rx) = oneshot::channel();
        self.fetcher.pending_fetch = Some(rx);

        tokio::task::spawn_blocking(move || {
            let result =
                scan_folder_tracks_flat(Path::new(&folder_path)).map_err(|e| e.to_string());
            let _ = tx.send(FetchResult::LocalFolderTracks(result));
        });
    }

    pub fn load_local_files(&mut self) {
        let cfg = crate::config::AppConfig::load().unwrap_or_default();
        let raw_dir = match cfg.local.music_dir {
            Some(d) => d,
            None => {
                let path = crate::config::config_path()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|_| "config.toml".to_string());
                self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                    "Set [local] music_dir in {}",
                    path
                )));
                return;
            }
        };

        let dir = if raw_dir.starts_with('~') {
            if let Some(home) = dirs::home_dir() {
                home.join(&raw_dir[2..])
            } else {
                std::path::PathBuf::from(&raw_dir)
            }
        } else {
            std::path::PathBuf::from(&raw_dir)
        };

        if !dir.exists() {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                "Directory not found: {}",
                dir.display()
            )));
            return;
        }
        if self.fetcher.local_scan_rx.is_some() {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "A local file scan is already running".to_string(),
            ));
            return;
        }
        let Some(scan_guard) = self.fetcher.try_start_local_scan() else {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "A local file scan is already running".to_string(),
            ));
            return;
        };

        self.state.push_nav();
        self.state.status_msg = Some(crate::ui::StatusMsg::info(
            "Loading local files...".to_string(),
        ));
        self.state.active_content = ActiveContent::LocalFiles;
        self.state.focus = Focus::Tracks;

        let (tx, rx) = oneshot::channel();
        self.fetcher.local_scan_rx = Some(rx);

        tokio::task::spawn_blocking(move || {
            let nodes = scan_local_files_with_cancel(&dir, || scan_guard.is_cancelled());
            drop(scan_guard);
            if let Some(nodes) = nodes {
                let _ = tx.send(nodes);
            }
        });
    }

    pub fn poll_local_scan(&mut self) {
        let rx = match &mut self.fetcher.local_scan_rx {
            Some(r) => r,
            None => return,
        };

        match rx.try_recv() {
            Ok(nodes) => {
                self.fetcher.local_scan_rx = None;

                let track_count = nodes.iter().filter(|n| !n.is_folder()).count();
                let tree = crate::ui::LocalFileTree::new(nodes);
                let vis_len = tree.visible_len();

                self.state.tracks = tree.all_tracks_flat();
                self.state.tracks_total = track_count as u32;
                self.state.tracks_offset = track_count as u32;
                self.state.tracks_api_offset = track_count as u32;
                self.state.local_tree = tree;
                self.state
                    .local_tree_list
                    .select(if vis_len == 0 { None } else { Some(0) });
                self.state.active_playlist_uri = Some("local_files".to_string());
                self.state.active_playlist_id = Some("local_files".to_string());

                self.state.apply_quick_filter();

                self.fetcher.local_scan_total = track_count;

                if let Some(q) = self.fetcher.pending_local_search.take() {
                    self.finish_local_search(&q);
                    return;
                }

                if track_count == 0 {
                    self.state.status_msg = Some(crate::ui::StatusMsg::info(
                        "No audio files found".to_string(),
                    ));
                } else {
                    self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                        "{track_count} local tracks loaded"
                    )));
                }
                self.needs_redraw = true;
            }
            Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                self.fetcher.local_scan_rx = None;
                self.state.loading = false;
                self.state.status_msg =
                    Some(crate::ui::StatusMsg::error("Local scan failed".to_string()));
                self.needs_redraw = true;
                if let Some(q) = self.fetcher.pending_local_search.take() {
                    self.finish_local_search(&q);
                }
            }
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {}
        }
    }
}

fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| AUDIO_EXTENSIONS.contains(&e.to_lowercase().as_str()))
        .unwrap_or(false)
}

fn count_audio_files_recursive(
    dir: &Path,
    depth: usize,
    visited: &mut std::collections::HashSet<PathBuf>,
) -> u32 {
    if depth > MAX_SCAN_DEPTH || !mark_visited(dir, visited) {
        return 0;
    }
    let mut count = 0u32;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                count += count_audio_files_recursive(&path, depth + 1, visited);
            } else if is_audio_file(&path) {
                count += 1;
            }
        }
    }
    count
}

pub fn resolve_music_dir(cfg: &crate::config::AppConfig) -> Option<PathBuf> {
    let raw_dir = cfg.local.music_dir.as_ref()?;
    let dir = if raw_dir.starts_with('~') {
        dirs::home_dir()
            .map(|home| home.join(&raw_dir[2..]))
            .unwrap_or_else(|| PathBuf::from(&raw_dir))
    } else {
        PathBuf::from(&raw_dir)
    };
    if dir.exists() { Some(dir) } else { None }
}

pub fn scan_local_folder_playlists(music_dir: &Path) -> Vec<PlaylistSummary> {
    let mut playlists = Vec::new();
    let mut subdirs: Vec<PathBuf> = Vec::new();
    let mut root_files = 0u32;

    if let Ok(entries) = std::fs::read_dir(music_dir) {
        let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            if path.is_dir() {
                subdirs.push(path);
            } else if is_audio_file(&path) {
                root_files += 1;
            }
        }
    }

    if root_files > 0 {
        playlists.push(PlaylistSummary {
            id: music_dir.to_string_lossy().to_string(),
            name: music_dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Music")
                .to_string(),
            uri: format!("{LOCAL_FOLDER_URI_PREFIX}{}", music_dir.display()),
            total_tracks: root_files,
            art_url: None,
        });
    }

    for subdir in subdirs {
        let mut visited = std::collections::HashSet::new();
        let count = count_audio_files_recursive(&subdir, 0, &mut visited);
        if count == 0 {
            continue;
        }
        playlists.push(PlaylistSummary {
            id: subdir.to_string_lossy().to_string(),
            name: subdir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Unknown")
                .to_string(),
            uri: format!("{LOCAL_FOLDER_URI_PREFIX}{}", subdir.display()),
            total_tracks: count,
            art_url: None,
        });
    }
    playlists
}

pub fn scan_folder_tracks_flat(folder: &Path) -> anyhow::Result<Vec<TrackSummary>> {
    let db_path = crate::config::get_local_db_path();
    let conn = rusqlite::Connection::open(&db_path).ok().inspect(|c| {
        let _ = c.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;",
        );
        let _ = c.execute(
            "CREATE TABLE IF NOT EXISTS tracks (
                    id INTEGER PRIMARY KEY,
                    path TEXT NOT NULL UNIQUE,
                    title TEXT,
                    artist TEXT,
                    album TEXT,
                    duration_ms INTEGER,
                    cover_path TEXT
                )",
            [],
        );
    });

    let mut tracks = Vec::new();
    let mut visited = std::collections::HashSet::new();
    collect_tracks_recursive(folder, 0, &mut tracks, &conn, &mut visited);
    Ok(tracks)
}

fn collect_tracks_recursive(
    dir: &Path,
    depth: usize,
    tracks: &mut Vec<TrackSummary>,
    conn: &Option<rusqlite::Connection>,
    visited: &mut std::collections::HashSet<PathBuf>,
) {
    if depth > MAX_SCAN_DEPTH || !mark_visited(dir, visited) {
        return;
    }
    let mut subdirs: Vec<PathBuf> = Vec::new();
    let mut files: Vec<PathBuf> = Vec::new();

    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            if path.is_dir() {
                subdirs.push(path);
            } else if is_audio_file(&path) {
                files.push(path);
            }
        }
    }

    for subdir in subdirs {
        collect_tracks_recursive(&subdir, depth + 1, tracks, conn, visited);
    }
    for path in files {
        let uri = format!("file://{}", path.display());
        let path_str = path.to_str().unwrap_or_default();
        tracks.push(build_track_from_path(&path, &uri, path_str, conn));
    }
}

fn cached_track_cover_available(track: &TrackSummary) -> bool {
    track
        .cover_path
        .as_deref()
        .is_none_or(|cover_path| Path::new(cover_path).exists())
}

fn build_track_from_path(
    path: &Path,
    uri: &str,
    path_str: &str,
    conn: &Option<rusqlite::Connection>,
) -> TrackSummary {
    if let Some(c) = conn {
        let cached = c
            .query_row(
                "SELECT title, artist, album, duration_ms, cover_path FROM tracks WHERE path = ?1",
                [path_str],
                |row| {
                    Ok(TrackSummary {
                        name: crate::app::metadata::sanitize_control_chars(
                            &row.get::<_, String>(0)?,
                        )
                        .into_owned(),
                        artist: crate::app::metadata::sanitize_control_chars(
                            &row.get::<_, String>(1)?,
                        )
                        .into_owned(),
                        album: crate::app::metadata::sanitize_control_chars(
                            &row.get::<_, String>(2)?,
                        )
                        .into_owned(),
                        duration_ms: row.get::<_, i64>(3)? as u64,
                        uri: uri.to_string(),
                        cover_path: row.get(4).ok(),
                        thumb_url: None,
                        added_at: None,
                    })
                },
            )
            .ok();
        if let Some(t) = cached
            && cached_track_cover_available(&t)
        {
            return t;
        }
    }

    let (name, artist, album, duration_ms, cover_art) =
        crate::app::metadata::read_audio_metadata(path);

    let cover_path = cover_art.and_then(|art_bytes| {
        let hash = format!("{:x}", md5::compute(&art_bytes));
        let cache_dir = dirs::cache_dir()
            .map(|d| d.join("isi-music/covers"))
            .unwrap_or_else(|| std::env::temp_dir().join("isi-music/covers"));
        std::fs::create_dir_all(&cache_dir).ok().and_then(|_| {
            let cover_file = cache_dir.join(format!("{}.jpg", hash));
            std::fs::write(&cover_file, &art_bytes)
                .ok()
                .and_then(|_| cover_file.to_str().map(|s| s.to_string()))
        })
    });

    if let Some(c) = conn {
        let _ = c.execute(
            "INSERT OR REPLACE INTO tracks (path, title, artist, album, duration_ms, cover_path)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                path_str,
                crate::app::metadata::sanitize_control_chars(&name),
                crate::app::metadata::sanitize_control_chars(&artist),
                crate::app::metadata::sanitize_control_chars(&album),
                duration_ms as i64,
                cover_path,
            ],
        );
    }

    TrackSummary {
        name,
        artist,
        album,
        duration_ms,
        uri: uri.to_string(),
        cover_path,
        thumb_url: None,
        added_at: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_regression_local_scan_stops_when_cancelled_during_directory_read() {
        let dir = tempfile::TempDir::new().unwrap();
        for name in ["a.mp3", "b.mp3", "c.mp3"] {
            std::fs::write(dir.path().join(name), b"fixture").unwrap();
        }
        let mut nodes = Vec::new();
        let conn = None;
        let mut checks = 0;
        let mut is_cancelled = || {
            checks += 1;
            checks == 3
        };

        let mut visited = std::collections::HashSet::new();
        let complete = scan_dir(
            dir.path(),
            0,
            &mut nodes,
            AUDIO_EXTENSIONS,
            &conn,
            &mut is_cancelled,
            &mut visited,
        );

        assert!(!complete);
        assert!(nodes.is_empty());
        assert_eq!(checks, 3);
    }

    #[cfg(unix)]
    #[test]
    fn local_scan_terminates_on_symlink_cycle() {
        let dir = tempfile::TempDir::new().unwrap();
        let sub = dir.path().join("music");
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(sub.join("song.mp3"), b"fixture").unwrap();
        // music/loop -> .. creates a cycle back to the temp dir root.
        std::os::unix::fs::symlink(dir.path(), sub.join("loop")).unwrap();

        let mut visited = std::collections::HashSet::new();
        let mut tracks = Vec::new();
        let conn = None;
        collect_tracks_recursive(dir.path(), 0, &mut tracks, &conn, &mut visited);
        assert_eq!(tracks.len(), 1);

        let mut visited = std::collections::HashSet::new();
        assert_eq!(count_audio_files_recursive(dir.path(), 0, &mut visited), 1);
    }

    #[test]
    fn resource_regression_missing_cached_cover_invalidates_track_metadata() {
        let dir = tempfile::TempDir::new().unwrap();
        let cover_path = dir.path().join("cover.jpg");
        std::fs::write(&cover_path, b"cover").unwrap();
        let mut track = TrackSummary {
            name: "Track".to_string(),
            artist: String::new(),
            album: String::new(),
            duration_ms: 0,
            uri: "file://track.mp3".to_string(),
            cover_path: Some(cover_path.to_string_lossy().into_owned()),
            thumb_url: None,
            added_at: None,
        };

        assert!(cached_track_cover_available(&track));
        std::fs::remove_file(&cover_path).unwrap();
        assert!(!cached_track_cover_available(&track));
        track.cover_path = None;
        assert!(cached_track_cover_available(&track));
    }
}
