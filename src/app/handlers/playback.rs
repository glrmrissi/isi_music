use tracing::info;

use crate::App;
use crate::app::deferred::AppEvent;

impl App {
    pub(super) fn extract_spotify_content(&self, input: &str) -> Option<(String, String)> {
        let input = input.trim();

        if let Some(start) = input.find("spotify:") {
            let rest = &input[start + 8..];
            if let Some(colon_pos) = rest.find(':') {
                let content_type = &rest[..colon_pos];
                let id_part = &rest[colon_pos + 1..];
                let id = id_part.split(&['?', '/'][..]).next().unwrap_or(id_part);
                if id.len() == 22 {
                    return Some((content_type.to_string(), id.to_string()));
                }
            }
        }

        for content_type in &["track", "playlist", "album", "artist", "episode", "show"] {
            let pattern = format!("{content_type}/");
            if let Some(start) = input.find(&pattern) {
                let id_part = &input[start + pattern.len()..];
                let id = id_part.split(&['?', '/'][..]).next().unwrap_or(id_part);
                if id.len() == 22 {
                    return Some((content_type.to_string(), id.to_string()));
                }
            }
        }

        if input.len() == 22 && input.chars().all(|c| c.is_alphanumeric()) {
            return Some(("track".to_string(), input.to_string()));
        }

        None
    }

