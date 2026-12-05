use crossterm::event::{KeyCode, KeyModifiers};
use tracing::warn;

use crate::App;
use crate::app::deferred::AppEvent;

impl App {
    pub fn handle_add_to_playlist_key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        if modifiers.contains(KeyModifiers::CONTROL) && matches!(code, KeyCode::Char('c')) {
            self.should_quit = true;
            return;
        }
        if modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return;
        }
        match code {
            KeyCode::Up | KeyCode::Char('k') => {
                let len = self.state.add_to_playlist_entries.len() + 1;
                let i = self.state.add_to_playlist_list.selected().unwrap_or(0);
                let next = if i == 0 { len - 1 } else { i - 1 };
                self.state.add_to_playlist_list.select(Some(next));
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let len = self.state.add_to_playlist_entries.len() + 1;
                let i = self.state.add_to_playlist_list.selected().unwrap_or(0);
                let next = if i >= len - 1 { 0 } else { i + 1 };
                self.state.add_to_playlist_list.select(Some(next));
            }
            KeyCode::Enter => {
                self.add_to_playlist_confirm();
            }
            KeyCode::Esc => {
                self.state.add_to_playlist_mode = false;
                self.state.status_msg = Some(crate::ui::StatusMsg::info("Cancelled".to_string()));
            }
            _ => {}
        }
    }

    pub fn handle_command_mode_key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        if modifiers.contains(KeyModifiers::CONTROL) && matches!(code, KeyCode::Char('c')) {
            self.should_quit = true;
            return;
        }
        match code {
            KeyCode::Enter => {
                let cmd = self.state.command_buffer.trim().to_string();
                if cmd.is_empty() {
                    self.state.command_mode = false;
                    self.state.command_buffer.clear();
                    return;
                }
                let has_legacy_args = cmd.split_whitespace().next().is_some_and(|w| {
                    matches!(
                        w,
                        "play" | "open" | "ap" | "addtoplaylist" | "newplaylist" | "createplaylist"
                    )
                }) && cmd.split_whitespace().count() > 1;
                if has_legacy_args {
                    self.state.command_mode = false;
                    self.state.command_buffer.clear();
                    self.handle_command(&cmd);
                    return;
                }
                let filtered = crate::ui::palette::filter_entries(&self.state.command_buffer);
                let selected = filtered
                    .get(self.state.palette_selected)
                    .map(|(idx, _)| *idx);
                match selected {
                    Some(idx) => {
                        let entry = &crate::ui::palette::entries()[idx];
                        if let Some(action) = entry.action {
                            self.state.command_mode = false;
                            self.state.command_buffer.clear();
                            self.dispatch(action);
                        } else if let Some(prefix) = entry.prefix {
                            self.state.command_buffer = prefix.to_string();
                            self.state.palette_selected = 0;
                        }
                    }
                    None => {
                        self.state.command_mode = false;
                        self.state.command_buffer.clear();
                        self.handle_command(&cmd);
                    }
                }
            }
            KeyCode::Esc => {
                self.state.command_mode = false;
                self.state.command_buffer.clear();
                self.state.status_msg = Some(crate::ui::StatusMsg::info("Cancelled".to_string()));
            }
            KeyCode::Up => {
                let len = crate::ui::palette::filter_entries(&self.state.command_buffer).len();
                if len > 0 {
                    let i = self.state.palette_selected;
                    self.state.palette_selected = if i == 0 { len - 1 } else { i - 1 };
                }
            }
            KeyCode::Down => {
                let len = crate::ui::palette::filter_entries(&self.state.command_buffer).len();
                if len > 0 {
                    let i = self.state.palette_selected;
                    self.state.palette_selected = if i >= len - 1 { 0 } else { i + 1 };
                }
            }
            KeyCode::Backspace => {
                self.state.command_buffer.pop();
                self.state.palette_selected = 0;
            }
            KeyCode::Char(c)
                if c.is_ascii()
                    && !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.state.command_buffer.push(c);
                self.state.palette_selected = 0;
            }
            _ => {}
        }
    }

    pub fn handle_command(&mut self, cmd: &str) {
        let parts: Vec<&str> = cmd.split_whitespace().collect();
        if parts.is_empty() {
            return;
        }
        match parts[0] {
            "play" | "open" => {
                let input = parts[1..].join(" ");
                if let Some((content_type, id)) = self.extract_spotify_content(&input) {
                    self.play_spotify_content(&content_type, &id);
                } else {
                    self.state.status_msg = Some(crate::ui::StatusMsg::info(
                        "Could not extract valid Spotify ID/URI from input".to_string(),
                    ));
                }
            }
            "ap" | "addtoplaylist" => {
                let name = parts[1..].join(" ");
                self.add_current_track_to_playlist_by_name(&name);
            }
            "newplaylist" | "createplaylist" => {
                let name = parts[1..].join(" ");
                if name.is_empty() {
                    self.state.status_msg = Some(crate::ui::StatusMsg::info(
                        "Usage: newplaylist <name>".to_string(),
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
                        "Spotify not connected - press t > Account > Spotify to connect"
                            .to_string(),
                    ));
                    return;
                }
                let spotify = std::sync::Arc::clone(&self.spotify);
                let tx = self.app_event_tx.clone();
                tokio::spawn(async move {
                    let result = spotify.create_playlist(&name, false, None).await;
                    match result {
                        Ok(p) => {
                            let created_name = p.name.clone();
                            let refreshed = match spotify.fetch_playlists().await {
                                Ok(p) => Some(p),
                                Err(e) => {
                                    warn!("Playlist refresh after create failed: {e:#}");
                                    None
                                }
                            };
                            let _ = tx.send(AppEvent::apply(move |app| {
                                if let Some(playlists) = refreshed {
                                    app.state.playlists = playlists;
                                }
                                app.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                                    "Created playlist '{created_name}'"
                                )));
                            }));
                        }
                        Err(e) => {
                            let msg = format!("Failed: {e}");
                            let _ = tx.send(AppEvent::apply(move |app| {
                                app.state.status_msg =
                                    Some(crate::ui::StatusMsg::error(msg.clone()));
                            }));
                        }
                    }
                });
            }
            _ => {
                if let Some((content_type, id)) = self.extract_spotify_content(cmd) {
                    self.play_spotify_content(&content_type, &id);
                } else {
                    self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                        "Unknown command: {}",
                        parts[0]
                    )));
                }
            }
        }
    }

    fn add_current_track_to_playlist_by_name(&mut self, name: &str) {
        let lower = name.to_lowercase();
        let playlist = self
            .state
            .playlists
            .iter()
            .find(|p| p.name.to_lowercase().contains(&lower));
        let Some(playlist) = playlist else {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                "No playlist found matching '{name}'"
            )));
            return;
        };
        if playlist.uri.starts_with("local:folder:") {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Cannot add to a local folder".to_string(),
            ));
            return;
        }
        let playlist_id = playlist.id.clone();
        let playlist_name = playlist.name.clone();
        let uri = self.current_track_uri.clone();
        if uri.is_empty() {
            self.state.status_msg =
                Some(crate::ui::StatusMsg::info("No track playing".to_string()));
            return;
        }
        let spotify = std::sync::Arc::clone(&self.spotify);
        let tx = self.app_event_tx.clone();
        tokio::spawn(async move {
            let result = spotify
                .add_tracks_to_playlist(&playlist_id, std::slice::from_ref(&uri), None)
                .await;
            let _ = tx.send(AppEvent::apply(move |app| match result {
                Ok(_) => {
                    app.spotify
                        .library_cache
                        .delete_key_pattern(&format!("playlist:{playlist_id}:%"));
                    app.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                        "Added to '{playlist_name}'"
                    )));
                }
                Err(e) => {
                    app.state.status_msg =
                        Some(crate::ui::StatusMsg::error(format!("Failed: {e}")));
                }
            }));
        });
    }

    fn add_to_playlist_confirm(&mut self) {
        let idx = match self.state.add_to_playlist_list.selected() {
            Some(i) => i,
            None => return,
        };
        self.state.add_to_playlist_mode = false;

        if idx == self.state.add_to_playlist_entries.len() {
            // "Create new playlist" option selected
            self.state.command_mode = true;
            self.state.command_buffer = "newplaylist ".to_string();
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Enter playlist name:".to_string(),
            ));
            return;
        }

        let uri = self.current_track_uri.clone();
        if uri.is_empty() {
            self.state.status_msg =
                Some(crate::ui::StatusMsg::info("No track playing".to_string()));
            return;
        }

        let Some(entry_uri) = self
            .state
            .add_to_playlist_entries
            .get(idx)
            .map(|e| e.uri.clone())
        else {
            return;
        };
        let Some(playlist) = self
            .state
            .playlists
            .iter()
            .find(|p| p.uri == entry_uri)
            .cloned()
        else {
            self.state.status_msg = Some(crate::ui::StatusMsg::error(
                "Playlist no longer exists - refresh and try again".to_string(),
            ));
            return;
        };
        if playlist.uri.starts_with("local:folder:") {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Cannot add to a local folder".to_string(),
            ));
            return;
        }
        let spotify = std::sync::Arc::clone(&self.spotify);
        let tx = self.app_event_tx.clone();
        tokio::spawn(async move {
            let result = spotify
                .add_tracks_to_playlist(&playlist.id, std::slice::from_ref(&uri), None)
                .await;
            let playlist_name = playlist.name.clone();
            let playlist_id = playlist.id.clone();
            let _ = tx.send(AppEvent::apply(move |app| match result {
                Ok(_) => {
                    app.spotify
                        .library_cache
                        .delete_key_pattern(&format!("playlist:{playlist_id}:%"));
                    app.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                        "Added to '{playlist_name}'"
                    )));
                }
                Err(e) => {
                    app.state.status_msg =
                        Some(crate::ui::StatusMsg::error(format!("Failed: {e}")));
                }
            }));
        });
    }
}
