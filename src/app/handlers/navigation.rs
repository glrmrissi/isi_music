use std::sync::Arc;

use crossterm::event::{KeyCode, KeyModifiers};
use tracing::warn;

use crate::App;
use crate::app::deferred::AppEvent;
use crate::spotify::{SpotifyClient, TrackSummary};

enum JumpOutcome {
    Playlist {
        id: String,
        uri: String,
        name: String,
        result: Result<(Vec<TrackSummary>, u32), String>,
    },
    Album(String, Result<(Vec<TrackSummary>, u32), String>),
    Artist {
        id: String,
        name: String,
        result: Result<(Vec<TrackSummary>, u32), String>,
    },
    Show {
        id: String,
        result: Result<(Vec<TrackSummary>, u32), String>,
    },
    Liked(Result<(Vec<TrackSummary>, u32), String>),
}

async fn liked_jump_outcome(spotify: &Arc<SpotifyClient>) -> JumpOutcome {
    let result = spotify.sync_liked_tracks().await.map_err(|e| e.to_string());
    JumpOutcome::Liked(result)
}

impl App {
    fn resolve_jump_target(&self) -> Option<(String, String)> {
        if let Some(sr) = &self.state.search_results
            && sr.panel == crate::ui::SearchPanel::Tracks
            && let Some(track) = sr.track_list.selected().and_then(|idx| sr.tracks.get(idx))
        {
            return Some((track.uri.clone(), track.name.clone()));
        }
        if self.state.active_content == crate::ui::ActiveContent::Tracks
            && let Some(track) = self.state.track_list.selected().and_then(|display_idx| {
                if self.state.sorted_track_indices.is_empty() {
                    return self.state.tracks.get(display_idx);
                }
                let actual_idx = self.state.sorted_track_indices.get(display_idx)?;
                self.state.tracks.get(*actual_idx)
            })
        {
            return Some((track.uri.clone(), track.name.clone()));
        }
        if !self.current_track_uri.is_empty() {
            return Some((
                self.current_track_uri.clone(),
                self.state.playback.title.clone(),
            ));
        }
        None
    }

    pub(super) fn try_reopen_jump_menu(&mut self) -> bool {
        let matches_context = match (&self.state.last_jump, &self.state.jump_result_context) {
            (Some(_), Some(ctx)) => self.state.active_playlist_uri.as_deref() == Some(ctx.as_str()),
            _ => false,
        };
        if !matches_context {
            return false;
        }
        self.state.jump_menu = self.state.last_jump.clone();
        true
    }

