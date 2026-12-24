use std::sync::Arc;
use tracing::warn;

use crate::App;
use crate::app::FetchResult;
use crate::ui::{ActiveContent, CompactItem, Focus};

impl App {
    pub(super) fn handle_enter(&mut self) {
        let mut needs_reconnect = false;

        if self.state.compact_effective && self.state.active_content == ActiveContent::None {
            if let Some(pos) = self.state.library_list.selected() {
                match self.state.compact_item_at(pos) {
                    Some(CompactItem::LibraryItem(idx))
                        if self.handle_library_item(idx)
                            && !self.player_mgr.session_reconnecting =>
                    {
                        self.player_mgr.session_reconnecting = true;
                        self.reconnect_player();
                    }
                    Some(CompactItem::PlaylistItem(idx))
                        if self.handle_playlist_item(idx)
                            && !self.player_mgr.session_reconnecting =>
                    {
                        self.player_mgr.session_reconnecting = true;
                        self.reconnect_player();
                    }
                    None => {}
                    _ => {}
                }
            }
            return;
        }

        match self.state.focus {
            Focus::Library => {
                let idx = match self.state.library_list.selected() {
                    Some(i) => i,
                    None => return,
                };
                if self.handle_library_item(idx) {
                    needs_reconnect = true;
                }
            }

            Focus::Playlists => {
                if let Some(idx) = self.state.playlist_list.selected()
                    && idx < self.state.playlists.len()
                    && self.handle_playlist_item(idx)
                {
                    needs_reconnect = true;
                }
            }

            Focus::Tracks => {
                if self.state.active_content == ActiveContent::None
                    && self.state.spotify_enabled
                    && !self.state.spotify_authenticated
                {
                    self.toggle_spotify_auth();
                    return;
                }
                match &self.state.active_content {
                    ActiveContent::Albums => {
                        if let Some(idx) = self.state.selected_album_index()
                            && let Some(album) = self.state.albums.get(idx)
                        {
                            let id = album.id.clone();
                            let name = album.name.clone();
                            self.state.push_nav();
                            self.fetcher.cancel_all_pending(&mut self.state);
                            self.state.status_msg =
                                Some(crate::ui::StatusMsg::info(format!("Loading {name}…")));
                            self.state.loading = true;
                            self.state.active_playlist_uri = Some(format!("album:{id}"));
                            self.state.active_playlist_id = Some(format!("album:{id}"));
                            let spotify = Arc::clone(&self.spotify);
                            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
                            self.fetcher.stream_rx = Some(rx);
                            crate::app::fetcher::spawn_stream(tx, move |tx| async move {
                                spotify.stream_album_tracks(&id, tx).await
                            });
                        }
                    }
                    ActiveContent::Artists => {
                        if let Some(idx) = self.state.selected_artist_index()
                            && let Some(artist) = self.state.artists.get(idx)
                        {
                            let id = artist.uri.trim_start_matches("spotify:artist:").to_string();
                            let name = artist.name.clone();
                            self.state.push_nav();
                            self.fetcher.cancel_all_pending(&mut self.state);
                            self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                                "Loading top tracks for {name}…"
                            )));
                            self.state.loading = true;
                            self.state.active_artist_name = Some(name.clone());
                            self.state.active_playlist_uri = Some(format!("artist:{id}"));
                            self.state.active_playlist_id = Some(format!("artist:{id}"));
                            let spotify = Arc::clone(&self.spotify);
                            let (tx, rx) = tokio::sync::oneshot::channel();
                            self.fetcher.pending_fetch = Some(rx);
                            tokio::spawn(async move {
                                let result = spotify
                                    .fetch_artist_tracks(&name, 0)
                                    .await
                                    .map_err(|e| e.to_string());
                                let _ = tx.send(FetchResult::ArtistTracks(result));
                            });
                        }
                    }
                    ActiveContent::Shows => {
                        if let Some(idx) = self.state.selected_show_index()
                            && let Some(show) = self.state.shows.get(idx)
                        {
                            let id = show.id.clone();
                            let name = show.name.clone();
                            self.state.push_nav();
                            self.fetcher.cancel_all_pending(&mut self.state);
                            self.state.status_msg =
                                Some(crate::ui::StatusMsg::info(format!("Loading {name}…")));
                            self.state.loading = true;
                            self.state.active_playlist_uri = Some(format!("show:{id}"));
                            self.state.active_playlist_id = Some(format!("show:{id}"));
                            let spotify = Arc::clone(&self.spotify);
                            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
                            self.fetcher.stream_rx = Some(rx);
                            crate::app::fetcher::spawn_stream(tx, move |tx| async move {
                                spotify.stream_show_episodes(&id, &name, tx).await
                            });
                        }
                    }
                    ActiveContent::LocalFiles => {
                        let vi = match self.state.local_tree_list.selected() {
                            Some(i) => i,
                            None => return,
                        };

                        let actual_vi = match self.state.sorted_track_indices.get(vi) {
                            Some(&idx) => idx,
                            None => return,
                        };
                        let node = match self.state.local_tree.get_visible(actual_vi) {
                            Some(n) => n.clone(),
                            None => return,
                        };
                        match node {
                            crate::ui::LocalNode::Folder { .. } => {
                                self.state.local_tree.toggle_folder(actual_vi);
                                self.state.apply_quick_filter();
                                let new_len = self.state.sorted_track_indices.len();
                                let new_pos = self
                                    .state
                                    .sorted_track_indices
                                    .iter()
                                    .position(|&idx| idx == actual_vi)
                                    .unwrap_or(0);
                                self.state
                                    .local_tree_list
                                    .select(Some(new_pos.min(new_len.saturating_sub(1))));
                            }
                            crate::ui::LocalNode::Track { track, .. } => {
                                let ordered: Vec<crate::spotify::TrackSummary> = self
                                    .state
                                    .sorted_track_indices
                                    .iter()
                                    .filter_map(|&vi| self.state.local_tree.get_visible(vi))
                                    .filter_map(|n| n.track().cloned())
                                    .collect();
                                let Some(start_idx) =
                                    ordered.iter().position(|t| t.uri == track.uri)
                                else {
                                    return;
                                };
                                self.act_play_local_queue(&ordered, start_idx);
                            }
                        }
                    }
                    ActiveContent::Tracks | ActiveContent::None => {
                        if let Some(display_idx) = self.state.selected_track_index() {
                            let actual_idx = match self.state.sorted_track_indices.get(display_idx)
                            {
                                Some(&idx) => idx,
                                None => return,
                            };

                            let is_local_track = self
                                .state
                                .tracks
                                .get(actual_idx)
                                .map(|t| t.uri.starts_with("file://"))
                                .unwrap_or(false);

                            if is_local_track {
                                let ordered: Vec<crate::spotify::TrackSummary> = self
                                    .state
                                    .sorted_track_indices
                                    .iter()
                                    .filter_map(|&i| self.state.tracks.get(i).cloned())
                                    .collect();
                                self.act_play_local_queue(&ordered, display_idx);
                                return;
                            }

                            if self.player_mgr.spotify_streaming_disabled {
                                self.state.status_msg = Some(crate::ui::StatusMsg::info(
                                    "Spotify Premium required for streaming".to_string(),
                                ));
                                return;
                            }
                            self.state.clear_quick_filter_keep_selection();
                            let ordered: Vec<crate::spotify::TrackSummary> = self
                                .state
                                .sorted_track_indices
                                .iter()
                                .filter_map(|&i| self.state.tracks.get(i).cloned())
                                .collect();
                            let uris: Vec<String> = ordered.iter().map(|t| t.uri.clone()).collect();
                            self.act_play_spotify_queue(uris, ordered, display_idx);
                        }
                    }
                }
            }

            Focus::Search => {
                self.handle_enter_search();
            }
            Focus::Queue => {
                if let Some(idx) = self.state.queue_list.selected() {
                    let active_len = self
                        .player_mgr
                        .player
                        .as_ref()
                        .map(|p| p.user_queue().len())
                        .unwrap_or(0);
                    let is_active = idx < active_len;
                    let parked_len = self
                        .player_mgr
                        .parked_player
                        .as_ref()
                        .map(|p| p.user_queue().len())
                        .unwrap_or(0);
                    let in_pending_range = !is_active && idx - active_len >= parked_len;
                    let queue_idx = if is_active { idx } else { idx - active_len };

                    if in_pending_range {
                        self.state.status_msg = Some(crate::ui::StatusMsg::info(
                            "Queued track is waiting for its player to start".to_string(),
                        ));
                        return;
                    }

                    let played = if is_active {
                        self.player_mgr
                            .player
                            .as_mut()
                            .map(|p| p.play_from_user_queue(queue_idx))
                            .unwrap_or(false)
                    } else {
                        if self.player_mgr.local_active {
                            self.activate_spotify_player();
                        } else {
                            self.activate_local_player();
                        }
                        self.player_mgr
                            .player
                            .as_mut()
                            .map(|p| p.play_from_user_queue(queue_idx))
                            .unwrap_or(false)
                    };

                    if played {
                        self.sync_track_selection();
                        self.sync_queue_display();
                    }
                }
            }
        }

        if needs_reconnect && !self.player_mgr.session_reconnecting {
            warn!("Triggering reconnect due to 401");
            self.player_mgr.session_reconnecting = true;
            self.reconnect_player();
        }
    }
}
