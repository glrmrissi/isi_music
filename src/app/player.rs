use std::time::Instant;
use tracing::{info, warn};

use crate::App;
use crate::app::deferred::AppEvent;
use crate::ui::{Focus, SearchPanel};

impl App {
    pub fn on_track_started(&mut self) {
        tracing::info!("on_track_started fired: {}", self.state.playback.title);
        self.integrations.reset_scrobble();

        self.state.osd = Some(crate::ui::Osd::new(
            self.state.playback.title.clone(),
            Some(format!(
                "{} - {}",
                self.state.playback.artist, self.state.playback.album
            )),
        ));

        self.integrations
            .set_track_start(crate::app::metadata::unix_now());

        self.state.playback.progress_ms = 0;
        self.state.playback.loop_a_ms = None;
        self.state.playback.loop_b_ms = None;
        self.player_mgr.playing_started_at = None;
        self.player_mgr.progress_at_play_start = 0;
        self.state.playback.radio_mode = self.player_mgr.radio_mode;

        const KEEP_BEHIND: usize = 20;
        if let Some(player) = &mut self.player_mgr.player {
            let is_shuffling = player.shuffle();
            let idx = player.current_index().unwrap_or(0);
            if !is_shuffling && idx > KEEP_BEHIND {
                let remove = idx - KEEP_BEHIND;
                if player.trim_played(KEEP_BEHIND) {
                    let drain_len = remove.min(self.player_mgr.playing_tracks.len());
                    self.player_mgr.playing_tracks.drain(0..drain_len);
                }
            }
        }

        if self.current_track_uri.starts_with("spotify:track:") {
            self.player_mgr
                .recent_track_uris
                .push_back(self.current_track_uri.clone());
            if self.player_mgr.recent_track_uris.len() > 5 {
                self.player_mgr.recent_track_uris.pop_front();
            }
        }

        #[cfg(feature = "album-art")]
        let _ = self.state.album_art.take();
        self.fetcher.album_art_pending = None;
        self.fetcher.last_art_uri.clear();

        if let Some(lfm) = self.integrations.lastfm.clone() {
            let artist = self.state.playback.artist.clone();
            let track = self.state.playback.title.clone();
            let album = self.state.playback.album.clone();
            let duration = self.state.playback.duration_ms;

            if !artist.trim().is_empty() && !track.trim().is_empty() && duration > 30_000 {
                tokio::spawn(async move {
                    lfm.update_now_playing(&artist, &track, &album, duration)
                        .await;
                });
            }
        }

        self.state.playback.lyrics = None;
        self.state.playback.lyrics_loading = false;
        self.state.playback.lyrics_scroll = 0;

        let title = self.state.playback.title.clone();
        let artist = self.state.playback.artist.clone();
        let uri = self.current_track_uri.clone();

        if !title.is_empty()
            && !artist.is_empty()
            && self.enable_lyrics
            && !uri.starts_with("spotify:episode:")
        {
            self.fetcher.ensure_lyrics(&self.debug_overlay);
            self.state.playback.lyrics_loading = true;
            if let Some(lyrics) = &self.fetcher.lyrics {
                lyrics.request(&title, &artist, &uri);
            }
        }
    }

    pub fn sync_track_selection(&mut self) {
        let queued = self
            .player_mgr
            .player
            .as_mut()
            .and_then(|p| p.take_playing_queued());

        if let Some(qt) = queued {
            self.state.playback.title = qt.name;
            self.state.playback.artist = qt.artist;
            self.state.playback.album = qt.album;
            self.state.playback.duration_ms = qt.duration_ms;
            self.state.playback.progress_ms = 0;
            self.state.playback.is_playing = true;

            self.state.playback.art_url = None;
            self.state.playback.cover_path = qt
                .cover_path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned());

            self.current_track_uri = qt.uri;
            self.on_track_started();
            return;
        }

