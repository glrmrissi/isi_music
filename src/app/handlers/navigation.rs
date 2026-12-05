use std::sync::Arc;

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
