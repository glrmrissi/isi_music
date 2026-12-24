use anyhow::Result;
use crossterm::event::{KeyCode, KeyModifiers};

use crate::App;

fn smtc_toggle_index() -> usize {
    #[cfg(windows)]
    {
        #[cfg(all(feature = "album-art", feature = "palette"))]
        {
            12
        }
        #[cfg(all(feature = "album-art", not(feature = "palette")))]
        {
            11
        }
        #[cfg(not(feature = "album-art"))]
        {
            10
        }
    }
    #[cfg(not(windows))]
    {
        usize::MAX
    }
}

fn media_keys_toggle_index() -> usize {
    #[cfg(windows)]
    {
        smtc_toggle_index() + 1
    }
    #[cfg(not(windows))]
    {
        usize::MAX
    }
}

impl App {
    fn request_lastfm_toggle(&mut self) {
        if self.state.lastfm_connected {
            self.state.confirm = Some(crate::ui::ConfirmDialog::new(
                "Disconnect Last.fm? Saved credentials will be removed",
                crate::ui::ConfirmAction::DisconnectLastfm,
            ));
        } else {
            self.toggle_lastfm_scrobbling();
        }
    }

    pub fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> Result<()> {
        self.state.clear_transient_status();

        if self.state.confirm.is_some() {
            self.handle_confirm_key(code, modifiers);
            return Ok(());
        }

        if self.state.jump_menu.is_some() {
            self.handle_jump_menu_key(code, modifiers);
            return Ok(());
        }

        if code == KeyCode::Backspace
            && !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            && self.try_reopen_jump_menu()
        {
            return Ok(());
        }

        if self.state.help_open {
            match code {
                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('?') => {
                    self.state.help_open = false;
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    self.state.help_scroll = self.state.help_scroll.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.state.help_scroll = self.state.help_scroll.saturating_add(1);
                }
                KeyCode::PageUp => {
                    self.state.help_scroll = self.state.help_scroll.saturating_sub(10);
                }
                KeyCode::PageDown => {
                    self.state.help_scroll = self.state.help_scroll.saturating_add(10);
                }
                _ => {}
            }
            return Ok(());
        }

        if self.state.add_to_playlist_mode {
            self.handle_add_to_playlist_key(code, modifiers);
            return Ok(());
        }

        if self.state.command_mode {
            self.handle_command_mode_key(code, modifiers);
            return Ok(());
        }

        if self.state.quick_search_active {
            self.handle_quick_search_key(code, modifiers);
            return Ok(());
        }

        if self.state.search_active {
            self.handle_search_key(code, modifiers)?;
            return Ok(());
        }

        let settings_open = self.settings_panel.as_ref().is_some_and(|p| p.visible);

        if settings_open {
            use crate::ui::options::{SettingsAction, SettingsSection};

            let editing_path = self
                .settings_panel
                .as_ref()
                .is_some_and(|p| p.music_dir_editing);

            if !editing_path {
                if matches!(
                    self.keybinds.lookup(code, modifiers),
                    Some(crate::keybinds::Action::OptionsPanel)
                ) {
                    if let Some(p) = self.settings_panel.as_mut() {
                        p.visible = false;
                        p.save_config();
                    }
                    self.state.status_msg = Some(crate::ui::StatusMsg::info(
                        "Settings panel closed".to_string(),
                    ));
                    return Ok(());
                }

                let in_cache = self
                    .settings_panel
                    .as_ref()
                    .is_some_and(|p| p.focused_section == SettingsSection::Cache);
                let unmodified = !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
                let panel_key = unmodified
                    && (matches!(
                        code,
                        KeyCode::Up
                            | KeyCode::Down
                            | KeyCode::Left
                            | KeyCode::Right
                            | KeyCode::Tab
                            | KeyCode::BackTab
                            | KeyCode::Enter
                            | KeyCode::Esc
                            | KeyCode::Char('j' | 'k' | 'h' | 'l')
                    ) || (in_cache
                        && matches!(
                            code,
                            KeyCode::Char('c' | 'C' | 'r' | 'R' | 'f' | 'F' | 'p' | 'P')
                        )));
                if !panel_key {
                    return Ok(());
                }
            }

            if let Some(ref mut panel) = self.settings_panel {
                let was_editing = panel.music_dir_editing;
                match panel.handle_key(code, modifiers) {
                    SettingsAction::Close => {
                        panel.visible = false;
                        panel.save_config();
                        self.state.status_msg = Some(crate::ui::StatusMsg::info(
                            "Settings panel closed".to_string(),
                        ));
                    }
                    SettingsAction::ToggleItem => match panel.focused_section {
                        SettingsSection::General => {
                            let idx = panel.selected_item;
                            #[cfg(feature = "album-art")]
                            if idx == 0 {
                                self.state.show_album_art = !self.state.show_album_art;
                                panel.config.ui.show_cover_images = Some(self.state.show_album_art);
                                panel.save_config();
                                self.state.status_msg = Some(crate::ui::StatusMsg::info(
                                    if self.state.show_album_art {
                                        "Cover images enabled".to_string()
                                    } else {
                                        "Cover images disabled".to_string()
                                    },
                                ));
                                return Ok(());
                            }
                            #[cfg(feature = "album-art")]
                            if idx == 1 {
                                self.state.show_track_thumbs = !self.state.show_track_thumbs;
                                panel.config.ui.track_thumbnails =
                                    Some(self.state.show_track_thumbs);
                                panel.save_config();
                                self.state.status_msg = Some(crate::ui::StatusMsg::info(
                                    if self.state.show_track_thumbs {
                                        "Track thumbnails enabled".to_string()
                                    } else {
                                        "Track thumbnails disabled".to_string()
                                    },
                                ));
                                return Ok(());
                            }
                            #[cfg(feature = "album-art")]
                            let idx = idx - 2;
                            match idx {
                                0 => {
                                    let v = !panel.config.enable_lyrics();
                                    panel.config.ui.enable_lyrics = Some(v);
                                    panel.save_config();
                                    self.enable_lyrics = v;
                                    self.state.status_msg =
                                        Some(crate::ui::StatusMsg::info(if v {
                                            "Lyrics fetching enabled".to_string()
                                        } else {
                                            "Lyrics fetching disabled".to_string()
                                        }));
                                }
                                1 => {
                                    self.state.show_lyrics = !self.state.show_lyrics;
                                    panel.config.ui.show_lyrics = Some(self.state.show_lyrics);
                                    panel.save_config();
                                    if self.state.show_lyrics && self.enable_lyrics {
                                        self.fetcher.ensure_lyrics(&self.debug_overlay);
                                    }
                                    self.state.status_msg = Some(crate::ui::StatusMsg::info(
                                        if !self.state.show_lyrics {
                                            "Lyrics panel off".to_string()
                                        } else if self.enable_lyrics {
                                            "Lyrics panel on".to_string()
                                        } else {
                                            "Lyrics panel on (fetching disabled in Settings)"
                                                .to_string()
                                        },
                                    ));
                                }
                                2 => {
                                    self.state.show_visualizer = !self.state.show_visualizer;
                                    panel.config.ui.show_visualizer =
                                        Some(self.state.show_visualizer);
                                    panel.save_config();
                                    if let Some(player) = &mut self.player_mgr.player {
                                        player.set_visualizer_enabled(self.state.show_visualizer);
                                    }
                                    self.state.status_msg = Some(crate::ui::StatusMsg::info(
                                        if self.state.show_visualizer {
                                            "Visualizer enabled".to_string()
                                        } else {
                                            "Visualizer disabled".to_string()
                                        },
                                    ));
                                }
                                3 => {
                                    self.state.mono_audio = !self.state.mono_audio;
                                    panel.config.audio.mono = self.state.mono_audio;
                                    panel.save_config();
                                    if let Some(player) = &mut self.player_mgr.player {
                                        player.set_mono_enabled(self.state.mono_audio);
                                    }
                                    if let Some(player) = &mut self.player_mgr.parked_player {
                                        player.set_mono_enabled(self.state.mono_audio);
                                    }
                                    self.state.status_msg = Some(crate::ui::StatusMsg::info(
                                        if self.state.mono_audio {
                                            "Mono audio enabled".to_string()
                                        } else {
                                            "Mono audio disabled".to_string()
                                        },
                                    ));
                                }
                                4 => {
                                    self.state.compact_mode = !self.state.compact_mode;
                                    panel.config.ui.compact_mode_default =
                                        Some(self.state.compact_mode);
                                    panel.save_config();
                                    self.state.status_msg = Some(crate::ui::StatusMsg::info(
                                        if self.state.compact_mode {
                                            "Compact mode on".to_string()
                                        } else {
                                            "Compact mode off".to_string()
                                        },
                                    ));
                                }
                                5 => {
                                    self.state.show_breadcrumb = !self.state.show_breadcrumb;
                                    panel.config.ui.show_breadcrumb =
                                        Some(self.state.show_breadcrumb);
                                    panel.save_config();
                                    self.state.status_msg = Some(crate::ui::StatusMsg::info(
                                        if self.state.show_breadcrumb {
                                            "Breadcrumb on".to_string()
                                        } else {
                                            "Breadcrumb off".to_string()
                                        },
                                    ));
                                }
                                6 => {
                                    self.state.show_ascii_art = !self.state.show_ascii_art;
                                    match self.theme_mgr.set_ascii_art(self.state.show_ascii_art) {
                                        Ok(()) => {
                                            self.state.status_msg =
                                                Some(crate::ui::StatusMsg::info(
                                                    if self.state.show_ascii_art {
                                                        "ASCII art enabled".to_string()
                                                    } else {
                                                        "ASCII art disabled".to_string()
                                                    },
                                                ));
                                        }
                                        Err(e) => {
                                            self.state.status_msg = Some(
                                                crate::ui::StatusMsg::info(format!(
                                                    "ASCII art toggled but theme.toml save failed: {e}"
                                                )),
                                            );
                                        }
                                    }
                                }
                                7 => {
                                    let v = !self.ui.theme_snapshot().transparent_background;
                                    self.ui.set_transparent_background(v);
                                    match self.theme_mgr.set_transparent_background(v) {
                                        Ok(()) => {
                                            self.state.status_msg =
                                                Some(crate::ui::StatusMsg::info(if v {
                                                    "Transparent background enabled".to_string()
                                                } else {
                                                    "Transparent background disabled".to_string()
                                                }));
                                        }
                                        Err(e) => {
                                            self.state.status_msg = Some(
                                                crate::ui::StatusMsg::info(format!(
                                                    "Background toggled but theme.toml save failed: {e}"
                                                )),
                                            );
                                        }
                                    }
                                }
                                8 => {
                                    self.request_lastfm_toggle();
                                }
                                9 => {
                                    let v = !panel.config.autoplay_enabled();
                                    panel.config.ui.autoplay = Some(v);
                                    self.player_mgr.autoplay_enabled = v;
                                    panel.save_config();
                                    self.state.status_msg =
                                        Some(crate::ui::StatusMsg::info(if v {
                                            "Autoplay enabled".to_string()
                                        } else {
                                            "Autoplay disabled".to_string()
                                        }));
                                }
                                #[cfg(all(feature = "album-art", feature = "palette"))]
                                10 => {
                                    let enabled = !self.theme_mgr.reactive_theme_enabled();
                                    if let Err(e) = self.theme_mgr.toggle_reactive(enabled) {
                                        self.state.status_msg = Some(crate::ui::StatusMsg::error(
                                            format!("Failed to toggle reactive theme: {e}"),
                                        ));
                                    } else {
                                        self.state.reactive_theme_enabled = enabled;
                                        #[cfg(all(feature = "palette", feature = "album-art"))]
                                        if enabled {
                                            self.theme_mgr.set_reactive_toggle_pending(true);
                                            if let Some(swatches) = self.theme_mgr.swatches_clone()
                                            {
                                                self.theme_mgr.start_reactive(&swatches, &self.ui);
                                            } else {
                                                self.fetcher.last_art_uri.clear();
                                            }
                                        } else {
                                            let restored = self.theme_mgr.disable_reactive();
                                            self.ui = crate::ui::Ui::new(
                                                restored,
                                                self.debug_overlay.clone(),
                                            );
                                        }
                                        self.state.status_msg = Some(crate::ui::StatusMsg::info(
                                            if enabled {
                                                "Reactive theme enabled: colors will adapt to album art"
                                                .to_string()
                                            } else {
                                                "Reactive theme disabled".to_string()
                                            },
                                        ));
                                    }
                                }
                                n if n == smtc_toggle_index() => {
                                    #[cfg(windows)]
                                    {
                                        let v = !panel.config.smtc_enabled();
                                        panel.config.options.smtc_enabled = Some(v);
                                        panel.save_config();
                                        self.state.status_msg =
                                            Some(crate::ui::StatusMsg::info(if v {
                                                "SMTC enabled (restart to apply)".to_string()
                                            } else {
                                                "SMTC disabled (restart to apply)".to_string()
                                            }));
                                    }
                                    #[cfg(not(windows))]
                                    {
                                        let _ = n;
                                    }
                                }
                                n if n == media_keys_toggle_index() => {
                                    #[cfg(windows)]
                                    {
                                        let v = !panel.config.media_keys_enabled();
                                        panel.config.options.media_keys_enabled = Some(v);
                                        panel.save_config();
                                        self.state.status_msg =
                                            Some(crate::ui::StatusMsg::info(if v {
                                                "Media hotkeys enabled (restart to apply)"
                                                    .to_string()
                                            } else {
                                                "Media hotkeys disabled (restart to apply)"
                                                    .to_string()
                                            }));
                                    }
                                    #[cfg(not(windows))]
                                    {
                                        let _ = n;
                                    }
                                }
                                _ => {}
                            }
                        }
                        SettingsSection::Account => {
                            let spotify_offset = if panel.config.spotify_enabled() { 0 } else { 2 };
                            let idx = panel.selected_item + spotify_offset;
                            if idx == 1 {
                                let next = if panel.config.soloist_backend() {
                                    "librespot"
                                } else {
                                    "soloist"
                                };
                                panel.config.spotify.backend = Some(next.to_string());
                                panel.save_config();
                                self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                                    "Streaming backend set to {next} (restart to apply)"
                                )));
                            } else if idx == 4 {
                                let v = !panel.config.discord.enabled.unwrap_or(false);
                                panel.config.discord.enabled = Some(v);
                                panel.save_config();
                                self.state.status_msg = Some(crate::ui::StatusMsg::info(if v {
                                    "Discord Rich Presence enabled".to_string()
                                } else {
                                    "Discord Rich Presence disabled".to_string()
                                }));
                            }
                        }
                        _ => {}
                    },
                    SettingsAction::EqChanged => {
                        let gains = panel.config.audio.eq_gains;
                        self.state.eq_gains = gains;
                        if let Some(player) = &mut self.player_mgr.player {
                            player.set_eq_gains(gains);
                        }
                        if let Some(player) = &mut self.player_mgr.parked_player {
                            player.set_eq_gains(gains);
                        }
                        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                            "EQ: {}",
                            crate::audio::eq::preset_name(&gains)
                        )));
                        self.needs_redraw = true;
                    }
                    SettingsAction::ClearAllCache => {
                        self.state.confirm = Some(crate::ui::ConfirmDialog::new(
                            "Clear all caches? This removes search, library and lyrics caches",
                            crate::ui::ConfirmAction::ClearAllCache,
                        ));
                    }
                    SettingsAction::CleanupExpired => {
                        let cm = panel.cache_manager.clone();
                        let tx = self.app_event_tx.clone();
                        self.state.status_msg = Some(crate::ui::StatusMsg::info(
                            "Cleaning expired cache entries…".to_string(),
                        ));
                        tokio::spawn(async move {
                            let _ = cm.cleanup_expired().await;
                            let stats = cm.get_stats().await;
                            let _ = tx.send(crate::app::deferred::AppEvent::apply(move |app| {
                                if let Some(p) = app.settings_panel.as_mut() {
                                    p.cache_stats = Some(stats);
                                }
                                app.state.status_msg = Some(crate::ui::StatusMsg::info(
                                    "Expired cache entries cleaned up".to_string(),
                                ));
                            }));
                        });
                    }
                    SettingsAction::RefreshStats => {
                        let tx = self.app_event_tx.clone();
                        panel.load_cache_stats(&tx);
                        self.state.status_msg = Some(crate::ui::StatusMsg::info(
                            "Cache stats refresh requested".to_string(),
                        ));
                    }
                    SettingsAction::RefreshPlaylists => {
                        if !self.spotify_enabled {
                            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                                "Spotify is disabled in config.toml".to_string(),
                            ));
                        } else if self
                            .spotify
                            .authenticated
                            .load(std::sync::atomic::Ordering::Relaxed)
                        {
                            self.fetcher.cancel_all_pending(&mut self.state);
                            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                                "Refreshing playlists…".to_string(),
                            ));
                            self.state.loading = true;
                            let spotify = std::sync::Arc::clone(&self.spotify);
                            let (tx, rx) = tokio::sync::oneshot::channel();
                            self.fetcher.pending_fetch = Some(rx);
                            tokio::spawn(async move {
                                let result =
                                    spotify.fetch_playlists().await.map_err(|e| e.to_string());
                                let _ = tx.send(crate::app::fetcher::FetchResult::PlaylistRefresh(
                                    result,
                                ));
                            });
                        } else {
                            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                                "Spotify not connected - press t > Account > Spotify to connect"
                                    .to_string(),
                            ));
                        }
                    }
                    SettingsAction::SetupSpotify => {
                        self.toggle_spotify_auth();
                    }
                    SettingsAction::SetupLastfm => {
                        self.request_lastfm_toggle();
                    }
                    SettingsAction::EditMusicDir => {
                        self.state.status_msg = Some(crate::ui::StatusMsg::action(
                            "Type the music dir path, Enter to save, empty cancels".to_string(),
                        ));
                    }
                    SettingsAction::SaveMusicDir => {
                        self.state.status_msg = Some(crate::ui::StatusMsg::info(
                            "Music dir saved. Select Local Files and press Enter to scan"
                                .to_string(),
                        ));
                        self.needs_redraw = true;
                    }
                    SettingsAction::JumpToLibrary(idx) => {
                        panel.visible = false;
                        self.state.focus = crate::ui::Focus::Library;
                        self.state.library_list.select(Some(idx));
                        if self.handle_library_item(idx) && !self.player_mgr.session_reconnecting {
                            self.player_mgr.session_reconnecting = true;
                            self.reconnect_player();
                        }
                    }
                    SettingsAction::None => {
                        if was_editing && !panel.music_dir_editing {
                            self.state.status_msg = None;
                        }
                    }
                }
            }
            return Ok(());
        }

        if let Some(action) = self.keybinds.lookup(code, modifiers) {
            self.dispatch(action);
        }

        Ok(())
    }
}
