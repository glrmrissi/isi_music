use crate::App;
use crate::utils::debug_overlay::LogLevel;

use super::{AppEvent, DeferredAction, PlayerReadiness};

impl App {
    pub(crate) fn act_toggle_play(&mut self) {
        if self.state.playback.is_playing {
            if let Some(player) = &mut self.player_mgr.player {
                player.pause();
            }
            self.state.playback.is_playing = false;
            return;
        }
        if let Some(player) = &mut self.player_mgr.player {
            player.play();
            self.state.playback.is_playing = player.is_playing();
            return;
        }
        match self.ensure_spotify_player() {
            PlayerReadiness::Ready => {
                if let Some(player) = &mut self.player_mgr.player {
                    if !player.is_playing() {
                        player.play();
                    }
                    self.state.playback.is_playing = player.is_playing();
                    self.state.status_msg = None;
                }
            }
            PlayerReadiness::Pending => {
                self.set_deferred(DeferredAction::TogglePlay);
            }
            PlayerReadiness::Unavailable => {
                let player_error = self.state.status_msg.as_ref().map(|m| m.text.clone());
                match self.ensure_local_player() {
                    PlayerReadiness::Ready => {
                        if let Some(player) = &mut self.player_mgr.player {
                            if !player.is_playing() {
                                player.play();
                            }
                            self.state.playback.is_playing = player.is_playing();
                            if self.state.playback.is_playing {
                                self.state.status_msg = None;
                            }
                        }
                    }
                    PlayerReadiness::Pending => {
                        self.set_deferred(DeferredAction::TogglePlay);
                    }
                    PlayerReadiness::Unavailable => {
                        if self.spotify_authenticated() {
                            self.remote_toggle_playback(player_error);
                        } else {
                            self.no_player_status();
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn act_resume(&mut self) {
        if let Some(p) = &mut self.player_mgr.player {
            p.play();
            self.state.playback.is_playing = p.is_playing();
            return;
        }
        match self.ensure_spotify_player() {
            PlayerReadiness::Ready => {
                if let Some(p) = &mut self.player_mgr.player {
                    p.play();
                    self.state.playback.is_playing = p.is_playing();
                }
            }
            PlayerReadiness::Pending => {
                self.set_deferred(DeferredAction::Resume);
                self.state.playback.is_playing = false;
            }
            PlayerReadiness::Unavailable => match self.ensure_local_player() {
                PlayerReadiness::Ready => {
                    if let Some(p) = &mut self.player_mgr.player {
                        p.play();
                        self.state.playback.is_playing = p.is_playing();
                    }
                }
                PlayerReadiness::Pending => {
                    self.set_deferred(DeferredAction::Resume);
                    self.state.playback.is_playing = false;
                }
                PlayerReadiness::Unavailable => {
                    self.state.playback.is_playing = false;
                    self.no_player_status();
                }
            },
        }
    }

    pub(crate) fn act_next(&mut self) {
        let mut player_error = None;
        if self.player_mgr.player.is_none() {
            match self.ensure_spotify_player() {
                PlayerReadiness::Ready => {}
                PlayerReadiness::Pending => {
                    self.set_deferred(DeferredAction::Next);
                    return;
                }
                PlayerReadiness::Unavailable => {
                    player_error = self.state.status_msg.as_ref().map(|m| m.text.clone());
                    if self.ensure_local_player() == PlayerReadiness::Pending {
                        self.set_deferred(DeferredAction::Next);
                        return;
                    }
                }
            }
        }
        if let Some(player) = &mut self.player_mgr.player {
            if player.next() {
                self.sync_track_selection();
                self.sync_queue_display();
            }
        } else if self.spotify_authenticated() {
            self.remote_next_track(player_error);
        } else {
            self.no_player_status();
        }
    }

    pub(crate) fn act_prev(&mut self) {
        let mut player_error = None;
        if self.player_mgr.player.is_none() {
            match self.ensure_spotify_player() {
                PlayerReadiness::Ready => {}
                PlayerReadiness::Pending => {
                    self.set_deferred(DeferredAction::Prev);
                    return;
                }
                PlayerReadiness::Unavailable => {
                    player_error = self.state.status_msg.as_ref().map(|m| m.text.clone());
                    if self.ensure_local_player() == PlayerReadiness::Pending {
                        self.set_deferred(DeferredAction::Prev);
                        return;
                    }
                }
            }
        }
        if let Some(player) = &mut self.player_mgr.player {
            if player.prev() {
                self.sync_track_selection();
                self.sync_queue_display();
            }
        } else if self.spotify_authenticated() {
            self.remote_prev_track(player_error);
        } else {
            self.no_player_status();
        }
    }

    pub(crate) fn act_toggle_shuffle(&mut self) {
        if self.player_mgr.player.is_none()
            && self.ensure_spotify_player() == PlayerReadiness::Pending
        {
            self.set_deferred(DeferredAction::ToggleShuffle);
            return;
        }
        if let Some(player) = &mut self.player_mgr.player {
            player.toggle_shuffle();
            self.state.playback.shuffle = player.shuffle();
        }
    }

    pub(crate) fn act_cycle_repeat(&mut self) {
        if self.player_mgr.player.is_none()
            && self.ensure_spotify_player() == PlayerReadiness::Pending
        {
            self.set_deferred(DeferredAction::CycleRepeat);
            return;
        }
        if let Some(player) = &mut self.player_mgr.player {
            player.cycle_repeat();
            self.state.playback.repeat = match player.repeat() {
                crate::player::RepeatMode::Off => crate::spotify::RepeatState::Off,
                crate::player::RepeatMode::Queue => crate::spotify::RepeatState::Context,
                crate::player::RepeatMode::Track => crate::spotify::RepeatState::Track,
            };
        }
    }

    pub(crate) fn act_play_spotify_queue(
        &mut self,
        uris: Vec<String>,
        tracks: Vec<crate::spotify::TrackSummary>,
        index: usize,
    ) {
        match self.ensure_spotify_player() {
            PlayerReadiness::Ready => {
                if let Some(player) = &mut self.player_mgr.player {
                    if let Some(track) = tracks.get(index) {
                        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                            "Playing {}…",
                            track.name
                        )));
                    }
                    player.set_queue(uris, index);
                    self.player_mgr.playing_tracks = tracks.clone();
                    if let Some(track) = tracks.get(index) {
                        self.state.playback.title = track.name.clone();
                        self.state.playback.artist = track.artist.clone();
                        self.state.playback.album = track.album.clone();
                        self.state.playback.duration_ms = track.duration_ms;
                        self.state.playback.art_url = track.cover_path.clone();
                        self.state.playback.progress_ms = 0;
                        self.state.playback.is_playing = true;
                        self.state.playback.is_local = false;
                        self.current_track_uri = track.uri.clone();
                        self.on_track_started();
                    }
                }
            }
            PlayerReadiness::Pending => {
                self.set_deferred(DeferredAction::PlaySpotifyQueue {
                    uris,
                    tracks,
                    index,
                });
            }
            PlayerReadiness::Unavailable => {
                let player_error = self.state.status_msg.as_ref().map(|m| m.text.clone());
                if !self.spotify_authenticated() {
                    return;
                }
                let Some(track) = tracks.get(index) else {
                    return;
                };
                let track_uri = track.uri.clone();
                let context_uri = self.state.active_playlist_uri.as_deref().and_then(|u| {
                    for kind in ["album", "artist", "show"] {
                        if let Some(rest) = u.strip_prefix(&format!("{kind}:")) {
                            return Some(if rest.starts_with("spotify:") {
                                rest.to_string()
                            } else {
                                format!("spotify:{kind}:{rest}")
                            });
                        }
                    }
                    if u.starts_with("spotify:") {
                        Some(u.to_string())
                    } else {
                        None
                    }
                });
                let spotify = std::sync::Arc::clone(&self.spotify);
                let tx = self.app_event_tx.clone();
                tokio::spawn(async move {
                    let result = if let Some(ctx) = context_uri {
                        spotify.play_in_context(&ctx, &track_uri).await
                    } else {
                        spotify.play_track_uri(&track_uri).await
                    };
                    let _ = tx.send(AppEvent::apply(move |app| match result {
                        Ok(()) => {
                            app.state.status_msg = Some(crate::ui::StatusMsg::info(
                                "Playback sent to an active Spotify Connect device".to_string(),
                            ));
                        }
                        Err(e) => {
                            if app.report_remote_play_error(&e, player_error.as_deref())
                                && !app.player_mgr.session_reconnecting
                            {
                                app.player_mgr.session_reconnecting = true;
                                app.reconnect_player();
                            }
                        }
                    }));
                });
            }
        }
    }

    pub(crate) fn act_play_local_queue(
        &mut self,
        tracks: &[crate::spotify::TrackSummary],
        index: usize,
    ) {
        match self.ensure_local_player() {
            PlayerReadiness::Ready => {
                if let Some(player) = &mut self.player_mgr.player {
                    player.set_queue_tracks(tracks, index);
                    self.player_mgr.playing_tracks = Vec::new();
                    if let Some(track) = tracks.get(index) {
                        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                            "Playing {}…",
                            track.name
                        )));
                        self.state.playback.title = track.name.clone();
                        self.state.playback.artist = track.artist.clone();
                        self.state.playback.album = track.album.clone();
                        self.state.playback.duration_ms = track.duration_ms;
                        self.state.playback.progress_ms = 0;
                        self.state.playback.is_playing = true;
                        self.state.playback.is_local = true;
                        self.state.playback.cover_path = track.cover_path.clone();
                        self.current_track_uri = track.uri.clone();
                        self.on_track_started();
                        self.state.playback.progress_ms = 0;
                        self.integrations.reset_scrobble();
                        self.integrations
                            .set_track_start(crate::app::metadata::unix_now());
                    }
                }
            }
            PlayerReadiness::Pending => {
                self.set_deferred(DeferredAction::PlayLocalQueue {
                    tracks: tracks.to_vec(),
                    index,
                });
            }
            PlayerReadiness::Unavailable => {
                self.state.status_msg = Some(crate::ui::StatusMsg::error(
                    "Failed to initialize local player".to_string(),
                ));
            }
        }
    }