        if let Some(player) = &self.player_mgr.player
            && let Some(cur) = player.current_track_summary()
        {
            let track = self
                .player_mgr
                .playing_tracks
                .iter()
                .find(|t| t.uri == cur.uri)
                .or(if cur.name.is_empty() {
                    None
                } else {
                    Some(&cur)
                });

            if let Some(track) = track {
                if track.uri == self.current_track_uri {
                    return;
                }
                self.state.playback.title = track.name.clone();
                self.state.playback.artist = track.artist.clone();
                self.state.playback.album = track.album.clone();

                if self.player_mgr.local_active {
                    self.state.playback.cover_path = track.cover_path.clone();
                    self.state.playback.art_url = None;
                } else {
                    self.state.playback.art_url =
                        track.cover_path.clone().or_else(|| track.thumb_url.clone());
                    // Spotify tracks don't carry a local cover path; clear
                    // the previous track's cached cover so the SMTC/MPRIS
                    // thumbnail doesn't show a stale image until the new
                    // cover is fetched.
                    self.state.playback.cover_path = None;
                }
                self.debug_overlay.log(
                    crate::utils::debug_overlay::LogLevel::Info,
                    format!("Loading cover from: {:?}", self.state.playback.cover_path),
                );

                self.state.playback.duration_ms = track.duration_ms;
                self.state.playback.progress_ms = 0;

                self.current_track_uri = track.uri.clone();

                self.on_track_started();
            }

            if matches!(
                self.state.active_content,
                crate::ui::ActiveContent::Tracks | crate::ui::ActiveContent::None
            ) && let Some(pos) = self.state.tracks.iter().position(|t| t.uri == cur.uri)
                && let Some(display_pos) = self
                    .state
                    .sorted_track_indices
                    .iter()
                    .position(|&i| i == pos)
            {
                self.state.track_list.select(Some(display_pos));
            }
        }
    }

    pub fn activate_local_player(&mut self) {
        if self.player_mgr.local_active {
            return;
        }
        if let Some(ref mut p) = self.player_mgr.player
            && p.is_playing()
        {
            p.pause();
        }
        self.player_mgr.band_energies = None;
        std::mem::swap(
            &mut self.player_mgr.player,
            &mut self.player_mgr.parked_player,
        );
        self.player_mgr.local_active = true;
        self.player_mgr.flush_pending_queue(true);
        self.sync_queue_display();
        if let Some(ref mut p) = self.player_mgr.player {
            p.set_visualizer_enabled(self.state.show_visualizer);
            self.player_mgr.band_energies = p.band_energies();
            self.state.playback.speed = p.speed();
        }
    }

    pub fn activate_spotify_player(&mut self) {
        if !self.player_mgr.local_active {
            return;
        }
        if let Some(ref mut p) = self.player_mgr.player
            && p.is_playing()
        {
            p.pause();
        }
        self.player_mgr.band_energies = None;
        std::mem::swap(
            &mut self.player_mgr.player,
            &mut self.player_mgr.parked_player,
        );
        self.player_mgr.local_active = false;
        self.player_mgr.flush_pending_queue(false);
        self.sync_queue_display();
        if let Some(ref mut p) = self.player_mgr.player {
            p.set_visualizer_enabled(self.state.show_visualizer);
            self.player_mgr.band_energies = p.band_energies();
            self.state.playback.speed = p.speed();
        }
    }

    pub fn sync_queue_display(&mut self) {
        let mut items: Vec<(String, String)> = Vec::new();

        if let Some(p) = &self.player_mgr.player {
            items.extend(p.user_queue().iter().map(|t| {
                (
                    crate::app::metadata::sanitize_inline(&t.name).into_owned(),
                    crate::app::metadata::sanitize_inline(&t.artist).into_owned(),
                )
            }));
        }
        if let Some(p) = &self.player_mgr.parked_player {
            let prefix = if self.player_mgr.local_active {
                " "
            } else {
                "* "
            };
            items.extend(p.user_queue().iter().map(|t| {
                (
                    format!(
                        "{}{}",
                        prefix,
                        crate::app::metadata::sanitize_inline(&t.name)
                    ),
                    crate::app::metadata::sanitize_inline(&t.artist).into_owned(),
                )
            }));
        }
        items.extend(self.player_mgr.pending_queue.iter().map(|t| {
            (
                crate::app::metadata::sanitize_inline(&t.name).into_owned(),
                crate::app::metadata::sanitize_inline(&t.artist).into_owned(),
            )
        }));

        self.state.queue_items = items;
    }

    pub fn radio_refill(&mut self) {
        // Seed from the current playing track first, then recent tracks
        let mut seeds: Vec<String> = Vec::new();
        if self.current_track_uri.starts_with("spotify:track:") {
            seeds.push(self.current_track_uri.clone());
        }
        for uri in self.player_mgr.recent_track_uris.iter().rev() {
            if !seeds.contains(uri) && seeds.len() < 5 {
                seeds.push(uri.clone());
            }
        }
        if seeds.is_empty() {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Autoplay: no seed track — play a Spotify track first".to_string(),
            ));
            return;
        }

        let spotify = std::sync::Arc::clone(&self.spotify);
        let tx = self.app_event_tx.clone();
        tokio::spawn(async move {
            let result = spotify.fetch_recommendations(&seeds, 20).await;
            let _ = tx.send(AppEvent::apply(move |app| match result {
                Ok(tracks) if !tracks.is_empty() => {
                    let count = tracks.len();
                    if let Some(player) = &mut app.player_mgr.player {
                        // Also update playing_tracks so the now-playing display
                        // (title/artist/album) works for autoplay-queued tracks
                        app.player_mgr.playing_tracks.reserve(tracks.len());
                        for t in &tracks {
                            player.add_to_queue(
                                t.uri.clone(),
                                t.name.clone(),
                                t.artist.clone(),
                                t.album.clone(),
                                t.duration_ms,
                                None,
                            );
                        }
                        app.player_mgr.playing_tracks.extend(tracks);
                        let label = "Autoplay";
                        app.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                            "{label}: queued {count} tracks"
                        )));
                        if player.next() {
                            app.sync_track_selection();
                            app.sync_queue_display();
                            app.kick_playback_sync();
                        } else {
                            app.sync_queue_display();
                        }
                    }
                }
                Ok(_) => {
                    // Only disable radio_mode if it was manually toggled, not autoplay
                    if app.player_mgr.radio_mode {
                        app.player_mgr.radio_mode = false;
                        app.state.playback.radio_mode = false;
                        app.state.status_msg = Some(crate::ui::StatusMsg::info(
                            "Autoplay: could not find tracks, autoplay off".to_string(),
                        ));
                    } else {
                        app.state.status_msg = Some(crate::ui::StatusMsg::info(
                            "Autoplay: could not find recommendations".to_string(),
                        ));
                    }
                }
                Err(e) => {
                    warn!("Autoplay recommendation fetch failed: {e:#}");
                    app.state.status_msg =
                        Some(crate::ui::StatusMsg::error(format!("Autoplay error: {e}")));
                }
            }));
        });
    }

    pub fn get_similar_tracks(&mut self) {
        let seed_uri = match self.state.focus {
            Focus::Tracks => self
                .state
                .track_list
                .selected()
                .and_then(|i| self.state.tracks.get(i))
                .map(|t| t.uri.clone()),
            Focus::Search => self
                .state
                .search_results
                .as_ref()
                .and_then(|sr| match sr.panel {
                    SearchPanel::Tracks => sr.selected_track_uri().map(|s| s.to_string()),
                    SearchPanel::Artists => sr
                        .selected_artist()
                        .map(|a| format!("spotify:artist:{}", a.id)),
                    _ => None,
                }),
            _ => None,
        };

        let Some(uri) = seed_uri else {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Select a track or artist first".to_string(),
            ));
            return;
        };

        if uri.starts_with("file://") {
            self.state.status_msg = if !self.spotify_enabled {
                Some(crate::ui::StatusMsg::info(
                    "Recommendations require Spotify (disabled in config.toml)",
                ))
            } else {
                Some(crate::ui::StatusMsg::info(
                    "Recommendations require a Spotify track or artist",
                ))
            };
            return;
        }

        self.state.status_msg = Some(crate::ui::StatusMsg::info(
            "Fetching similar tracks…".to_string(),
        ));

        let spotify = std::sync::Arc::clone(&self.spotify);
        let tx = self.app_event_tx.clone();
        tokio::spawn(async move {
            let result = spotify.fetch_recommendations(&[uri], 30).await;
            let _ = tx.send(AppEvent::apply(move |app| match result {
                Ok(tracks) => {
                    let count = tracks.len();
                    app.state.tracks = tracks;
                    app.state.tracks_total = count as u32;
                    app.state.tracks_offset = count as u32;
                    app.state.tracks_api_offset = count as u32;
                    app.state.active_playlist_uri = Some("radio:recommendations".to_string());
                    app.state.active_playlist_id = Some("radio:recommendations".to_string());
                    app.state.track_sort_by = crate::ui::state::TrackSortBy::Default;
                    app.state.rebuild_sort_indices();
                    app.state.push_nav();
                    app.state.active_content = crate::ui::ActiveContent::Tracks;
                    app.state.search_results = None;
                    app.state.focus = Focus::Tracks;
                    app.state.status_msg = if count == 0 {
                        Some(crate::ui::StatusMsg::info("No recommendations found"))
                    } else {
                        Some(crate::ui::StatusMsg::info(format!(
                            "{count} similar tracks"
                        )))
                    };
                }
                Err(e) => {
                    app.state.status_msg = Some(crate::ui::StatusMsg::error(format!(
                        "Recommendations failed: {e}"
                    )));
                }
            }));
        });
    }

    pub fn reconnect_player(&mut self) {
        const MAX_RECONNECT_ATTEMPTS: u32 = 5;

        if self.player_mgr.session_reconnecting {
            if let Some(last_attempt) = self.player_mgr.last_reconnect_attempt {
                let attempts_so_far = self.player_mgr.reconnect_attempts.min(5);
                let delay_secs = 2u64.pow(attempts_so_far);
                let max_delay = std::time::Duration::from_secs(60);
                let delay = std::time::Duration::from_secs(delay_secs).min(max_delay);

                if last_attempt.elapsed() < delay {
                    return;
                }
            }

            if self.player_mgr.reconnect_attempts >= MAX_RECONNECT_ATTEMPTS {
                warn!(
                    "Max reconnect attempts ({}) reached",
                    MAX_RECONNECT_ATTEMPTS
                );
                self.debug_overlay.log(
                    crate::utils::debug_overlay::LogLevel::Api,
                    format!(
                        "Max reconnect attempts ({}) reached",
                        MAX_RECONNECT_ATTEMPTS
                    ),
                );
                self.state.status_msg = Some(crate::ui::StatusMsg::info(
                    "Connection lost - max retry attempts reached.".to_string(),
                ));
                self.player_mgr.session_reconnecting = false;
                return;
            }
        }

        if let Some((_, since)) = self.player_mgr.pending_player_build {
            let downloading = crate::player::soloist::binary::DOWNLOAD_IN_PROGRESS
                .load(std::sync::atomic::Ordering::Relaxed);
            if downloading || since.elapsed() < std::time::Duration::from_secs(30) {
                return;
            }
            self.player_mgr.pending_player_build = None;
        }

        self.player_mgr.reconnect_attempts += 1;
        self.player_mgr.last_reconnect_attempt = Some(Instant::now());
        self.player_mgr.session_reconnecting = true;

        warn!(
            "Attempting librespot reconnection ({}/{})",
            self.player_mgr.reconnect_attempts, MAX_RECONNECT_ATTEMPTS
        );

        self.debug_overlay.log(
            crate::utils::debug_overlay::LogLevel::Api,
            format!(
                "Attempting librespot reconnection ({}/{})",
                self.player_mgr.reconnect_attempts, MAX_RECONNECT_ATTEMPTS
            ),
        );
        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
            "Reconnecting ({}/{})...",
            self.player_mgr.reconnect_attempts, MAX_RECONNECT_ATTEMPTS
        )));

        if self.player_mgr.spotify_streaming_disabled {
            self.player_mgr.session_reconnecting = false;
            return;
        }

        let saved = self
            .player_mgr
            .take_restore_snapshot(self.state.playback.progress_ms);
        self.player_mgr.pending_player_restore = saved;

        self.player_mgr.player = None;
        self.player_mgr.band_energies = None;
        self.player_mgr.pending_player_build = Some((
            crate::app::deferred::PlayerBuildKind::Reconnect,
            Instant::now(),
        ));

        let spotify = std::sync::Arc::clone(&self.spotify);
        let bitrate = self.audio.librespot_bitrate();
        let gapless = self.audio.gapless;
        let tx = self.app_event_tx.clone();
        tokio::spawn(async move {
            let result = crate::player::build_streaming_player_timed(
                spotify,
                bitrate,
                gapless,
                "Spotify reconnect timed out",
            )
            .await;
            let _ = tx.send(crate::app::deferred::AppEvent::PlayerBuilt {
                kind: crate::app::deferred::PlayerBuildKind::Reconnect,
                result,
            });
        });
    }

    pub fn verify_streaming_product(&mut self) {
        self.player_mgr.product_check_pending = false;
        let spotify = std::sync::Arc::clone(&self.spotify);
        let tx = self.app_event_tx.clone();
        tokio::spawn(async move {
            let product =
                tokio::time::timeout(std::time::Duration::from_secs(8), spotify.get_product())
                    .await
                    .ok()
                    .and_then(|r| r.ok());
            let _ = tx.send(crate::app::deferred::AppEvent::apply(move |app| {
                match product.as_deref() {
                    Some("free") | Some("open") => {
                        app.player_mgr
                            .disable_streaming(&mut app.state, &app.debug_overlay);
                        app.sync_track_selection();
                        app.sync_queue_display();
                    }
                    Some(product) => {
                        info!(
                            "Spotify product={product}: consecutive unavailable tracks were transient errors"
                        );
                        app.state.status_msg = Some(crate::ui::StatusMsg::error(
                            "Streaming errors detected, reconnecting...".to_string(),
                        ));
                        if !app.player_mgr.session_reconnecting {
                            app.player_mgr.session_reconnecting = true;
                            app.reconnect_player();
                        }
                    }
                    None => {
                        warn!("Spotify product check failed or timed out");
                        if !app.player_mgr.session_reconnecting {
                            app.player_mgr.session_reconnecting = true;
                            app.reconnect_player();
                        }
                    }
                }
            }));
        });
    }
}

#[cfg(test)]
#[path = "../../tests/app/player.rs"]
mod tests;
