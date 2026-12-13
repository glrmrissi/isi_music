use chrono::Utc;

use crate::App;
use crate::utils::debug_overlay::LogLevel;

impl App {
    pub(super) fn dispatch_like_track(&mut self) {
        if self.current_track_uri.starts_with("file://") {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Liking local tracks is not supported".to_string(),
            ));
            return;
        }
        if !self.spotify_enabled {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Spotify is disabled in config.toml".to_string(),
            ));
            return;
        }
        if !self
            .spotify
            .authenticated
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            self.state.status_msg = Some(crate::ui::StatusMsg::error(
                "Spotify not connected - press t > Account > Spotify to connect".to_string(),
            ));
        } else if self.current_track_uri.is_empty() {
            self.debug_overlay.log(
                LogLevel::Warn,
                "LikeTrack: no current track URI".to_string(),
            );
            self.state.status_msg =
                Some(crate::ui::StatusMsg::info("No track to like".to_string()));
        } else {
            self.state.status_msg = Some(crate::ui::StatusMsg::info("Liking...".to_string()));
            let uri = self.current_track_uri.clone();
            if !uri.starts_with("spotify:") {
                self.state.status_msg = Some(crate::ui::StatusMsg::error(
                    "Like failed: invalid URI".to_string(),
                ));
                return;
            }
            let is_episode = uri.starts_with("spotify:episode:");
            let new_track = crate::spotify::TrackSummary {
                name: self.state.playback.title.clone(),
                artist: self.state.playback.artist.clone(),
                album: self.state.playback.album.clone(),
                duration_ms: self.state.playback.duration_ms,
                uri: uri.clone(),
                cover_path: self.state.playback.cover_path.clone(),
                thumb_url: None,
                added_at: None,
            };
            let spotify = std::sync::Arc::clone(&self.spotify);
            let tx = self.app_event_tx.clone();
            tokio::spawn(async move {
                let result = match spotify.get_access_token().await {
                    Ok(Some(token)) => {
                        crate::spotify::save_uri_http(&spotify.http, &token, &uri).await
                    }
                    Ok(None) => Err(anyhow::anyhow!("no token")),
                    Err(e) => Err(e),
                };
                let library_cache = spotify.library_cache.clone();
                let _ = tx.send(crate::app::deferred::AppEvent::apply(
                    move |app| match result {
                        Ok(_) => {
                            app.state.status_msg = Some(crate::ui::StatusMsg::info(
                                if is_episode {
                                    "Saved to Your Episodes"
                                } else {
                                    "Liked"
                                }
                                .to_string(),
                            ));
                            if is_episode {
                                return;
                            }
                            if app.state.active_playlist_id.as_deref() == Some("liked_songs") {
                                app.state.tracks.insert(0, new_track.clone());
                                app.state.tracks_offset += 1;
                                app.state.tracks_total += 1;
                                app.state.rebuild_sort_indices();
                            }
                            let added_at = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
                            tokio::task::spawn_blocking(move || {
                                library_cache.insert_liked_track(&added_at, &new_track);
                            });
                            tracing::info!("LikeTrack: saved successfully");
                        }
                        Err(e) => {
                            app.state.status_msg =
                                Some(crate::ui::StatusMsg::error(format!("Like failed: {e}")));
                            tracing::error!("LikeTrack failed: {e}");
                        }
                    },
                ));
            });
        }
    }

    pub(super) fn dispatch_copy_track_link(&mut self) {
        let url = self
            .current_track_uri
            .strip_prefix("spotify:track:")
            .map(|id| format!("https://open.spotify.com/track/{id}"))
            .or_else(|| {
                self.current_track_uri
                    .strip_prefix("spotify:episode:")
                    .map(|id| format!("https://open.spotify.com/episode/{id}"))
            })
            .unwrap_or_default();
        if url.is_empty() {
            self.state.status_msg =
                Some(crate::ui::StatusMsg::info("No track playing".to_string()));
            self.debug_overlay
                .log(LogLevel::Warn, "CopyTrackLink: no track playing");
            return;
        }
        let tx = self.app_event_tx.clone();
        tokio::task::spawn_blocking(move || {
            let ok = clipboard_copy(&url);
            let _ = tx.send(crate::app::deferred::AppEvent::apply(move |app| {
                if ok {
                    app.state.status_msg =
                        Some(crate::ui::StatusMsg::info(format!("Link copied: {url}")));
                    app.debug_overlay
                        .log(LogLevel::Info, format!("CopyTrackLink: copied {url}"));
                } else {
                    app.state.status_msg = Some(crate::ui::StatusMsg::error(
                        "Copy failed: install wl-copy/xclip/xsel".to_string(),
                    ));
                    app.debug_overlay.log(
                        LogLevel::Error,
                        "CopyTrackLink: all clipboard methods failed".to_string(),
                    );
                }
            }));
        });
    }

    pub(super) fn dispatch_remove_from_playlist(&mut self) {
        if !self.spotify_enabled {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Spotify is disabled in config.toml".to_string(),
            ));
        } else if !self
            .spotify
            .authenticated
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            self.state.status_msg = Some(crate::ui::StatusMsg::error(
                "Spotify not connected - press t > Account > Spotify to connect".to_string(),
            ));
        } else {
            let is_playlist = self
                .state
                .active_playlist_uri
                .as_deref()
                .map(|u| u.starts_with("spotify:playlist:"))
                .unwrap_or(false);

            if is_playlist {
                if self.state.focus != crate::ui::Focus::Tracks {
                    self.state.status_msg = Some(crate::ui::StatusMsg::info(
                        "Focus the tracks list to remove a track".to_string(),
                    ));
                    return;
                }
                let track = self.state.track_list.selected().and_then(|display_idx| {
                    let actual_idx = self.state.sorted_track_indices.get(display_idx)?;
                    self.state
                        .tracks
                        .get(*actual_idx)
                        .map(|t| (t.uri.clone(), t.name.clone()))
                });

                let (track_uri, track_name, playlist_id) =
                    match (track, &self.state.active_playlist_id.clone()) {
                        (Some((uri, name)), Some(pid)) => (uri, name, pid.clone()),
                        _ => {
                            self.state.status_msg =
                                Some(crate::ui::StatusMsg::info("No track selected".to_string()));
                            return;
                        }
                    };

                self.state.confirm = Some(
                    crate::ui::ConfirmDialog::new(
                        format!("Remove \"{track_name}\" from this playlist?"),
                        crate::ui::ConfirmAction::RemoveFromPlaylist,
                    )
                    .with_target_id(playlist_id)
                    .with_track_uri(track_uri),
                );
            } else if self.current_track_uri.is_empty() {
                self.state.status_msg =
                    Some(crate::ui::StatusMsg::info("No track playing".to_string()));
            } else {
                // Not a playlist — check if track is liked
                let uri = self.current_track_uri.clone();
                if !uri.starts_with("spotify:") {
                    self.state.status_msg =
                        Some(crate::ui::StatusMsg::error("Invalid track".to_string()));
                    return;
                }

                self.state.status_msg = Some(crate::ui::StatusMsg::info("Checking...".to_string()));
                let spotify = std::sync::Arc::clone(&self.spotify);
                let tx = self.app_event_tx.clone();
                tokio::spawn(async move {
                    match spotify.check_uri_saved(&uri).await {
                        Ok(true) => {
                            let Ok(Some(token)) = spotify.get_access_token().await else {
                                let _ = tx.send(crate::app::deferred::AppEvent::apply(|app| {
                                    app.state.status_msg = Some(crate::ui::StatusMsg::error(
                                        "Unlike failed: no token".to_string(),
                                    ));
                                }));
                                return;
                            };
                            let result =
                                crate::spotify::remove_uri_http(&spotify.http, &token, &uri).await;
                            let _ = tx.send(crate::app::deferred::AppEvent::apply(move |app| {
                                match result {
                                    Ok(_) => {
                                        app.state.status_msg =
                                            Some(crate::ui::StatusMsg::info("Unliked".to_string()));
                                        if matches!(
                                            app.state.active_playlist_id.as_deref(),
                                            Some("liked_songs") | Some("saved_episodes")
                                        ) && let Some(pos) =
                                            app.state.tracks.iter().position(|t| t.uri == uri)
                                        {
                                            app.state.tracks.remove(pos);
                                            app.state.tracks_offset =
                                                app.state.tracks_offset.saturating_sub(1);
                                            app.state.tracks_total =
                                                app.state.tracks_total.saturating_sub(1);
                                            app.state.rebuild_sort_indices();
                                        }
                                        let library_cache = app.spotify.library_cache.clone();
                                        let uri = uri.clone();
                                        tokio::task::spawn_blocking(move || {
                                            library_cache.delete_liked_track(&uri);
                                        });
                                        tracing::info!("UnlikeTrack: removed from library");
                                    }
                                    Err(e) => {
                                        app.state.status_msg = Some(crate::ui::StatusMsg::error(
                                            format!("Unlike failed: {e}"),
                                        ));
                                    }
                                }
                            }));
                        }
                        Ok(false) => {
                            let _ = tx.send(crate::app::deferred::AppEvent::apply(|app| {
                                app.state.status_msg = Some(crate::ui::StatusMsg::info(
                                    "Track is not liked".to_string(),
                                ));
                            }));
                        }
                        Err(e) => {
                            let _ = tx.send(crate::app::deferred::AppEvent::apply(move |app| {
                                app.state.status_msg =
                                    Some(crate::ui::StatusMsg::error(format!("Check failed: {e}")));
                            }));
                        }
                    }
                });
            }
        }
    }

    pub(super) fn confirm_remove_from_playlist(
        &mut self,
        playlist_id: Option<String>,
        track_uri: Option<String>,
    ) {
        let (Some(playlist_id), Some(track_uri)) = (playlist_id, track_uri) else {
            return;
        };
        self.state.status_msg = Some(crate::ui::StatusMsg::info(
            "Removing from playlist...".to_string(),
        ));
        let spotify = std::sync::Arc::clone(&self.spotify);
        let tx = self.app_event_tx.clone();
        tokio::spawn(async move {
            let result = spotify
                .remove_tracks_from_playlist(&playlist_id, std::slice::from_ref(&track_uri))
                .await;
            let _ = tx.send(crate::app::deferred::AppEvent::apply(
                move |app| match result {
                    Ok(_) => {
                        if let Some(pos) = app.state.tracks.iter().position(|t| t.uri == track_uri)
                        {
                            app.state.tracks.remove(pos);
                            app.state.tracks_offset = app.state.tracks_offset.saturating_sub(1);
                        }
                        app.state.tracks_total = app.state.tracks_total.saturating_sub(1);
                        app.state.rebuild_sort_indices();
                        for pl in &mut app.state.playlists {
                            if Some(&pl.id) == app.state.active_playlist_id.as_ref() {
                                pl.total_tracks = pl.total_tracks.saturating_sub(1);
                            }
                        }
                        app.state.status_msg = Some(crate::ui::StatusMsg::info(
                            "Removed from playlist".to_string(),
                        ));
                        app.spotify
                            .library_cache
                            .delete_key_pattern(&format!("playlist:{}:%", playlist_id));
                    }
                    Err(e) => {
                        app.state.status_msg =
                            Some(crate::ui::StatusMsg::error(format!("Remove failed: {e}")));
                    }
                },
            ));
        });
    }

    pub(crate) fn handle_remote_play_error(
        &mut self,
        e: &anyhow::Error,
        player_error: Option<&str>,
    ) {
        if self.report_remote_play_error(e, player_error) && !self.player_mgr.session_reconnecting {
            self.player_mgr.session_reconnecting = true;
            self.reconnect_player();
        }
    }

    pub(crate) fn remote_toggle_playback(&mut self, player_error: Option<String>) {
        let spotify = std::sync::Arc::clone(&self.spotify);
        let tx = self.app_event_tx.clone();
        tokio::spawn(async move {
            let result = spotify.toggle_playback().await;
            let _ = tx.send(crate::app::deferred::AppEvent::apply(move |app| {
                app.report_remote_control_result(result, player_error);
            }));
        });
    }

    pub(crate) fn remote_next_track(&mut self, player_error: Option<String>) {
        let spotify = std::sync::Arc::clone(&self.spotify);
        let tx = self.app_event_tx.clone();
        tokio::spawn(async move {
            let result = spotify.next_track().await;
            let _ = tx.send(crate::app::deferred::AppEvent::apply(move |app| {
                app.report_remote_control_result(result, player_error);
            }));
        });
    }

    pub(crate) fn remote_prev_track(&mut self, player_error: Option<String>) {
        let spotify = std::sync::Arc::clone(&self.spotify);
        let tx = self.app_event_tx.clone();
        tokio::spawn(async move {
            let result = spotify.prev_track().await;
            let _ = tx.send(crate::app::deferred::AppEvent::apply(move |app| {
                app.report_remote_control_result(result, player_error);
            }));
        });
    }

    pub(crate) fn report_remote_control_result(
        &mut self,
        result: anyhow::Result<()>,
        player_error: Option<String>,
    ) {
        match result {
            Ok(()) if player_error.is_some() => {
                self.state.status_msg = Some(crate::ui::StatusMsg::info(
                    "Playback command sent to an active Spotify Connect device".to_string(),
                ));
            }
            Err(e) => self.handle_remote_play_error(&e, player_error.as_deref()),
            _ => {}
        }
    }

    pub(crate) fn report_remote_play_error(
        &mut self,
        e: &anyhow::Error,
        player_error: Option<&str>,
    ) -> bool {
        let err_str = e.to_string();
        if err_str.contains("SPOTIFY_UNAUTHORIZED") || err_str.contains("401") {
            tracing::warn!("Got 401 - triggering reconnect");
            self.state.status_msg = Some(crate::ui::StatusMsg::error(
                "Authorization expired, reconnecting...".to_string(),
            ));
            true
        } else if err_str.contains("no_active_device") || err_str.contains("No active device") {
            let status = "Spotify Connect has no active device";
            self.state.status_msg = Some(crate::ui::StatusMsg::error(match player_error {
                Some(player_error) => format!("{player_error}; {status}"),
                None => "No active Spotify device — streaming player unavailable or start Spotify on a device"
                    .to_string(),
            }));
            false
        } else {
            self.state.status_msg = Some(crate::ui::StatusMsg::error(match player_error {
                Some(player_error) => format!("{player_error}; remote playback failed: {e}"),
                None => format!("Error: {e}"),
            }));
            false
        }
    }
}

