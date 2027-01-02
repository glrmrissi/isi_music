use std::time::Instant;

use crate::App;
use crate::ui::{ActiveContent, Focus};

impl App {
    pub fn dispatch(&mut self, action: crate::keybinds::Action) {
        use crate::keybinds::Action as A;
        match action {
            A::PlayPause => self.act_toggle_play(),
            A::NextTrack => self.act_next(),
            A::PrevTrack => self.act_prev(),
            A::VolumeUp => {
                if let Some(player) = &mut self.player_mgr.player {
                    player.volume_up();
                    self.state.playback.volume = player.volume();
                    self.state.osd = Some(
                        crate::ui::Osd::new("Volume", None)
                            .with_bar(u16::from(self.state.playback.volume), 100),
                    );
                } else {
                    self.no_player_status();
                }
                self.player_mgr.saved_volume = self.state.playback.volume;
            }
            A::VolumeDown => {
                if let Some(player) = &mut self.player_mgr.player {
                    player.volume_down();
                    self.state.playback.volume = player.volume();
                    self.state.osd = Some(
                        crate::ui::Osd::new("Volume", None)
                            .with_bar(u16::from(self.state.playback.volume), 100),
                    );
                } else {
                    self.no_player_status();
                }
                self.player_mgr.saved_volume = self.state.playback.volume;
            }
            A::SeekForward => {
                if self.player_mgr.player.is_none() || self.state.playback.duration_ms == 0 {
                    self.no_player_status();
                    return;
                }
                let now = Instant::now();
                let is_held = self
                    .last_seek_time
                    .map(|t| t.elapsed() < std::time::Duration::from_millis(300))
                    .unwrap_or(false);
                if is_held {
                    self.seek_hold_count += 1;
                } else {
                    self.seek_hold_count = 0;
                }
                self.last_seek_time = Some(now);

                let step_ms = if self.seek_hold_count > 4 {
                    10_000
                } else {
                    5_000
                };
                let d = self.state.playback.duration_ms;
                let target = self.state.playback.progress_ms + step_ms;
                let new_pos = if d > 0 { target.min(d) } else { target };
                self.state.playback.progress_ms = new_pos;
                self.player_mgr.progress_at_play_start = new_pos;
                if self.state.playback.is_playing {
                    self.player_mgr.playing_started_at = Some(Instant::now());
                }
                let _ = self.seek_tx.send(new_pos as u32);
            }
            A::SeekBackward => {
                if self.player_mgr.player.is_none() || self.state.playback.duration_ms == 0 {
                    self.no_player_status();
                    return;
                }
                let now = Instant::now();
                let is_held = self
                    .last_seek_time
                    .map(|t| t.elapsed() < std::time::Duration::from_millis(300))
                    .unwrap_or(false);
                if is_held {
                    self.seek_hold_count += 1;
                } else {
                    self.seek_hold_count = 0;
                }
                self.last_seek_time = Some(now);

                let step_ms = if self.seek_hold_count > 4 {
                    10_000
                } else {
                    5_000
                };
                let new_pos = self.state.playback.progress_ms.saturating_sub(step_ms);
                self.state.playback.progress_ms = new_pos;
                self.player_mgr.progress_at_play_start = new_pos;
                if self.state.playback.is_playing {
                    self.player_mgr.playing_started_at = Some(Instant::now());
                }
                let _ = self.seek_tx.send(new_pos as u32);
            }
            A::SeekMiddle => {
                if self.player_mgr.player.is_none() || self.state.playback.duration_ms == 0 {
                    self.no_player_status();
                    return;
                }
                let new_pos = self.state.playback.duration_ms / 2;
                self.state.playback.progress_ms = new_pos;
                self.player_mgr.progress_at_play_start = new_pos;
                if self.state.playback.is_playing {
                    self.player_mgr.playing_started_at = Some(Instant::now());
                }
                let _ = self.seek_tx.send(new_pos as u32);
            }
            A::ToggleShuffle => self.act_toggle_shuffle(),
            A::CycleRepeat => self.act_cycle_repeat(),
            A::ToggleRadio => {
                self.state.playback.radio_mode = !self.state.playback.radio_mode;
                if self.state.playback.radio_mode {
                    self.state.status_msg =
                        Some(crate::ui::StatusMsg::info("Radio mode on".to_string()));
                } else {
                    self.state.status_msg =
                        Some(crate::ui::StatusMsg::info("Radio mode off".to_string()));
                }
            }
            A::GetRecommendations => {
                self.get_similar_tracks();
            }
            A::LikeTrack => {
                self.dispatch_like_track();
            }
            A::AddToQueue => {
                let track = if let Some(sr) = &self.state.search_results {
                    let map = |t: &crate::spotify::TrackSummary| {
                        (
                            t.uri.clone(),
                            t.name.clone(),
                            t.artist.clone(),
                            t.album.clone(),
                            t.duration_ms,
                            t.cover_path.clone(),
                        )
                    };
                    match sr.panel {
                        crate::ui::SearchPanel::Tracks => sr
                            .track_list
                            .selected()
                            .and_then(|idx| sr.tracks.get(idx).map(map)),
                        crate::ui::SearchPanel::Podcasts => {
                            sr.podcast_list.selected().and_then(|idx| {
                                idx.checked_sub(sr.shows.len())
                                    .and_then(|i| sr.episodes.get(i))
                                    .map(map)
                            })
                        }
                        _ => None,
                    }
                } else if self.state.active_content == ActiveContent::LocalFiles {
                    self.state.local_tree_list.selected().and_then(|vi| {
                        let actual_vi = self.state.sorted_track_indices.get(vi)?;
                        self.state
                            .local_tree
                            .get_visible(*actual_vi)
                            .and_then(|n| n.track().cloned())
                            .map(|t| {
                                (
                                    t.uri,
                                    t.name,
                                    t.artist,
                                    t.album,
                                    t.duration_ms,
                                    t.cover_path,
                                )
                            })
                    })
                } else {
                    self.state.track_list.selected().and_then(|display_idx| {
                        let actual_idx = self.state.sorted_track_indices.get(display_idx)?;
                        self.state.tracks.get(*actual_idx).map(|t| {
                            (
                                t.uri.clone(),
                                t.name.clone(),
                                t.artist.clone(),
                                t.album.clone(),
                                t.duration_ms,
                                t.cover_path.clone(),
                            )
                        })
                    })
                };
                if let Some((uri, name, artist, album, duration_ms, cover_path)) = track {
                    let is_local = uri.starts_with("file://");
                    let target = if is_local == self.player_mgr.local_active {
                        self.player_mgr.player.as_mut()
                    } else {
                        self.player_mgr.parked_player.as_mut()
                    };
                    if let Some(player) = target {
                        player.add_to_queue(
                            uri,
                            name.clone(),
                            artist,
                            album,
                            duration_ms,
                            cover_path.map(std::path::PathBuf::from),
                        );
                        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                            "+ {name} added to queue"
                        )));
                        self.sync_queue_display();
                    } else {
                        if !is_local && !self.spotify_enabled {
                            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                                "Spotify is disabled".to_string(),
                            ));
                            return;
                        }
                        let no_players = self.player_mgr.player.is_none()
                            && self.player_mgr.parked_player.is_none();
                        if no_players {
                            let prev_status =
                                self.state.status_msg.as_ref().map(|m| m.text.clone());
                            let readiness = if is_local {
                                self.ensure_local_player()
                            } else {
                                self.ensure_spotify_player()
                            };
                            if readiness == crate::app::deferred::PlayerReadiness::Unavailable {
                                if self.state.status_msg.as_ref().map(|m| m.text.as_str())
                                    == prev_status.as_deref()
                                {
                                    self.state.status_msg = Some(crate::ui::StatusMsg::info(
                                        "Start playback first to add to queue".to_string(),
                                    ));
                                }
                                return;
                            }
                        }
                        self.player_mgr
                            .pending_queue
                            .push(crate::player::QueuedTrack {
                                uri,
                                name: name.clone(),
                                artist,
                                album,
                                duration_ms,
                                cover_path: cover_path.map(std::path::PathBuf::from),
                            });
                        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                            "+ {name} added to queue"
                        )));
                        self.sync_queue_display();
                    }
                }
            }
            A::RemoveFromQueue => {
                if self.state.focus == Focus::Queue
                    && let Some(idx) = self.state.queue_list.selected()
                {
                    let active_len = self
                        .player_mgr
                        .player
                        .as_ref()
                        .map(|p| p.user_queue().len())
                        .unwrap_or(0);
                    if idx < active_len {
                        if let Some(player) = &mut self.player_mgr.player {
                            player.remove_from_user_queue(idx);
                        }
                    } else {
                        let parked_len = self
                            .player_mgr
                            .parked_player
                            .as_ref()
                            .map(|p| p.user_queue().len())
                            .unwrap_or(0);
                        let parked_idx = idx - active_len;
                        if parked_idx < parked_len {
                            if let Some(player) = &mut self.player_mgr.parked_player {
                                player.remove_from_user_queue(parked_idx);
                            }
                        } else {
                            let pending_idx = parked_idx - parked_len;
                            if pending_idx < self.player_mgr.pending_queue.len() {
                                self.player_mgr.pending_queue.remove(pending_idx);
                            }
                        }
                    }
                    self.sync_queue_display();
                    let new_sel = if self.state.queue_items.is_empty() {
                        None
                    } else {
                        Some(idx.min(self.state.queue_items.len() - 1))
                    };
                    self.state.queue_list.select(new_sel);
                }
            }
            A::SortTracks => {
                if matches!(
                    self.state.active_content,
                    ActiveContent::Tracks | ActiveContent::None
                ) {
                    self.state.sort_tracks();
                    self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                        "Sorting by: {}",
                        self.state.track_sort_by.label()
                    )));
                }
            }
            A::NavUp => {
                if !self.state.fullscreen_player {
                    self.state.nav_up();
                }
            }
            A::NavDown => {
                if !self.state.fullscreen_player {
                    let at_end = self.current_list_at_end();
                    if at_end {
                        if self.current_list_loading() {
                            return;
                        }
                        self.maybe_load_more();
                        if self.fetcher.pending_pagination.is_some() {
                            self.fetcher.pending_nav_down = true;
                            return;
                        }
                    }
                    self.state.nav_down();
                    self.maybe_load_more();
                }
            }
            A::NavFirst => {
                if !self.state.fullscreen_player {
                    self.state.nav_first();
                }
            }
            A::NavLast => {
                if !self.state.fullscreen_player {
                    self.state.nav_last();
                    self.maybe_load_more();
                }
            }
            A::NavMiddle => {
                if !self.state.fullscreen_player {
                    self.state.nav_middle();
                    self.maybe_load_more();
                }
            }
            A::TabNext => {
                if self.state.fullscreen_player {
                    // no-op
                } else if self.state.focus == Focus::Search {
                    self.state.switch_search_panel();
                } else {
                    self.state.switch_focus();
                }
            }
            A::TabPrev => {
                if self.state.fullscreen_player {
                    // no-op
                } else if self.state.focus == Focus::Search {
                    self.state.switch_search_panel_prev();
                } else {
                    self.state.switch_focus_prev();
                }
            }
            A::Enter => self.handle_enter(),
            A::Back => {
                if self.state.fullscreen_player {
                    self.state.fullscreen_player = false;
                } else if let Some(entry) = self.state.pop_nav() {
                    self.fetcher.cancel_all_pending(&mut self.state);
                    self.state.active_content = entry.active_content;
                    self.state.focus = entry.focus;
                    self.state.active_playlist_uri = entry.active_playlist_uri;
                    self.state.active_playlist_id = entry.active_playlist_id;
                    self.state.active_artist_name = entry.active_artist_name;
                    self.state.search_results = entry.search_results;
                    self.state.tracks = entry.tracks;
                    self.state.sorted_track_indices = entry.sorted_track_indices;
                    self.state.track_sort_by = entry.track_sort_by;
                } else if self.state.search_results.is_some() {
                    self.fetcher.cancel_all_pending(&mut self.state);
                    self.state.search_results = None;
                    self.state.active_content = ActiveContent::None;
                    self.state.focus = Focus::Library;
                } else if self.state.compact_effective
                    && self.state.active_content != ActiveContent::None
                {
                    self.state.active_content = ActiveContent::None;
                }
            }
            A::Search => self.state.start_search(),
            A::QuickSearch => {
                self.state.start_quick_search();
                self.state.apply_quick_filter();
            }
            A::SearchNextMatch => {
                if !self.state.jump_filter_match(true) {
                    self.state.status_msg =
                        Some(crate::ui::StatusMsg::info("No match".to_string()));
                }
            }
            A::SearchPrevMatch => {
                if !self.state.jump_filter_match(false) {
                    self.state.status_msg =
                        Some(crate::ui::StatusMsg::info("No match".to_string()));
                }
            }
            A::Help => {
                if self.state.help_open {
                    self.state.help_open = false;
                    return;
                }
                self.state.help_lines = self.keybinds.format_help_text();
                self.state.help_scroll = 0;
                self.state.help_open = true;
            }
            A::ToggleCompact => {
                self.state.compact_mode = !self.state.compact_mode;
                if self.state.compact_mode
                    && matches!(
                        self.state.focus,
                        Focus::Library | Focus::Playlists | Focus::Queue
                    )
                {
                    self.state.focus = Focus::Tracks;
                }
                self.state.status_msg =
                    Some(crate::ui::StatusMsg::info(if self.state.compact_mode {
                        "Compact mode on".to_string()
                    } else {
                        "Compact mode off".to_string()
                    }));
            }
            A::ToggleFullscreen => {
                if !self.state.playback.title.is_empty() {
                    self.state.fullscreen_player = !self.state.fullscreen_player;
                }
            }
            A::ToggleVisualizer => {
                self.state.show_visualizer = !self.state.show_visualizer;
                if let Some(player) = &mut self.player_mgr.player {
                    player.set_visualizer_enabled(self.state.show_visualizer);
                }
                self.player_mgr.band_energies = self
                    .player_mgr
                    .player
                    .as_ref()
                    .and_then(|p| p.band_energies());
                if let Some(panel) = &mut self.settings_panel {
                    panel.config.ui.show_visualizer = Some(self.state.show_visualizer);
                    panel.save_config();
                }
                self.state.status_msg =
                    Some(crate::ui::StatusMsg::info(if self.state.show_visualizer {
                        "Visualizer enabled".to_string()
                    } else {
                        "Visualizer disabled".to_string()
                    }));
            }
            A::ToggleLyrics => {
                self.state.show_lyrics = !self.state.show_lyrics;
                if let Some(panel) = &mut self.settings_panel {
                    panel.config.ui.show_lyrics = Some(self.state.show_lyrics);
                    panel.save_config();
                }
                if self.state.show_lyrics && self.enable_lyrics {
                    self.fetcher.ensure_lyrics(&self.debug_overlay);
                }
                self.state.status_msg =
                    Some(crate::ui::StatusMsg::info(if !self.state.show_lyrics {
                        "Lyrics panel off".to_string()
                    } else if self.enable_lyrics {
                        "Lyrics panel on".to_string()
                    } else {
                        "Lyrics panel on (fetching disabled in Settings)".to_string()
                    }));
            }
            A::OptionsPanel => {
                let tx = self.app_event_tx.clone();
                if let Some(ref mut panel) = self.settings_panel {
                    panel.toggle(&tx);
                    if panel.visible {
                        let raw = self.keybinds.format_help_text();
                        let mut lines = Vec::new();
                        for (cat, entries) in &raw {
                            lines.push(format!("#{}", cat));
                            for entry in entries {
                                lines.push(format!("  {}", entry));
                            }
                            lines.push(String::new());
                        }
                        panel.set_help_text(lines);
                    }
                    self.state.status_msg = Some(crate::ui::StatusMsg::info(if panel.visible {
                        "Settings panel opened".to_string()
                    } else {
                        "Settings panel closed".to_string()
                    }));
                }
            }
            A::CopyTrackLink => {
                self.dispatch_copy_track_link();
            }
            A::ToggleBreadcrumb => {
                self.state.show_breadcrumb = !self.state.show_breadcrumb;
                self.state.status_msg =
                    Some(crate::ui::StatusMsg::info(if self.state.show_breadcrumb {
                        "Breadcrumb on".to_string()
                    } else {
                        "Breadcrumb off".to_string()
                    }));
            }
            A::AddToPlaylist => {
                self.state.add_to_playlist_entries = self
                    .state
                    .playlists
                    .iter()
                    .filter(|p| !p.uri.starts_with("local:folder:"))
                    .map(|p| crate::ui::AddToPlaylistEntry {
                        uri: p.uri.clone(),
                        name: p.name.clone(),
                        total_tracks: p.total_tracks,
                    })
                    .collect();
                if self.state.add_to_playlist_entries.is_empty() {
                    self.state.status_msg = Some(crate::ui::StatusMsg::info(
                        "No playlists available".to_string(),
                    ));
                } else if self.current_track_uri.is_empty() {
                    self.state.status_msg =
                        Some(crate::ui::StatusMsg::info("No track playing".to_string()));
                } else {
                    self.state.add_to_playlist_mode = true;
                    self.state.add_to_playlist_list.select(Some(0));
                }
            }
            A::RemoveFromPlaylist => {
                self.dispatch_remove_from_playlist();
            }
            A::CommandPrompt => {
                self.state.command_mode = true;
                self.state.command_buffer.clear();
                self.state.palette_selected = 0;
                self.state.palette_hints = crate::ui::palette::entries()
                    .iter()
                    .map(|e| {
                        e.action
                            .map(|a| self.keybinds.hint_for(a))
                            .unwrap_or_default()
                    })
                    .collect();
            }
            A::DeletePlaylist => {
                if self.state.focus == crate::ui::Focus::Playlists {
                    let idx = self.state.playlist_list.selected();
                    let is_local_folder = idx
                        .and_then(|i| self.state.playlists.get(i))
                        .is_some_and(|p| p.uri.starts_with("local:folder:"));
                    if is_local_folder {
                        self.state.status_msg = Some(crate::ui::StatusMsg::info(
                            "Cannot delete a local folder".to_string(),
                        ));
                        return;
                    }
                    if !self.spotify_enabled {
                        self.state.status_msg = Some(crate::ui::StatusMsg::info(
                            "Spotify is disabled in config.toml".to_string(),
                        ));
                    } else if !self
                        .spotify
                        .authenticated
                        .load(std::sync::atomic::Ordering::Relaxed)
                    {
                        self.state.status_msg = Some(crate::ui::StatusMsg::info(
                            "Spotify not connected - press t > Account > Spotify to connect"
                                .to_string(),
                        ));
                    } else {
                        let playlist = idx.and_then(|i| self.state.playlists.get(i));
                        match playlist {
                            Some(p) if !p.name.is_empty() => {
                                self.state.confirm = Some(
                                    crate::ui::ConfirmDialog::new(
                                        format!("Unfollow playlist \"{}\"?", p.name),
                                        crate::ui::ConfirmAction::DeletePlaylist,
                                    )
                                    .with_target_id(p.id.clone()),
                                );
                            }
                            _ => {
                                self.state.status_msg = Some(crate::ui::StatusMsg::info(
                                    "No playlist selected".to_string(),
                                ));
                            }
                        }
                    }
                } else {
                    self.state.status_msg = Some(crate::ui::StatusMsg::info(
                        "Focus on Playlists tab to delete".to_string(),
                    ));
                }
            }
            A::ToggleDebug => {
                self.debug_overlay.toggle_visible();
                self.needs_redraw = true;
                self.force_clear = true;
            }
            A::ScrollUp => {
                if (self.state.fullscreen_player || self.state.show_lyrics)
                    && self
                        .state
                        .playback
                        .lyrics
                        .as_ref()
                        .map(|l| !l.is_synced)
                        .unwrap_or(false)
                {
                    self.state.playback.lyrics_scroll =
                        self.state.playback.lyrics_scroll.saturating_sub(4);
                } else if !self.state.fullscreen_player {
                    self.state.nav_up();
                }
            }
            A::ScrollDown => {
                if (self.state.fullscreen_player || self.state.show_lyrics)
                    && self
                        .state
                        .playback
                        .lyrics
                        .as_ref()
                        .map(|l| !l.is_synced)
                        .unwrap_or(false)
                {
                    self.state.playback.lyrics_scroll =
                        self.state.playback.lyrics_scroll.saturating_add(4);
                } else if !self.state.fullscreen_player {
                    self.state.nav_down();
                    self.maybe_load_more();
                }
            }
            A::FocusLibrary => self.state.focus = crate::ui::Focus::Library,
            A::FocusPlaylists => self.state.focus = crate::ui::Focus::Playlists,
            A::FocusTracks => self.state.focus = crate::ui::Focus::Tracks,
            A::FocusQueue => self.state.focus = crate::ui::Focus::Queue,
            A::JumpToPlaying => {
                self.jump_to_playing();
            }
            A::JumpToArtistAlbum => {
                self.open_jump_menu();
            }
            A::Quit => {
                self.should_quit = true;
            }
            A::LoopSetA => self.ab_loop_set_a(),
            A::LoopSetB => self.ab_loop_set_b(),
            A::LoopClear => self.ab_loop_clear(),
            A::SpeedDown => self.adjust_speed(-0.1),
            A::SpeedUp => self.adjust_speed(0.1),
            A::SpeedReset => self.reset_speed(),
            A::QueueMoveUp => self.queue_move(-1),
            A::QueueMoveDown => self.queue_move(1),
            A::QueueClear => {
                if self.state.queue_items.is_empty() {
                    self.state.status_msg =
                        Some(crate::ui::StatusMsg::info("Queue is empty".to_string()));
                } else {
                    self.state.confirm = Some(crate::ui::ConfirmDialog::new(
                        "Clear all queued tracks?",
                        crate::ui::ConfirmAction::ClearQueue,
                    ));
                }
            }
            A::QueueSave => self.queue_save(),
        }
    }
}