    fn spotify_play_guard(&mut self) -> bool {
        if !self.spotify_enabled {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Spotify is disabled in config.toml".to_string(),
            ));
            return false;
        }
        if !self
            .spotify
            .authenticated
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            self.state.status_msg = Some(crate::ui::StatusMsg::error(
                "Spotify not connected - press t > Account > Spotify to connect".to_string(),
            ));
            return false;
        }
        true
    }

    pub fn play_spotify_content(&mut self, content_type: &str, id: &str) {
        match content_type {
            "track" => self.play_track_by_id(id),
            "playlist" => self.play_playlist_by_id(id),
            "album" => self.play_album_by_id(id),
            "artist" => self.play_artist_by_id(id),
            _ => {
                self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                    "Unsupported content type: {content_type}"
                )))
            }
        }
    }

    fn play_track_by_id(&mut self, track_id: &str) {
        if !self.spotify_play_guard() {
            return;
        }

        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
            "Loading track {track_id}..."
        )));
        let track_uri = format!("spotify:track:{track_id}");
        info!("Attempting to play track: {track_uri}");

        let spotify = std::sync::Arc::clone(&self.spotify);
        let tx = self.app_event_tx.clone();
        let id = track_id.to_string();
        tokio::spawn(async move {
            let result = spotify.fetch_track_summary(&id).await;
            let _ = tx.send(AppEvent::apply(move |app| {
                let track = result.unwrap_or_else(|_| crate::spotify::TrackSummary {
                    name: format!("Track {id}"),
                    artist: String::new(),
                    album: String::new(),
                    duration_ms: 0,
                    uri: track_uri,
                    cover_path: None,
                    thumb_url: None,
                    added_at: None,
                });
                app.activate_spotify_player();
                app.act_play_spotify_single(track);
            }));
        });
    }

    fn play_playlist_by_id(&mut self, playlist_id: &str) {
        if !self.spotify_play_guard() {
            return;
        }

        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
            "Loading playlist {playlist_id}..."
        )));

        let spotify = std::sync::Arc::clone(&self.spotify);
        let tx = self.app_event_tx.clone();
        let id = playlist_id.to_string();
        tokio::spawn(async move {
            let mut tracks = Vec::new();
            let mut uris = Vec::new();
            let mut offset = 0u32;
            let mut first_error: Option<String> = None;
            loop {
                match spotify.fetch_playlist_tracks(&id, offset).await {
                    Ok((batch, total, page_items)) => {
                        if batch.is_empty() {
                            break;
                        }
                        for t in batch {
                            uris.push(t.uri.clone());
                            tracks.push(t);
                        }
                        offset += page_items;
                        if offset >= total || tracks.len() >= 500 {
                            break;
                        }
                    }
                    Err(e) => {
                        if tracks.is_empty() {
                            first_error = Some(format!("{e}"));
                        }
                        break;
                    }
                }
            }
            let _ = tx.send(AppEvent::apply(move |app| {
                if tracks.is_empty() {
                    app.state.status_msg = Some(match first_error {
                        Some(e) => {
                            crate::ui::StatusMsg::error(format!("Failed to load playlist: {e}"))
                        }
                        None => {
                            crate::ui::StatusMsg::info("No tracks found in playlist".to_string())
                        }
                    });
                    return;
                }
                let count = tracks.len();
                app.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                    "Playing playlist ({count} tracks)"
                )));
                app.activate_spotify_player();
                app.state.tracks = tracks.clone();
                app.state.rebuild_sort_indices();
                app.act_play_spotify_queue(uris, tracks, 0);
            }));
        });
    }

    fn play_album_by_id(&mut self, album_id: &str) {
        if !self.spotify_play_guard() {
            return;
        }

        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
            "Loading album {album_id}..."
        )));

        let spotify = std::sync::Arc::clone(&self.spotify);
        let tx = self.app_event_tx.clone();
        let id = album_id.to_string();
        tokio::spawn(async move {
            let mut tracks = Vec::new();
            let mut uris = Vec::new();
            let mut offset = 0u32;
            let mut first_error: Option<String> = None;
            loop {
                match spotify.fetch_album_tracks(&id, offset).await {
                    Ok((batch, total)) => {
                        if batch.is_empty() {
                            break;
                        }
                        let n = batch.len() as u32;
                        for t in batch {
                            uris.push(t.uri.clone());
                            tracks.push(t);
                        }
                        offset += n;
                        if offset >= total || tracks.len() >= 500 {
                            break;
                        }
                    }
                    Err(e) => {
                        if tracks.is_empty() {
                            first_error = Some(format!("{e}"));
                        }
                        break;
                    }
                }
            }
            let _ = tx.send(AppEvent::apply(move |app| {
                if tracks.is_empty() {
                    app.state.status_msg = Some(match first_error {
                        Some(e) => {
                            crate::ui::StatusMsg::error(format!("Failed to load album: {e}"))
                        }
                        None => crate::ui::StatusMsg::info("No tracks found in album".to_string()),
                    });
                    return;
                }
                let count = tracks.len();
                app.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                    "Playing album ({count} tracks)"
                )));
                app.activate_spotify_player();
                app.state.tracks = tracks.clone();
                app.state.rebuild_sort_indices();
                app.act_play_spotify_queue(uris, tracks, 0);
            }));
        });
    }

    fn play_artist_by_id(&mut self, artist_id: &str) {
        if !self.spotify_play_guard() {
            return;
        }

        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
            "Loading artist {artist_id}..."
        )));

        let spotify = std::sync::Arc::clone(&self.spotify);
        let tx = self.app_event_tx.clone();
        let id = artist_id.to_string();
        tokio::spawn(async move {
            let mut tracks = Vec::new();
            let mut uris = Vec::new();
            let mut offset = 0u32;
            let mut first_error: Option<String> = None;
            loop {
                match spotify.fetch_artist_tracks(&id, offset).await {
                    Ok((batch, total)) => {
                        if batch.is_empty() {
                            break;
                        }
                        let n = batch.len() as u32;
                        for t in batch {
                            uris.push(t.uri.clone());
                            tracks.push(t);
                        }
                        offset += n;
                        if offset >= total || tracks.len() >= 100 {
                            break;
                        }
                    }
                    Err(e) => {
                        if tracks.is_empty() {
                            first_error = Some(format!("{e}"));
                        }
                        break;
                    }
                }
            }
            let _ = tx.send(AppEvent::apply(move |app| {
                if tracks.is_empty() {
                    app.state.status_msg = Some(match first_error {
                        Some(e) => crate::ui::StatusMsg::error(format!(
                            "Failed to load artist tracks: {e}"
                        )),
                        None => {
                            crate::ui::StatusMsg::info("No tracks found for artist".to_string())
                        }
                    });
                    return;
                }
                let count = tracks.len();
                app.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                    "Playing artist ({count} tracks)"
                )));
                app.activate_spotify_player();
                app.state.tracks = tracks.clone();
                app.state.rebuild_sort_indices();
                app.act_play_spotify_queue(uris, tracks, 0);
            }));
        });
    }
}