    pub(crate) fn act_mercury_playlist(
        &mut self,
        name: String,
        uri: String,
        playlist_id: String,
    ) -> PlayerReadiness {
        let session = self
            .player_mgr
            .player
            .as_ref()
            .and_then(|p| p.session_handle());
        let Some(session) = session else {
            let readiness = self.ensure_spotify_player();
            match readiness {
                PlayerReadiness::Ready => {
                    let session = self
                        .player_mgr
                        .player
                        .as_ref()
                        .and_then(|p| p.session_handle());
                    if let Some(session) = session {
                        self.spawn_mercury_fetch(session, name, uri, playlist_id);
                    }
                }
                PlayerReadiness::Pending => {
                    self.set_deferred(DeferredAction::MercuryPlaylist {
                        name,
                        uri,
                        playlist_id,
                    });
                }
                PlayerReadiness::Unavailable => {
                    self.state.status_msg = Some(crate::ui::StatusMsg::error(
                        "Spotify streaming unavailable for playlist fetch".to_string(),
                    ));
                }
            }
            return readiness;
        };
        self.spawn_mercury_fetch(session, name, uri, playlist_id);
        PlayerReadiness::Ready
    }

    pub(crate) fn apply_mercury_tracks(
        &mut self,
        name: String,
        uri: String,
        playlist_id: String,
        result: anyhow::Result<Vec<crate::spotify::TrackSummary>>,
    ) {
        if self.state.active_playlist_id.as_deref() != Some(playlist_id.as_str()) {
            self.debug_overlay.log(
                LogLevel::Api,
                format!("Dropping stale Mercury playlist load for {name}"),
            );
            self.state.loading = false;
            self.needs_redraw = true;
            return;
        }
        match result {
            Ok(tracks) => {
                let total = tracks.len() as u32;
                self.state.push_nav();
                self.state.tracks = tracks;
                self.state.tracks_total = total;
                self.state.tracks_offset = self.state.tracks.len() as u32;
                self.state.tracks_api_offset = self.state.tracks.len() as u32;
                self.state.active_playlist_uri = Some(uri);
                self.state.active_playlist_id = Some(playlist_id);
                self.state.track_list.select(Some(0));
                self.state.active_content = crate::ui::ActiveContent::Tracks;
                self.state.search_results = None;
                self.state.rebuild_sort_indices();
                self.state.status_msg = Some(crate::ui::StatusMsg::info(format!("Loaded: {name}")));
                self.state.loading = false;
                self.state.focus = crate::ui::Focus::Tracks;
            }
            Err(e) => {
                self.debug_overlay.log(
                    LogLevel::Api,
                    format!("Mercury playlist fetch failed: {e:#}"),
                );
                self.state.status_msg = Some(crate::ui::StatusMsg::error(format!(
                    "Failed to load playlist: {e}"
                )));
                self.state.loading = false;
            }
        }
        self.needs_redraw = true;
    }