#[cfg(target_os = "linux")]
fn copy_via_command(cmd: &str, args: &[&str], text: &str) -> bool {
    use std::io::Write;
    let mut child = match std::process::Command::new(cmd)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return false,
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

/// Emit the OSC 52 escape so terminals with clipboard support (foot, kitty,
/// wezterm, tmux with set-clipboard, many ssh setups) can copy without any
/// external tool.
#[cfg(target_os = "linux")]
fn copy_via_osc52(text: &str) -> bool {
    use base64::Engine as _;
    use std::io::Write;
    let b64 = base64::engine::general_purpose::STANDARD.encode(text);
    std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/tty")
        .and_then(|mut tty| write!(tty, "\x1b]52;c;{b64}\x07").and_then(|()| tty.flush()))
        .is_ok()
}

pub(crate) fn clipboard_copy(text: &str) -> bool {
    #[cfg(target_os = "linux")]
    {
        // Native tools first: under XWayland, arboard's X11 path can report
        // success while the selection never reaches the Wayland clipboard.
        let tools: &[(&str, &[&str])] = if std::env::var("WAYLAND_DISPLAY").is_ok() {
            &[
                ("wl-copy", &[]),
                ("xclip", &["-selection", "clipboard"]),
                ("xsel", &["--clipboard", "--input"]),
            ]
        } else {
            &[
                ("xclip", &["-selection", "clipboard"]),
                ("xsel", &["--clipboard", "--input"]),
                ("wl-copy", &[]),
            ]
        };
        for (cmd, args) in tools {
            if copy_via_command(cmd, args, text) {
                return true;
            }
        }
        if copy_via_osc52(text) {
            return true;
        }
    }
    match arboard::Clipboard::new() {
        Ok(mut cb) => cb.set_text(text).is_ok(),
        Err(_) => false,
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn copy_via_command_pipes_text_to_wl_copy() {
        if std::env::var("WAYLAND_DISPLAY").is_err()
            || std::process::Command::new("wl-copy")
                .arg("--version")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| !s.success())
                .unwrap_or(true)
        {
            return;
        }
        let payload = format!("isi-music-test-{}", std::process::id());
        assert!(copy_via_command("wl-copy", &[], &payload));
    }
}
