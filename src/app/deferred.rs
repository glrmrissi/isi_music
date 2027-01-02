mod actions;

use std::time::Instant;

use tracing::{info, warn};

use crate::App;
use crate::player::AudioPlayer;
use crate::utils::debug_overlay::LogLevel;

pub enum AppEvent {
    Apply(Box<dyn FnOnce(&mut App) + Send>),
    PlayerBuilt {
        kind: PlayerBuildKind,
        result: Result<Box<dyn AudioPlayer>, PlayerBuildError>,
    },
}

impl AppEvent {
    pub fn apply<F>(f: F) -> Self
    where
        F: FnOnce(&mut App) + Send + 'static,
    {
        Self::Apply(Box::new(f))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerBuildKind {
    Spotify,
    Local,
    Reconnect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerReadiness {
    Ready,
    Pending,
    Unavailable,
}

#[derive(Debug, Clone)]
pub enum PlayerBuildError {
    PremiumRequired(String),
    AuthMissing(String),
    Unauthorized(String),
    Timeout(String),
    Other(String),
}

impl std::fmt::Display for PlayerBuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PremiumRequired(m)
            | Self::AuthMissing(m)
            | Self::Unauthorized(m)
            | Self::Timeout(m)
            | Self::Other(m) => f.write_str(m),
        }
    }
}

impl PlayerBuildError {
    pub fn from_anyhow(err: anyhow::Error) -> Self {
        let full = format!("{err:#}");
        if err
            .downcast_ref::<crate::player::StreamingAuthError>()
            .is_some()
        {
            return Self::AuthMissing(full);
        }
        if let Some(le) = err.downcast_ref::<librespot_core::Error>() {
            match le.kind {
                librespot_core::error::ErrorKind::Unauthenticated => {
                    return Self::Unauthorized(full);
                }
                librespot_core::error::ErrorKind::PermissionDenied
                    if le.error.downcast_ref::<std::io::Error>().is_none() =>
                {
                    let detail = le.error.to_string();
                    if detail == "Login failed with reason: Premium account required" {
                        return Self::PremiumRequired(full);
                    }
                    if detail == "Login failed with reason: Bad credentials"
                        || detail == "Login failed with reason: Could not validate credentials"
                    {
                        return Self::Unauthorized(full);
                    }
                }
                librespot_core::error::ErrorKind::DeadlineExceeded => {
                    return Self::Timeout(full);
                }
                _ => {}
            }
        }
        if let Some(re) = err.downcast_ref::<reqwest::Error>()
            && re.status() == Some(reqwest::StatusCode::UNAUTHORIZED)
        {
            return Self::Unauthorized(full);
        }
        Self::Other(full)
    }
}

#[derive(Debug)]
pub enum DeferredAction {
    TogglePlay,
    Resume,
    Next,
    Prev,
    ToggleShuffle,
    CycleRepeat,
    PlaySpotifyQueue {
        uris: Vec<String>,
        tracks: Vec<crate::spotify::TrackSummary>,
        index: usize,
    },
    PlayLocalQueue {
        tracks: Vec<crate::spotify::TrackSummary>,
        index: usize,
    },
    PlaySpotifySingle {
        track: Box<crate::spotify::TrackSummary>,
    },
    MercuryPlaylist {
        name: String,
        uri: String,
        playlist_id: String,
    },
}

impl App {
    pub(crate) fn poll_app_events(&mut self) {
        while let Ok(event) = self.app_event_rx.try_recv() {
            match event {
                AppEvent::Apply(f) => f(self),
                AppEvent::PlayerBuilt { kind, result } => {
                    self.handle_player_built(kind, result);
                }
            }
        }
    }