    pub(crate) fn act_play_spotify_single(
        &mut self,
        track: crate::spotify::TrackSummary,
    ) -> PlayerReadiness {
        let readiness = self.ensure_spotify_player();
        match readiness {
            PlayerReadiness::Ready => {
                if let Some(player) = &mut self.player_mgr.player {
                    self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                        "Playing {}…",
                        track.name
                    )));
                    player.set_queue(vec![track.uri.clone()], 0);
                    self.player_mgr.playing_tracks = vec![track.clone()];
                    self.state.playback.title = track.name.clone();
                    self.state.playback.artist = track.artist.clone();
                    self.state.playback.album = track.album.clone();
                    self.state.playback.duration_ms = track.duration_ms;
                    self.state.playback.art_url = track.cover_path.clone();
                    self.state.playback.progress_ms = 0;
                    self.state.playback.is_playing = true;
                    self.state.playback.is_local = false;
                    self.current_track_uri = track.uri.clone();
                    self.on_track_started();
                }
            }
            PlayerReadiness::Pending => {
                self.set_deferred(DeferredAction::PlaySpotifySingle {
                    track: Box::new(track),
                });
            }
            PlayerReadiness::Unavailable => {}
        }
        readiness
    }

    fn spawn_mercury_fetch(
        &mut self,
        session: librespot_core::session::Session,
        name: String,
        uri: String,
        playlist_id: String,
    ) {
        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
            "Loading playlist {name}…"
        )));
        let fetch_uri = if uri.starts_with("spotify:") {
            uri.clone()
        } else {
            format!("spotify:playlist:{playlist_id}")
        };
        let tx = self.app_event_tx.clone();
        tokio::spawn(async move {
            let result = tokio::time::timeout(
                std::time::Duration::from_secs(15),
                crate::player::fetch_playlist_tracks_via_mercury(&session, &fetch_uri),
            )
            .await
            .map_err(|_| anyhow::anyhow!("Mercury playlist fetch timed out"))
            .and_then(|r| r);
            let _ = tx.send(AppEvent::apply(move |app| {
                app.apply_mercury_tracks(name, uri, playlist_id, result);
            }));
        });
    }
}
