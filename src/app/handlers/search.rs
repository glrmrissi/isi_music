use std::sync::Arc;

use anyhow::Result;
use crossterm::event::{KeyCode, KeyModifiers};

use crate::App;
use crate::app::deferred::AppEvent;
use crate::app::fetcher::StreamEvent;
use crate::spotify::FullSearchResults;
use crate::ui::{Focus, SearchResults};

impl App {
    pub fn handle_quick_search_key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        if matches!(
            self.keybinds.lookup(code, modifiers),
            Some(crate::keybinds::Action::QuickSearch)
        ) {
            self.state.quick_search_active = false;
            return;
        }
        if modifiers.contains(KeyModifiers::CONTROL) {
            match code {
                KeyCode::Char('c') => self.should_quit = true,
                KeyCode::Char('u') => {
                    self.state.quick_search_query.clear();
                    self.state.apply_quick_filter();
                }
                _ => {}
            }
            return;
        }
        if modifiers.contains(KeyModifiers::ALT) {
            return;
        }
        match code {
            KeyCode::Esc => self.state.cancel_quick_search(),
            KeyCode::Enter => {
                self.state.quick_search_active = false;
                self.state.apply_quick_filter();
            }
            KeyCode::Backspace => self.state.quick_search_pop(),
            KeyCode::Char(c) if !c.is_control() => {
                self.state.quick_search_push(c);
            }
            _ => {}
        }
    }

    pub fn handle_search_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> Result<()> {
        match code {
            KeyCode::Esc => {
                self.fetcher.cancel_all_pending(&mut self.state);
                self.state.cancel_search();
                self.last_live_query.clear();
            }
            KeyCode::Enter => {
                let query = self.state.search_query.trim().to_string();
                if query.is_empty() {
                    self.fetcher.cancel_all_pending(&mut self.state);
                    self.state.cancel_search();
                    self.last_live_query.clear();
                } else if query == self.last_live_query && self.state.search_results.is_some() {
                    self.state.search_active = false;
                } else {
                    self.submit_search(query, true);
                }
            }
            KeyCode::Up => self.state.nav_up(),
            KeyCode::Down => self.state.nav_down(),
            KeyCode::Backspace => {
                self.state.search_pop();
                if self.state.search_query.is_empty() {
                    self.clear_live_results();
                }
                self.bump_live_search();
            }
            KeyCode::Tab => {}
            KeyCode::Char('c') if modifiers.contains(KeyModifiers::CONTROL) => {
                if self.state.search_query.is_empty() {
                    self.should_quit = true;
                } else if super::dispatch_helpers::clipboard_copy(&self.state.search_query) {
                    self.state.status_msg = Some(crate::ui::StatusMsg::info(
                        "Copied search query".to_string(),
                    ));
                }
            }
            KeyCode::Char('v') if modifiers.contains(KeyModifiers::CONTROL) => {
                let tx = self.app_event_tx.clone();
                tokio::task::spawn_blocking(move || {
                    if let Ok(mut cb) = arboard::Clipboard::new()
                        && let Ok(text) = cb.get_text()
                    {
                        let _ = tx.send(AppEvent::apply(move |app| {
                            for c in text.chars() {
                                if !c.is_control() {
                                    app.state.search_push(c);
                                }
                            }
                            app.bump_live_search();
                        }));
                    }
                });
            }
            KeyCode::Char('u') if modifiers.contains(KeyModifiers::CONTROL) => {
                self.state.search_query.clear();
                self.clear_live_results();
                self.bump_live_search();
            }
            KeyCode::Char('p') if modifiers.contains(KeyModifiers::CONTROL) => {
                self.state.history_nav(true);
            }
            KeyCode::Char('n') if modifiers.contains(KeyModifiers::CONTROL) => {
                self.state.history_nav(false);
            }
            KeyCode::Char(_c) if modifiers.contains(KeyModifiers::CONTROL) => {}
            KeyCode::Char(c) => {
                self.state.search_push(c);
                self.bump_live_search();
            }
            _ => {}
        }
        Ok(())
    }

    pub(crate) fn bump_live_search(&mut self) {
        self.live_search_deadline =
            Some(std::time::Instant::now() + std::time::Duration::from_millis(350));
    }

    fn clear_live_results(&mut self) {
        self.fetcher.cancel_all_pending(&mut self.state);
        self.state.search_results = None;
        if self.state.focus == Focus::Search
            && let Some(f) = self.state.pre_search_focus
        {
            self.state.focus = f;
        }
    }

    pub(crate) fn submit_search(&mut self, query: String, close_input: bool) {
        if close_input {
            self.state.push_search_history(&query);
            self.fetcher.cancel_all_pending(&mut self.state);
            self.state.active_playlist_id = None;
            self.state.active_playlist_uri = None;
        }
        self.last_live_query = query.clone();
        if !self.state.spotify_enabled {
            self.search_local_files(&query);
            return;
        }
        if !self
            .spotify
            .authenticated
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Search requires Spotify".to_string(),
            ));
            self.state.search_active = false;
            return;
        }
        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
            "Searching \"{query}\"..."
        )));
        if close_input {
            self.state.search_active = false;
        }
        self.state.loading = true;
        let spotify = Arc::clone(&self.spotify);
        let q = query.clone();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.fetcher.stream_rx = Some(rx);
        tokio::spawn(async move {
            match spotify.search_all(&q).await {
                Ok(results) => {
                    let _ = tx.send(StreamEvent::SearchInitial {
                        query: q,
                        results: Box::new(results),
                    });
                }
                Err(e) => {
                    tracing::error!("Search failed for \"{q}\": {e:#}");
                    let _ = tx.send(StreamEvent::Error(format!("{e:#}")));
                }
            }
            let _ = tx.send(StreamEvent::Done);
        });
    }

    fn ensure_local_tree_loaded(&mut self) {
        let cfg = crate::config::AppConfig::load().unwrap_or_default();
        let raw_dir = match cfg.local.music_dir {
            Some(d) => d,
            None => return,
        };
        let dir = if raw_dir.starts_with('~') {
            if let Some(home) = dirs::home_dir() {
                home.join(&raw_dir[2..])
            } else {
                std::path::PathBuf::from(&raw_dir)
            }
        } else {
            std::path::PathBuf::from(&raw_dir)
        };
        if !dir.exists() {
            return;
        }
        let Some(scan_guard) = self.fetcher.try_start_local_scan() else {
            return;
        };

        let tx = self.app_event_tx.clone();
        tokio::task::spawn_blocking(move || {
            let _scan_guard = scan_guard;
            let nodes = crate::app::library::scan_local_files(&dir);
            let _ = tx.send(AppEvent::apply(move |app| {
                app.state.local_tree = crate::ui::LocalFileTree::new(nodes);
            }));
        });
    }

    pub(crate) fn search_local_files(&mut self, query: &str) {
        if self.state.local_tree.all_nodes.is_empty() {
            self.fetcher.pending_local_search = Some(query.to_string());
            self.ensure_local_tree_loaded();
            if self.state.local_tree.all_nodes.is_empty() {
                self.state.status_msg = Some(crate::ui::StatusMsg::info(
                    "Scanning local files…".to_string(),
                ));
                return;
            }
            self.fetcher.pending_local_search = None;
        }
        self.finish_local_search(query);
    }

    pub(crate) fn finish_local_search(&mut self, query: &str) {
        let mut music_dir_missing = false;
        if self.state.local_tree.all_nodes.is_empty() {
            music_dir_missing = crate::config::AppConfig::load()
                .unwrap_or_default()
                .local
                .music_dir
                .is_none();
        }
        let query_lower = query.to_lowercase();
        let all_tracks = self.state.local_tree.all_tracks_flat();
        let mut scored: Vec<(i64, _)> = all_tracks
            .into_iter()
            .filter_map(|t| {
                let score = [&t.name, &t.artist, &t.album]
                    .into_iter()
                    .filter_map(|s| crate::utils::fuzzy::fuzzy_score(s, &query_lower))
                    .max()?;
                Some((score, t))
            })
            .collect();
        scored.sort_by_key(|s| std::cmp::Reverse(s.0));
        let matched: Vec<_> = scored.into_iter().map(|(_, t)| t).collect();
        let total = matched.len() as u32;
        let results = FullSearchResults {
            tracks: matched,
            tracks_total: total,
            ..FullSearchResults::empty()
        };
        self.state.search_results = Some(SearchResults::new(query.to_string(), results));
        if let Some(sr) = &mut self.state.search_results {
            sr.local_only = true;
        }
        self.state.tracks.clear();
        self.state.rebuild_sort_indices();
        self.state.active_playlist_id = None;
        self.state.active_playlist_uri = None;
        self.state.search_active = false;
        self.state.focus = Focus::Search;
        self.state.status_msg = if music_dir_missing {
            let path = crate::config::config_path()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| "config.toml".to_string());
            Some(crate::ui::StatusMsg::info(format!(
                "Set [local] music_dir in {path}"
            )))
        } else if total == 0 {
            Some(crate::ui::StatusMsg::info(format!(
                "No local results for \"{query}\""
            )))
        } else {
            Some(crate::ui::StatusMsg::info(format!(
                "{total} local results for \"{query}\""
            )))
        };
    }

    pub fn handle_confirm_key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        if modifiers.contains(KeyModifiers::CONTROL) && matches!(code, KeyCode::Char('c')) {
            self.should_quit = true;
            return;
        }
        if modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return;
        }
        match code {
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                self.execute_confirm_action();
            }
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc | KeyCode::Enter => {
                self.state.confirm = None;
                self.state.status_msg = Some(crate::ui::StatusMsg::info("Cancelled".to_string()));
            }
            _ => {}
        }
    }

    fn execute_confirm_action(&mut self) {
        use crate::ui::ConfirmAction;
        let Some(dialog) = self.state.confirm.take() else {
            return;
        };
        match dialog.action {
            ConfirmAction::DeletePlaylist => self.confirm_delete_playlist(dialog.target_id),
            ConfirmAction::RemoveFromPlaylist => {
                self.confirm_remove_from_playlist(dialog.target_id, dialog.track_uri);
            }
            ConfirmAction::ClearAllCache => {
                self.state.status_msg = Some(crate::ui::StatusMsg::info(
                    "Clearing all caches...".to_string(),
                ));
                let cm = self
                    .settings_panel
                    .as_ref()
                    .map(|p| p.cache_manager.clone());
                let library_cache = self.spotify.library_cache.clone();
                let tx = self.app_event_tx.clone();
                if let Some(cm) = cm {
                    tokio::spawn(async move {
                        let _ = cm.clear_all().await;
                        library_cache.clear_all_library_cache();
                        let stats = cm.get_stats().await;
                        let _ = tx.send(AppEvent::apply(move |app| {
                            if let Some(panel) = app.settings_panel.as_mut() {
                                panel.cache_stats = Some(stats);
                            }
                            app.state.status_msg =
                                Some(crate::ui::StatusMsg::info("All caches cleared".to_string()));
                        }));
                    });
                } else {
                    library_cache.clear_all_library_cache();
                    self.state.status_msg =
                        Some(crate::ui::StatusMsg::info("All caches cleared".to_string()));
                }
            }
            ConfirmAction::DisconnectLastfm => self.toggle_lastfm_scrobbling(),
            ConfirmAction::ClearQueue => self.queue_clear(),
        }
    }

    fn confirm_delete_playlist(&mut self, target_id: Option<String>) {
        let Some(playlist_id) = target_id else {
            return;
        };

        self.state.status_msg = Some(crate::ui::StatusMsg::info(
            "Removing playlist...".to_string(),
        ));
        let spotify = Arc::clone(&self.spotify);
        let tx = self.app_event_tx.clone();
        let pid = playlist_id.clone();
        tokio::spawn(async move {
            let result = spotify.unfollow_playlist(&pid).await;
            let _ = tx.send(AppEvent::apply(move |app| match result {
                Ok(_) => {
                    app.state.playlists.retain(|p| p.id != playlist_id);
                    app.spotify
                        .library_cache
                        .delete_key_pattern(&format!("playlist:{}:%", playlist_id));
                    if app.state.active_playlist_id.as_deref() == Some(&playlist_id) {
                        app.state.active_playlist_id = None;
                        app.state.active_playlist_uri = None;
                        app.state.tracks.clear();
                        app.state.sorted_track_indices.clear();
                        app.state.track_list.select(None);
                        if let Some(entry) = app.state.pop_nav() {
                            app.state.active_content = entry.active_content;
                            app.state.focus = entry.focus;
                        }
                    }
                    let new_len = app.state.playlists.len();
                    let sel = app.state.playlist_list.selected().unwrap_or(0);
                    if sel >= new_len && new_len > 0 {
                        app.state.playlist_list.select(Some(new_len - 1));
                    }
                    app.state.status_msg =
                        Some(crate::ui::StatusMsg::info("Playlist removed".to_string()));
                }
                Err(e) => {
                    app.state.status_msg =
                        Some(crate::ui::StatusMsg::error(format!("Unfollow failed: {e}")));
                }
            }));
        });
    }
}