    fn handle_player_built(
        &mut self,
        kind: PlayerBuildKind,
        result: Result<Box<dyn AudioPlayer>, PlayerBuildError>,
    ) {
        self.player_mgr.pending_player_build = None;

        let mut player = match result {
            Ok(p) => p,
            Err(err) => {
                match kind {
                    PlayerBuildKind::Spotify => {
                        self.player_mgr.last_failed_player_attempt = Some(Instant::now());
                        let status = match &err {
                            PlayerBuildError::PremiumRequired(_) => {
                                self.player_mgr.spotify_streaming_disabled = true;
                                "Spotify Premium required for streaming".to_string()
                            }
                            PlayerBuildError::AuthMissing(_) => {
                                "Spotify streaming is not authenticated. Press t > Account > Spotify to connect."
                                    .to_string()
                            }
                            _ => format!("Failed to create Spotify player: {err}"),
                        };
                        self.player_mgr.last_failed_player_error = Some(status.clone());
                        self.state.status_msg = Some(crate::ui::StatusMsg::error(status.clone()));
                        self.debug_overlay
                            .log(LogLevel::Api, format!("{status}: {err}"));
                    }
                    PlayerBuildKind::Local => {
                        self.player_mgr.last_failed_local_attempt = Some(Instant::now());
                        self.state.status_msg = Some(crate::ui::StatusMsg::error(format!(
                            "Failed to initialize local audio: {err}"
                        )));
                        self.debug_overlay.log(
                            LogLevel::Audio,
                            format!("Failed to create local player: {err}"),
                        );
                    }
                    PlayerBuildKind::Reconnect => {
                        self.handle_reconnect_failure(&err);
                    }
                }
                self.run_deferred();
                return;
            }
        };

        if let Some(existing) = self.player_mgr.player.as_ref()
            && existing.is_playing()
            && self.deferred_action.is_empty()
            && !matches!(kind, PlayerBuildKind::Reconnect)
        {
            self.player_mgr.pending_player_restore = None;
            self.debug_overlay.log(
                LogLevel::Audio,
                format!("Discarding late {kind:?} player build, playback already active"),
            );
            return;
        }

        match self.player_mgr.pending_player_restore.take() {
            Some(r) if matches!(kind, PlayerBuildKind::Reconnect) => {
                r.apply(player.as_mut());
            }
            _ => player.set_volume(self.player_mgr.saved_volume),
        }
        player.set_visualizer_enabled(self.state.show_visualizer);
        player.set_mono_enabled(self.state.mono_audio);
        player.set_eq_gains(self.state.eq_gains);

        if let Some(mut existing) = self.player_mgr.player.take() {
            if existing.is_playing() {
                existing.pause();
            }
            if let Some(old) = self.player_mgr.parked_player.replace(existing) {
                drop(old);
            }
        }

        self.player_mgr.band_energies = player.band_energies();
        self.player_mgr.local_active = matches!(kind, PlayerBuildKind::Local);
        self.state.playback.speed = player.speed();
        self.player_mgr.player = Some(player);
        self.player_mgr.last_failed_player_attempt = None;
        self.player_mgr.last_failed_player_error = None;
        self.player_mgr.last_failed_local_attempt = None;
        self.player_mgr
            .flush_pending_queue(self.player_mgr.local_active);
        self.sync_queue_display();

        if matches!(kind, PlayerBuildKind::Reconnect) {
            self.state.status_msg = Some(crate::ui::StatusMsg::info("Reconnected!".to_string()));
            info!("Librespot session reconnected successfully");
            self.debug_overlay.log(
                LogLevel::Api,
                "Librespot session reconnected successfully".to_string(),
            );
        }
        self.player_mgr.reconnect_attempts = 0;
        self.player_mgr.last_reconnect_attempt = None;
        self.player_mgr.session_reconnecting = false;

        self.run_deferred();
    }

