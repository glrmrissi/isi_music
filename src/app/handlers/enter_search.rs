use tracing::warn;

use crate::App;
use crate::app::deferred::{AppEvent, PlayerReadiness};
use crate::ui::SearchPanel;

impl App {
    pub(super) fn handle_enter_search(&mut self) {
        let panel = self.state.search_results.as_ref().map(|sr| sr.panel);
        match panel {
            Some(SearchPanel::Tracks) => {
                let uri = self
                    .state
                    .search_results
                    .as_ref()
                    .and_then(|sr| sr.selected_track_uri())
                    .map(|s| s.to_string());
                if let Some(track_uri) = uri {
                    let is_local = track_uri.starts_with("file://");
                    if is_local {
                        self.play_local_search_track(&track_uri);
                    } else {
                        if self.player_mgr.spotify_streaming_disabled {
                            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                                "Spotify Premium required for streaming".to_string(),
                            ));
                            return;
                        }
                        let track = self
                            .state
                            .search_results
                            .as_ref()
                            .and_then(|sr| {
                                sr.track_list.selected().and_then(|idx| sr.tracks.get(idx))
                            })
                            .cloned();
                        let Some(track) = track else {
                            return;
                        };
                        self.activate_spotify_player();
                        match self.act_play_spotify_single(track) {
                            PlayerReadiness::Ready | PlayerReadiness::Pending => {}
                            PlayerReadiness::Unavailable => {
                                if self
                                    .spotify
                                    .authenticated
                                    .load(std::sync::atomic::Ordering::Relaxed)
                                {
                                    let player_error =
                                        self.state.status_msg.as_ref().map(|m| m.text.clone());
                                    self.current_track_uri = track_uri.clone();
                                    let spotify = std::sync::Arc::clone(&self.spotify);
                                    let tx = self.app_event_tx.clone();
                                    tokio::spawn(async move {
                                        let result = spotify.play_track_uri(&track_uri).await;
                                        let _ = tx.send(AppEvent::apply(move |app| {
                                            match result {
                                                Ok(()) => {
                                                    app.state.status_msg =
                                                        Some(crate::ui::StatusMsg::info(
                                                            "Playback sent to an active Spotify Connect device"
                                                                .to_string(),
                                                        ));
                                                }
                                                Err(e) => {
                                                    if app.report_remote_play_error(
                                                        &e,
                                                        player_error.as_deref(),
                                                    ) && !app.player_mgr.session_reconnecting
                                                    {
                                                        app.player_mgr.session_reconnecting = true;
                                                        app.reconnect_player();
                                                    }
                                                }
                                            }
                                        }));
                                    });
                                }
                            }
                        }
                    }
                }
            }
            Some(SearchPanel::Albums) => {
                let album = self
                    .state
                    .search_results
                    .as_ref()
                    .and_then(|sr| sr.selected_album())
                    .map(|a| (a.id.clone(), a.name.clone(), a.uri.clone()));
                if let Some((id, name, uri)) = album {
                    self.fetcher.cancel_all_pending(&mut self.state);
                    self.state.status_msg =
                        Some(crate::ui::StatusMsg::info(format!("Loading {name}…")));
                    self.state.loading = true;
                    let spotify = std::sync::Arc::clone(&self.spotify);
                    let (tx, rx) = tokio::sync::oneshot::channel();
                    self.fetcher.pending_fetch = Some(rx);
                    tokio::spawn(async move {
                        let result = spotify
                            .fetch_album_tracks(&id, 0)
                            .await
                            .map_err(|e| e.to_string());
                        let _ = tx.send(crate::app::fetcher::FetchResult::AlbumTracks(
                            result, id, uri,
                        ));
                    });
                }
            }
            Some(SearchPanel::Playlists) => {
                let playlist = self
                    .state
                    .search_results
                    .as_ref()
                    .and_then(|sr| sr.selected_playlist())
                    .map(|p| (p.id.clone(), p.name.clone(), p.uri.clone()));
                if let Some((id, name, uri)) = playlist {
                    self.fetcher.cancel_all_pending(&mut self.state);
                    self.state.status_msg =
                        Some(crate::ui::StatusMsg::info(format!("Loading {name}…")));
                    self.state.loading = true;
                    self.state.active_playlist_uri = Some(uri.clone());
                    self.state.active_playlist_id = Some(id.clone());
                    let spotify = std::sync::Arc::clone(&self.spotify);
                    let (tx, rx) = tokio::sync::oneshot::channel();
                    self.fetcher.pending_fetch = Some(rx);
                    tokio::spawn(async move {
                        let result = spotify
                            .fetch_playlist_tracks(&id, 0)
                            .await
                            .map_err(|e| e.to_string());
                        let _ = tx.send(crate::app::fetcher::FetchResult::PlaylistTracks(
                            result, id, uri, name,
                        ));
                    });
                }
            }
            Some(SearchPanel::Podcasts) => {
                let selection = self.state.search_results.as_ref().and_then(|sr| {
                    match sr.selected_podcast()? {
                        crate::ui::PodcastSelection::Show(s) => {
                            Some((s.id.clone(), s.name.clone(), String::new()))
                        }
                        crate::ui::PodcastSelection::Episode(t) => {
                            Some((String::new(), String::new(), t.uri.clone()))
                        }
                    }
                });
                match selection {
                    Some((id, name, _)) if !id.is_empty() => {
                        self.state.push_nav();
                        self.fetcher.cancel_all_pending(&mut self.state);
                        self.state.status_msg =
                            Some(crate::ui::StatusMsg::info(format!("Loading {name}…")));
                        self.state.loading = true;
                        self.state.active_playlist_uri = Some(format!("show:{id}"));
                        self.state.active_playlist_id = Some(format!("show:{id}"));
                        let spotify = std::sync::Arc::clone(&self.spotify);
                        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
                        self.fetcher.stream_rx = Some(rx);
                        crate::app::fetcher::spawn_stream(tx, move |tx| async move {
                            spotify.stream_show_episodes(&id, &name, tx).await
                        });
                    }
                    Some((_, _, episode_uri)) if !episode_uri.is_empty() => {
                        if self.player_mgr.spotify_streaming_disabled {
                            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                                "Spotify Premium required for streaming".to_string(),
                            ));
                            return;
                        }
                        let track = self
                            .state
                            .search_results
                            .as_ref()
                            .and_then(|sr| {
                                sr.podcast_list.selected().and_then(|idx| {
                                    sr.episodes.get(idx.saturating_sub(sr.shows.len()))
                                })
                            })
                            .cloned();
                        let Some(track) = track else {
                            return;
                        };
                        self.activate_spotify_player();
                        match self.act_play_spotify_single(track) {
                            PlayerReadiness::Ready | PlayerReadiness::Pending => {}
                            PlayerReadiness::Unavailable => {
                                if self
                                    .spotify
                                    .authenticated
                                    .load(std::sync::atomic::Ordering::Relaxed)
                                {
                                    let player_error =
                                        self.state.status_msg.as_ref().map(|m| m.text.clone());
                                    self.current_track_uri = episode_uri.clone();
                                    let spotify = std::sync::Arc::clone(&self.spotify);
                                    let tx = self.app_event_tx.clone();
                                    tokio::spawn(async move {
                                        let result = spotify.play_track_uri(&episode_uri).await;
                                        let _ = tx.send(AppEvent::apply(move |app| {
                                            match result {
                                                Ok(()) => {
                                                    app.state.status_msg =
                                                        Some(crate::ui::StatusMsg::info(
                                                            "Playback sent to an active Spotify Connect device"
                                                                .to_string(),
                                                        ));
                                                }
                                                Err(e) => {
                                                    if app.report_remote_play_error(
                                                        &e,
                                                        player_error.as_deref(),
                                                    ) && !app.player_mgr.session_reconnecting
                                                    {
                                                        app.player_mgr.session_reconnecting = true;
                                                        app.reconnect_player();
                                                    }
                                                }
                                            }
                                        }));
                                    });
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            Some(SearchPanel::Artists) => {
                let artist = self
                    .state
                    .search_results
                    .as_ref()
                    .and_then(|sr| sr.selected_artist())
                    .map(|a| (a.id.clone(), a.name.clone()));
                if let Some((id, name)) = artist {
                    self.state.push_nav();
                    self.fetcher.cancel_all_pending(&mut self.state);
                    self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                        "Loading top tracks for {name}…"
                    )));
                    self.state.loading = true;
                    self.state.active_artist_name = Some(name.clone());
                    self.state.active_playlist_uri = Some(format!("artist:{id}"));
                    self.state.active_playlist_id = Some(format!("artist:{id}"));
                    let spotify = std::sync::Arc::clone(&self.spotify);
                    let (tx, rx) = tokio::sync::oneshot::channel();
                    self.fetcher.pending_fetch = Some(rx);
                    tokio::spawn(async move {
                        let result = spotify
                            .fetch_artist_tracks(&name, 0)
                            .await
                            .map_err(|e| e.to_string());
                        let _ = tx.send(crate::app::fetcher::FetchResult::ArtistTracks(result));
                    });
                }
            }
            None => {}
        }
    }

    fn play_local_search_track(&mut self, track_uri: &str) {
        self.activate_local_player();
        let all_tracks = self
            .state
            .search_results
            .as_ref()
            .map(|sr| sr.tracks.clone())
            .unwrap_or_default();
        let Some(start_idx) = all_tracks.iter().position(|t| t.uri == track_uri) else {
            return;
        };
        self.act_play_local_queue(&all_tracks, start_idx);
    }

    pub(crate) fn kick_mercury_playlist(&mut self, name: String, uri: String, playlist_id: String) {
        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
            "Trying Mercury protocol for {name}…"
        )));
        self.activate_spotify_player();
        match self.act_mercury_playlist(name, uri.clone(), playlist_id.clone()) {
            PlayerReadiness::Ready | PlayerReadiness::Pending => {}
            PlayerReadiness::Unavailable => {
                warn!("Mercury playlist fetch skipped: Spotify player unavailable");
            }
        }
    }
}