    pub(super) fn open_jump_menu(&mut self) {
        let Some((uri, name)) = self.resolve_jump_target() else {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "No track to jump from".to_string(),
            ));
            return;
        };
        if !uri.starts_with("spotify:track:") {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Jump is only available for Spotify tracks".to_string(),
            ));
            return;
        }
        self.state.jump_menu = Some(crate::ui::JumpMenu::new(uri, name));
    }

    pub(super) fn handle_jump_menu_key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        if modifiers.contains(KeyModifiers::CONTROL) && matches!(code, KeyCode::Char('c')) {
            self.should_quit = true;
            return;
        }
        match code {
            KeyCode::Up
            | KeyCode::Char('k')
            | KeyCode::Down
            | KeyCode::Char('j')
            | KeyCode::Left
            | KeyCode::Char('h')
            | KeyCode::Right
            | KeyCode::Char('l') => {
                if let Some(menu) = &mut self.state.jump_menu {
                    menu.album_selected = !menu.album_selected;
                }
            }
            KeyCode::Enter => {
                let to_album = self
                    .state
                    .jump_menu
                    .as_ref()
                    .is_some_and(|m| m.album_selected);
                self.execute_jump(to_album);
            }
            KeyCode::Esc | KeyCode::Char('q') => {
                self.state.jump_menu = None;
            }
            _ => {}
        }
    }

    fn execute_jump(&mut self, to_album: bool) {
        use crate::app::fetcher::FetchResult;
        let Some(menu) = self.state.jump_menu.take() else {
            return;
        };
        self.state.last_jump = Some(menu.clone());
        self.state.jump_result_context = None;
        let track_id = menu
            .track_uri
            .trim_start_matches("spotify:track:")
            .to_string();
        self.fetcher.cancel_all_pending(&mut self.state);
        self.state.loading = true;
        let destination = if to_album { "album" } else { "artist" };
        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
            "Loading {destination} for {}…",
            menu.track_name
        )));
        let spotify = Arc::clone(&self.spotify);
        let events = self.app_event_tx.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.fetcher.pending_fetch = Some(rx);
        tokio::spawn(async move {
            let ctx = match spotify.fetch_track_context(&track_id).await {
                Ok(ctx) => ctx,
                Err(e) => {
                    let msg = e.to_string();
                    if to_album {
                        let _ = tx.send(FetchResult::AlbumTracks(
                            Err(msg),
                            String::new(),
                            String::new(),
                        ));
                    } else {
                        let _ = tx.send(FetchResult::ArtistTracks(Err(msg)));
                    }
                    return;
                }
            };
            if to_album {
                let album_uri = format!("spotify:album:{}", ctx.album_id);
                let album_ctx = format!("album:{album_uri}");
                let _ = events.send(AppEvent::apply(move |app| {
                    app.state.jump_result_context = Some(album_ctx);
                }));
                let result = spotify
                    .fetch_album_tracks(&ctx.album_id, 0)
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(FetchResult::AlbumTracks(result, ctx.album_id, album_uri));
            } else {
                let artist_id = ctx.artist_id.clone();
                let artist_name = ctx.artist_name.clone();
                let _ = events.send(AppEvent::apply(move |app| {
                    app.state.push_nav();
                    app.state.jump_result_context = Some(format!("artist:{artist_id}"));
                    app.state.active_artist_name = Some(artist_name.clone());
                    app.state.active_playlist_uri = Some(format!("artist:{artist_id}"));
                    app.state.active_playlist_id = Some(format!("artist:{artist_id}"));
                }));
                let result = spotify
                    .fetch_artist_tracks(&ctx.artist_name, 0)
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(FetchResult::ArtistTracks(result));
            }
        });
    }

    pub(super) fn jump_to_playing(&mut self) {
        let playing_title = self.state.playback.title.clone();
        let playing_artist = self.state.playback.artist.clone();
        let playing_uri = self.current_track_uri.clone();
        let is_local = self.state.playback.is_local;

        if playing_title.is_empty() && playing_uri.is_empty() {
            self.state.status_msg =
                Some(crate::ui::StatusMsg::info("No track playing".to_string()));
            return;
        }

        // Match function: try URI first, then title+artist fallback
        let matches = |t: &crate::spotify::TrackSummary| -> bool {
            if !playing_uri.is_empty() && t.uri == playing_uri {
                return true;
            }
            t.name == playing_title && (playing_artist.is_empty() || t.artist == playing_artist)
        };

        // First try the current view
        if let Some(target_vi) = self.find_track_in_current_view(&matches) {
            self.select_track_in_view(target_vi, is_local);
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Jumped to playing track".to_string(),
            ));
            return;
        }

        // Not in current view — try to load the source context
        if is_local {
            // Switch to Local Files and try there
            self.state.search_results = None;
            self.state.active_content = crate::ui::ActiveContent::LocalFiles;
            self.state.active_playlist_uri = Some("local_files".to_string());
            self.state.active_playlist_id = Some("local_files".to_string());
            if let Some(target_vi) = self.find_track_in_current_view(&matches) {
                self.select_track_in_view(target_vi, true);
                self.state.status_msg = Some(crate::ui::StatusMsg::info(
                    "Jumped to playing track".to_string(),
                ));
                return;
            }
        } else if self
            .spotify
            .authenticated
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            self.state.status_msg = Some(crate::ui::StatusMsg::info("Searching...".to_string()));
            self.needs_redraw = true;

            let ctx_hint = self.state.playback.context_uri.clone();
            let playlist_hint = ctx_hint
                .as_deref()
                .filter(|c| c.starts_with("spotify:playlist:"))
                .and_then(|ctx| {
                    self.state
                        .playlists
                        .iter()
                        .find(|p| p.uri == ctx || p.id == ctx)
                        .map(|p| (p.id.clone(), p.uri.clone(), p.name.clone()))
                });
            let show_name_hint = ctx_hint
                .as_deref()
                .and_then(|c| c.strip_prefix("spotify:show:"))
                .and_then(|id| {
                    self.state
                        .shows
                        .iter()
                        .find(|s| s.id == id)
                        .map(|s| s.name.clone())
                });

            let spotify = Arc::clone(&self.spotify);
            let tx = self.app_event_tx.clone();
            let (p_uri, p_title, p_artist) = (
                playing_uri.clone(),
                playing_title.clone(),
                playing_artist.clone(),
            );
            tokio::spawn(async move {
                let ctx = match ctx_hint {
                    Some(c) => Some(c),
                    None => match spotify.fetch_playback().await {
                        Ok(pb) => pb.context_uri,
                        Err(e) => {
                            warn!("jump_to_playing: playback context fetch failed: {e:#}");
                            None
                        }
                    },
                };

                let outcome = match ctx.as_deref() {
                    Some(c) if c.starts_with("spotify:playlist:") => match playlist_hint {
                        Some((id, uri, name)) => {
                            let result = spotify
                                .fetch_playlist_tracks(&id, 0)
                                .await
                                .map(|(tracks, total, _)| (tracks, total))
                                .map_err(|e| e.to_string());
                            JumpOutcome::Playlist {
                                id,
                                uri,
                                name,
                                result,
                            }
                        }
                        None => liked_jump_outcome(&spotify).await,
                    },
                    Some(c) if c.starts_with("spotify:album:") => {
                        let album_id = c.strip_prefix("spotify:album:").unwrap_or(c);
                        JumpOutcome::Album(
                            album_id.to_string(),
                            spotify
                                .fetch_album_tracks(album_id, 0)
                                .await
                                .map_err(|e| e.to_string()),
                        )
                    }
                    Some(c) if c.starts_with("spotify:artist:") => {
                        let artist_id = c.strip_prefix("spotify:artist:").unwrap_or(c);
                        match spotify.fetch_artist_name(artist_id).await {
                            Some(name) => {
                                let result = spotify
                                    .fetch_artist_tracks(&name, 0)
                                    .await
                                    .map_err(|e| e.to_string());
                                JumpOutcome::Artist {
                                    id: artist_id.to_string(),
                                    name,
                                    result,
                                }
                            }
                            None => liked_jump_outcome(&spotify).await,
                        }
                    }
                    Some(c) if c.starts_with("spotify:show:") => {
                        let show_id = c.strip_prefix("spotify:show:").unwrap_or(c);
                        let name = match show_name_hint.filter(|n| !n.is_empty()) {
                            Some(n) => n,
                            None => spotify.fetch_show_name(show_id).await.unwrap_or_default(),
                        };
                        JumpOutcome::Show {
                            id: show_id.to_string(),
                            result: spotify
                                .fetch_show_episodes(show_id, &name, 0)
                                .await
                                .map_err(|e| e.to_string()),
                        }
                    }
                    _ => liked_jump_outcome(&spotify).await,
                };

                let _ = tx.send(AppEvent::apply(move |app| {
                    app.apply_jump_outcome(outcome, p_uri, p_title, p_artist);
                }));
            });
            return;
        }

        self.state.status_msg = Some(crate::ui::StatusMsg::info(
            "Playing track not found".to_string(),
        ));
    }

    fn apply_jump_outcome(
        &mut self,
        outcome: JumpOutcome,
        playing_uri: String,
        playing_title: String,
        playing_artist: String,
    ) {
        let matches = |t: &crate::spotify::TrackSummary| -> bool {
            if !playing_uri.is_empty() && t.uri == playing_uri {
                return true;
            }
            t.name == playing_title && (playing_artist.is_empty() || t.artist == playing_artist)
        };

        match outcome {
            JumpOutcome::Playlist {
                id,
                uri,
                name,
                result,
            } => {
                self.state.active_playlist_uri = Some(uri);
                self.state.active_playlist_id = Some(id);
                self.state.active_content = crate::ui::ActiveContent::Tracks;
                self.state.search_results = None;
                match result {
                    Ok((tracks, total)) => {
                        self.state.status_msg =
                            Some(crate::ui::StatusMsg::info(format!("Loaded: {name}")));
                        self.load_tracks_for_jump(tracks, total, &matches);
                    }
                    Err(e) => {
                        self.state.status_msg =
                            Some(crate::ui::StatusMsg::error(format!("Error: {e}")));
                    }
                }
            }
            JumpOutcome::Album(id, result) => {
                self.state.active_playlist_uri = Some(format!("album:{id}"));
                self.state.active_playlist_id = Some(format!("album:{id}"));
                self.state.active_content = crate::ui::ActiveContent::Tracks;
                self.state.search_results = None;
                match result {
                    Ok((tracks, total)) => self.load_tracks_for_jump(tracks, total, &matches),
                    Err(e) => {
                        self.state.status_msg =
                            Some(crate::ui::StatusMsg::error(format!("Error: {e}")));
                    }
                }
            }
            JumpOutcome::Artist { id, name, result } => {
                self.state.active_content = crate::ui::ActiveContent::Tracks;
                self.state.active_artist_name = Some(name);
                self.state.active_playlist_uri = Some(format!("artist:{id}"));
                self.state.active_playlist_id = Some(format!("artist:{id}"));
                self.state.search_results = None;
                match result {
                    Ok((tracks, total)) => self.load_tracks_for_jump(tracks, total, &matches),
                    Err(e) => {
                        self.state.status_msg =
                            Some(crate::ui::StatusMsg::error(format!("Error: {e}")));
                    }
                }
            }
            JumpOutcome::Show { id, result } => {
                self.state.active_content = crate::ui::ActiveContent::Tracks;
                self.state.active_playlist_uri = Some(format!("show:{id}"));
                self.state.active_playlist_id = Some(format!("show:{id}"));
                self.state.search_results = None;
                match result {
                    Ok((tracks, total)) => self.load_tracks_for_jump(tracks, total, &matches),
                    Err(e) => {
                        self.state.status_msg =
                            Some(crate::ui::StatusMsg::error(format!("Error: {e}")));
                    }
                }
            }
            JumpOutcome::Liked(result) => {
                self.state.active_content = crate::ui::ActiveContent::Tracks;
                self.state.active_playlist_uri = Some("liked_songs".to_string());
                self.state.active_playlist_id = Some("liked_songs".to_string());
                self.state.search_results = None;
                match result {
                    Ok((tracks, total)) => self.load_tracks_for_jump(tracks, total, &matches),
                    Err(e) => {
                        self.state.status_msg =
                            Some(crate::ui::StatusMsg::error(format!("Error: {e}")));
                    }
                }
            }
        }
        self.needs_redraw = true;
    }

    fn load_tracks_for_jump(
        &mut self,
        tracks: Vec<crate::spotify::TrackSummary>,
        total: u32,
        matches: &impl Fn(&crate::spotify::TrackSummary) -> bool,
    ) {
        let tracks_len = tracks.len();
        self.state.tracks = tracks;
        self.state.tracks_total = total;
        self.state.tracks_offset = tracks_len as u32;
        self.state.tracks_api_offset = tracks_len as u32;
        self.state.rebuild_sort_indices();
        self.state.track_list.select(Some(0));
        self.needs_redraw = true;

        if let Some(target_real) = self.state.tracks.iter().position(matches)
            && let Some(target_vi) = self
                .state
                .sorted_track_indices
                .iter()
                .position(|&r| r == target_real)
        {
            self.select_track_in_view(target_vi, false);
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Jumped to playing track".to_string(),
            ));
        }
    }

    fn find_track_in_current_view(
        &self,
        matches: &impl Fn(&crate::spotify::TrackSummary) -> bool,
    ) -> Option<usize> {
        if self.state.active_content == crate::ui::ActiveContent::LocalFiles {
            (0..self.state.sorted_track_indices.len()).find(|&vi| {
                let real_vi = self.state.sorted_track_indices[vi];
                self.state
                    .local_tree
                    .get_visible(real_vi)
                    .and_then(|n| n.track())
                    .map(matches)
                    .unwrap_or(false)
            })
        } else {
            let target_real = self.state.tracks.iter().position(matches);
            target_real.and_then(|real| {
                self.state
                    .sorted_track_indices
                    .iter()
                    .position(|&r| r == real)
            })
        }
    }

    fn select_track_in_view(&mut self, target_vi: usize, is_local: bool) {
        if is_local || self.state.active_content == crate::ui::ActiveContent::LocalFiles {
            self.state.local_tree_list.select(Some(target_vi));
            *self.state.local_tree_list.offset_mut() = target_vi.saturating_sub(5);
        } else {
            self.state.track_list.select(Some(target_vi));
            *self.state.track_list.offset_mut() = target_vi.saturating_sub(5);
        }
        self.state.focus = crate::ui::Focus::Tracks;
        self.needs_redraw = true;
    }
}