    fn handle_reconnect_failure(&mut self, err: &PlayerBuildError) {
        const MAX_RECONNECT_ATTEMPTS: u32 = 5;
        match err {
            PlayerBuildError::PremiumRequired(_) => {
                warn!("Spotify free account: disabling streaming permanently");
                self.player_mgr
                    .disable_streaming(&mut self.state, &self.debug_overlay);
                self.player_mgr.session_reconnecting = false;
            }
            PlayerBuildError::AuthMissing(_) => {
                warn!("Streaming authentication missing: cannot reconnect: {err}");
                self.debug_overlay.log(
                    LogLevel::Api,
                    format!("Reconnect aborted, streaming auth missing: {err}"),
                );
                self.state.status_msg = Some(crate::ui::StatusMsg::info(
                    "Spotify streaming is not authenticated. Press t > Account > Spotify to connect."
                        .to_string(),
                ));
                self.player_mgr.reconnect_attempts = 0;
                self.player_mgr.last_reconnect_attempt = None;
                self.player_mgr.session_reconnecting = false;
            }
            PlayerBuildError::Unauthorized(_) => {
                warn!(
                    "Reconnect failed with unauthorized ({}/{})",
                    self.player_mgr.reconnect_attempts, MAX_RECONNECT_ATTEMPTS
                );
                self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
                    "Authorization expired, retrying ({}/{})",
                    self.player_mgr.reconnect_attempts, MAX_RECONNECT_ATTEMPTS
                )));
            }
            PlayerBuildError::Timeout(_) | PlayerBuildError::Other(_) => {
                warn!("Reconnect failed: {err}");
                self.debug_overlay
                    .log(LogLevel::Api, format!("Reconnect failed: {err}"));
                self.state.status_msg = Some(crate::ui::StatusMsg::error(format!(
                    "Reconnect failed: {err}"
                )));
            }
        }
    }

    pub(super) fn run_deferred(&mut self) {
        while let Some(action) = self.deferred_action.pop_front() {
            match action {
                DeferredAction::TogglePlay => self.act_toggle_play(),
                DeferredAction::Resume => self.act_resume(),
                DeferredAction::Next => self.act_next(),
                DeferredAction::Prev => self.act_prev(),
                DeferredAction::ToggleShuffle => self.act_toggle_shuffle(),
                DeferredAction::CycleRepeat => self.act_cycle_repeat(),
                DeferredAction::PlaySpotifyQueue {
                    uris,
                    tracks,
                    index,
                } => self.act_play_spotify_queue(uris, tracks, index),
                DeferredAction::PlayLocalQueue { tracks, index } => {
                    self.act_play_local_queue(&tracks, index)
                }
                DeferredAction::PlaySpotifySingle { track } => {
                    let _ = self.act_play_spotify_single(*track);
                }
                DeferredAction::MercuryPlaylist {
                    name,
                    uri,
                    playlist_id,
                } => {
                    let _ = self.act_mercury_playlist(name, uri, playlist_id);
                }
            }
        }
    }

    pub(crate) fn ensure_spotify_player(&mut self) -> PlayerReadiness {
        if !self.spotify_enabled {
            return PlayerReadiness::Unavailable;
        }
        let tx = self.app_event_tx.clone();
        let readiness = self.player_mgr.ensure_spotify_player(
            &self.spotify,
            &mut self.state,
            &self.debug_overlay,
            &self.audio,
            &tx,
        );
        self.post_player_ready(readiness);
        readiness
    }

    pub(crate) fn ensure_local_player(&mut self) -> PlayerReadiness {
        let tx = self.app_event_tx.clone();
        let readiness = self.player_mgr.ensure_local_player(&tx);
        self.post_player_ready(readiness);
        readiness
    }

    fn post_player_ready(&mut self, readiness: PlayerReadiness) {
        if readiness != PlayerReadiness::Ready {
            return;
        }
        if let Some(parked) = self.player_mgr.parked_player.as_mut() {
            parked.pause();
        }
        if let Some(player) = self.player_mgr.player.as_mut() {
            player.set_visualizer_enabled(self.state.show_visualizer);
            player.set_mono_enabled(self.state.mono_audio);
            player.set_eq_gains(self.state.eq_gains);
            self.state.playback.speed = player.speed();
        }
    }

    pub(super) fn spotify_authenticated(&self) -> bool {
        self.spotify
            .authenticated
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(super) fn set_deferred(&mut self, action: DeferredAction) {
        const MAX_DEFERRED: usize = 8;
        if self.deferred_action.len() >= MAX_DEFERRED {
            tracing::warn!("Deferred action queue full; dropping oldest");
            self.deferred_action.pop_front();
        }
        self.deferred_action.push_back(action);
        if self.state.status_msg.is_none() {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Starting audio player…".to_string(),
            ));
        }
    }

    pub(super) fn no_player_status(&mut self) {
        if self.state.status_msg.is_none() {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "No audio player available".to_string(),
            ));
        }
    }

    pub(crate) fn kick_playback_sync(&mut self) {
        if self.player_mgr.player.is_some()
            || self.player_mgr.playback_sync_pending
            || self.player_mgr.pending_player_build.is_some()
        {
            return;
        }
        self.player_mgr.playback_sync_pending = true;
        let spotify = std::sync::Arc::clone(&self.spotify);
        let tx = self.app_event_tx.clone();
        tokio::spawn(async move {
            let result =
                tokio::time::timeout(std::time::Duration::from_secs(5), spotify.fetch_playback())
                    .await;
            let _ = tx.send(AppEvent::apply(move |app| {
                app.player_mgr.playback_sync_pending = false;
                if let Ok(Ok(pb)) = result {
                    app.player_mgr.merge_playback_from_api(&mut app.state, pb);
                }
            }));
        });
    }
}
