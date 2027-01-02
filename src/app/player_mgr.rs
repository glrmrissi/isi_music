use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::player::{AudioPlayer, LocalPlayer, PlayerNotification, QueuedTrack};
use crate::spotify::SpotifyClient;
use crate::ui::UiState;
use crate::utils::debug_overlay::{DebugOverlay, LogLevel};

pub struct PlayerRestore {
    pub queue: Vec<String>,
    pub index: Option<usize>,
    pub user_queue: Vec<QueuedTrack>,
    pub volume: u8,
    pub shuffle: bool,
    pub repeat: crate::player::RepeatMode,
    pub progress_ms: u64,
    pub is_playing: bool,
}

impl PlayerRestore {
    pub fn apply(&self, p: &mut dyn AudioPlayer) {
        p.set_volume(self.volume);
        let lazy = p.lazy_restore();
        if !self.queue.is_empty() {
            if lazy {
                p.restore_queue_state(self.queue.clone(), self.index.unwrap_or(0));
            } else {
                p.set_queue(self.queue.clone(), self.index.unwrap_or(0));
            }
        }
        for qt in &self.user_queue {
            p.add_to_queue(
                qt.uri.clone(),
                qt.name.clone(),
                qt.artist.clone(),
                qt.album.clone(),
                qt.duration_ms,
                qt.cover_path.clone(),
            );
        }
        if self.shuffle {
            p.toggle_shuffle();
        }
        match self.repeat {
            crate::player::RepeatMode::Queue => p.cycle_repeat(),
            crate::player::RepeatMode::Track => {
                p.cycle_repeat();
                p.cycle_repeat();
            }
            crate::player::RepeatMode::Off => {}
        }
        if lazy {
            return;
        }
        if self.progress_ms > 1000 {
            p.seek_mut(self.progress_ms as u32);
        }
        if !self.is_playing {
            p.pause();
        }
    }
}

pub struct PlayerManager {
    pub player: Option<Box<dyn AudioPlayer>>,
    pub parked_player: Option<Box<dyn AudioPlayer>>,
    pub local_active: bool,
    pub saved_volume: u8,
    pub local_db_path: String,
    pub band_energies: Option<Arc<Mutex<Vec<f32>>>>,
    pub art_url: Option<String>,
    pub session_reconnecting: bool,
    pub radio_mode: bool,
    pub autoplay_enabled: bool,
    pub recent_track_uris: std::collections::VecDeque<String>,
    pub playing_tracks: Vec<crate::spotify::TrackSummary>,
    pub spotify_streaming_disabled: bool,
    pub product_check_pending: bool,
    pub reconnect_attempts: u32,
    pub last_reconnect_attempt: Option<Instant>,
    pub last_playback_health_check: Instant,
    pub playing_started_at: Option<Instant>,
    pub progress_at_play_start: u64,
    pub initial_sync_done: bool,
    pub last_failed_player_attempt: Option<Instant>,
    pub last_failed_player_error: Option<String>,
    pub last_failed_local_attempt: Option<Instant>,
    pub pending_player_restore: Option<PlayerRestore>,
    pub pending_player_build: Option<(crate::app::deferred::PlayerBuildKind, Instant)>,
    pub playback_sync_pending: bool,
    pub pending_queue: Vec<QueuedTrack>,
}

impl PlayerManager {
    pub fn new(
        saved_volume: u8,
        local_db_path: String,
        autoplay_enabled: bool,
        art_url: Option<String>,
    ) -> Self {
        Self {
            player: None,
            parked_player: None,
            local_active: false,
            saved_volume,
            local_db_path,
            band_energies: None,
            art_url,
            session_reconnecting: false,
            radio_mode: false,
            autoplay_enabled,
            recent_track_uris: std::collections::VecDeque::new(),
            playing_tracks: Vec::new(),
            spotify_streaming_disabled: false,
            product_check_pending: false,
            reconnect_attempts: 0,
            last_reconnect_attempt: None,
            last_playback_health_check: Instant::now(),
            playing_started_at: None,
            progress_at_play_start: 0,
            initial_sync_done: false,
            last_failed_player_attempt: None,
            last_failed_player_error: None,
            last_failed_local_attempt: None,
            pending_player_restore: None,
            pending_player_build: None,
            playback_sync_pending: false,
            pending_queue: Vec::new(),
        }
    }

    pub fn flush_pending_queue(&mut self, local_player: bool) {
        if self.pending_queue.is_empty() {
            return;
        }
        let Some(player) = self.player.as_mut() else {
            return;
        };
        let (matching, rest): (Vec<QueuedTrack>, Vec<QueuedTrack>) = self
            .pending_queue
            .drain(..)
            .partition(|qt| qt.uri.starts_with("file://") == local_player);
        for qt in matching {
            player.add_to_queue(
                qt.uri,
                qt.name,
                qt.artist,
                qt.album,
                qt.duration_ms,
                qt.cover_path,
            );
        }
        self.pending_queue = rest;
    }

    pub fn take_restore_snapshot(&mut self, progress_ms: u64) -> Option<PlayerRestore> {
        if let Some(r) = self.pending_player_restore.take() {
            return Some(r);
        }
        self.player.as_ref().map(|p| {
            let (queue, index) = p.snapshot_queue();
            PlayerRestore {
                queue,
                index,
                user_queue: p.snapshot_user_queue(),
                volume: p.volume(),
                shuffle: p.shuffle(),
                repeat: p.repeat(),
                progress_ms,
                is_playing: p.is_playing(),
            }
        })
    }

    pub fn ensure_spotify_player(
        &mut self,
        spotify: &Arc<SpotifyClient>,
        state: &mut UiState,
        debug_overlay: &DebugOverlay,
        audio: &crate::config::AudioConfig,
        event_tx: &tokio::sync::mpsc::UnboundedSender<crate::app::deferred::AppEvent>,
    ) -> crate::app::deferred::PlayerReadiness {
        use crate::app::deferred::PlayerReadiness;
        if self.player.is_some() && !self.local_active {
            return PlayerReadiness::Ready;
        }
        if self.spotify_streaming_disabled {
            state.status_msg = Some(crate::ui::StatusMsg::info(
                "Spotify Premium required for streaming".to_string(),
            ));
            return PlayerReadiness::Unavailable;
        }
        if self.parked_player.is_some() && self.local_active {
            std::mem::swap(&mut self.player, &mut self.parked_player);
            self.local_active = false;
            self.flush_pending_queue(false);
            self.band_energies = self.player.as_ref().and_then(|p| p.band_energies());
            return PlayerReadiness::Ready;
        }
        if let Some((kind, since)) = self.pending_player_build {
            let is_spotify_build = matches!(
                kind,
                crate::app::deferred::PlayerBuildKind::Spotify
                    | crate::app::deferred::PlayerBuildKind::Reconnect
            );
            let downloading = is_spotify_build
                && crate::player::soloist::binary::DOWNLOAD_IN_PROGRESS
                    .load(std::sync::atomic::Ordering::Relaxed);
            if downloading {
                self.pending_player_build = Some((kind, Instant::now()));
                return PlayerReadiness::Pending;
            }
            if since.elapsed() < Duration::from_secs(30) {
                return PlayerReadiness::Pending;
            }
            tracing::warn!("Pending player build timed out without event; re-issuing");
            self.pending_player_build = None;
        }
        if let Some(t) = self.last_failed_player_attempt
            && t.elapsed() < Duration::from_secs(10)
        {
            let msg = self.last_failed_player_error.clone().unwrap_or_else(|| {
                "Spotify streaming unavailable, retry in a few seconds".to_string()
            });
            state.status_msg = Some(crate::ui::StatusMsg::error(msg));
            return PlayerReadiness::Unavailable;
        }
        self.last_failed_player_attempt = Some(Instant::now());
        self.pending_player_build = Some((
            crate::app::deferred::PlayerBuildKind::Spotify,
            Instant::now(),
        ));
        let spotify = Arc::clone(spotify);
        let bitrate = audio.librespot_bitrate();
        let gapless = audio.gapless;
        let tx = event_tx.clone();
        tokio::spawn(async move {
            let result = crate::player::build_streaming_player_timed(
                spotify,
                bitrate,
                gapless,
                "Spotify player build timed out",
            )
            .await;
            let _ = tx.send(crate::app::deferred::AppEvent::PlayerBuilt {
                kind: crate::app::deferred::PlayerBuildKind::Spotify,
                result,
            });
        });
        let _ = debug_overlay;
        PlayerReadiness::Pending
    }

    pub fn ensure_local_player(
        &mut self,
        event_tx: &tokio::sync::mpsc::UnboundedSender<crate::app::deferred::AppEvent>,
    ) -> crate::app::deferred::PlayerReadiness {
        use crate::app::deferred::PlayerReadiness;
        if self.player.is_some() && self.local_active {
            return PlayerReadiness::Ready;
        }
        if self.parked_player.is_some() && !self.local_active {
            std::mem::swap(&mut self.player, &mut self.parked_player);
            self.local_active = true;
            self.flush_pending_queue(true);
            self.band_energies = self.player.as_ref().and_then(|p| p.band_energies());
            return PlayerReadiness::Ready;
        }
        if let Some((kind, since)) = self.pending_player_build {
            let is_spotify_build = matches!(
                kind,
                crate::app::deferred::PlayerBuildKind::Spotify
                    | crate::app::deferred::PlayerBuildKind::Reconnect
            );
            let downloading = is_spotify_build
                && crate::player::soloist::binary::DOWNLOAD_IN_PROGRESS
                    .load(std::sync::atomic::Ordering::Relaxed);
            if downloading {
                self.pending_player_build = Some((kind, Instant::now()));
                return PlayerReadiness::Pending;
            }
            if since.elapsed() < Duration::from_secs(30) {
                return PlayerReadiness::Pending;
            }
            tracing::warn!("Pending player build timed out without event; re-issuing");
            self.pending_player_build = None;
        }
        if let Some(t) = self.last_failed_local_attempt
            && t.elapsed() < Duration::from_secs(10)
        {
            return PlayerReadiness::Unavailable;
        }
        self.pending_player_build =
            Some((crate::app::deferred::PlayerBuildKind::Local, Instant::now()));
        let volume = self.saved_volume;
        let db_path = self.local_db_path.clone();
        let tx = event_tx.clone();
        tokio::task::spawn_blocking(move || {
            let result = LocalPlayer::new(volume, &db_path)
                .map(|p| Box::new(p) as Box<dyn AudioPlayer>)
                .map_err(crate::app::deferred::PlayerBuildError::from_anyhow);
            let _ = tx.send(crate::app::deferred::AppEvent::PlayerBuilt {
                kind: crate::app::deferred::PlayerBuildKind::Local,
                result,
            });
        });
        PlayerReadiness::Pending
    }

    pub fn merge_playback_from_api(
        &mut self,
        state: &mut UiState,
        current_pb: crate::ui::PlaybackState,
    ) {
        let pb_playing = current_pb.is_playing;
        let pb_progress = current_pb.progress_ms;
        self.art_url = current_pb.art_url.clone();
        let local_progress = state.playback.progress_ms;
        let local_playing = state.playback.is_playing;
        state.playback.merge_from_api(current_pb);
        if local_playing && pb_playing {
            if local_progress.abs_diff(pb_progress) <= 2000 {
                state.playback.progress_ms = local_progress;
            } else {
                self.progress_at_play_start = pb_progress;
                self.playing_started_at = Some(Instant::now());
            }
        } else if pb_playing {
            self.progress_at_play_start = pb_progress;
            self.playing_started_at = Some(Instant::now());
        } else {
            self.playing_started_at = None;
            self.progress_at_play_start = pb_progress;
        }
    }

    pub fn interpolate_progress(&mut self, state: &mut UiState) {
        if state.playback.is_playing {
            if self.playing_started_at.is_none() {
                self.playing_started_at = Some(Instant::now());
                self.progress_at_play_start = state.playback.progress_ms;
            }
            let elapsed = self
                .playing_started_at
                .map(|t| t.elapsed().as_millis() as f64 * f64::from(state.playback.speed.max(0.1)))
                .unwrap_or(0.0) as u64;
            state.playback.progress_ms = self.progress_at_play_start + elapsed;
            if state.playback.progress_ms >= state.playback.duration_ms && self.player.is_none() {
                state.playback.is_playing = false;
                state.playback.progress_ms = state.playback.duration_ms;
                self.playing_started_at = None;
                self.progress_at_play_start = state.playback.duration_ms;
            }
        } else if self.playing_started_at.is_some() {
            let elapsed = self
                .playing_started_at
                .map(|t| t.elapsed().as_millis() as f64 * f64::from(state.playback.speed.max(0.1)))
                .unwrap_or(0.0) as u64;
            self.progress_at_play_start += elapsed;
            self.playing_started_at = None;
        }
    }

    pub fn handle_notifications(
        &mut self,
        state: &mut UiState,
        debug_overlay: &DebugOverlay,
    ) -> NotificationResult {
        let parked_has_queue = self
            .parked_player
            .as_ref()
            .map(|p| !p.user_queue().is_empty())
            .unwrap_or(false);

        let mut result = NotificationResult::default();

        if let Some(player) = &mut self.player {
            while let Some(notif) = player.try_recv_event() {
                match notif {
                    PlayerNotification::TrackEnded => {
                        if player.next() {
                            result.needs_sync = true;
                        } else if parked_has_queue {
                            result.needs_crossover = true;
                            state.playback.is_playing = false;
                        } else if (self.radio_mode || self.autoplay_enabled) && !self.local_active {
                            result.needs_radio_refill = true;
                        } else {
                            result.needs_crossover = true;
                            state.playback.is_playing = false;
                            state.playback.progress_ms = state.playback.duration_ms;
                            self.playing_started_at = None;
                            self.progress_at_play_start = state.playback.duration_ms;
                        }
                    }
                    PlayerNotification::Playing => {
                        state.playback.is_playing = true;
                        if state
                            .status_msg
                            .as_ref()
                            .is_some_and(|m| m.text.starts_with("Audio output device lost"))
                        {
                            state.status_msg = None;
                        }
                        if self.local_active && self.playing_started_at.is_none() {
                            self.playing_started_at = Some(Instant::now());
                            self.progress_at_play_start = state.playback.progress_ms;
                        }
                    }
                    PlayerNotification::TrackChanged => {
                        state.playback.is_playing = true;
                        result.needs_sync = true;
                    }
                    PlayerNotification::Paused => state.playback.is_playing = false,
                    PlayerNotification::AudioOutputLost => {
                        state.playback.is_playing = false;
                        debug_overlay.log(LogLevel::Audio, "Audio output device lost".to_string());
                        state.status_msg = Some(crate::ui::StatusMsg::info(
                            "Audio output device lost. Reconnect the speaker, then press Play to resume."
                                .to_string(),
                        ));
                    }
                    PlayerNotification::AudioOutputRestored => {
                        state.playback.is_playing = true;
                        debug_overlay.log(LogLevel::Audio, "Audio output restored".to_string());
                        if state
                            .status_msg
                            .as_ref()
                            .is_some_and(|m| m.text.starts_with("Audio output device lost"))
                        {
                            state.status_msg = None;
                        }
                    }
                    PlayerNotification::TrackUnavailable => {
                        state.status_msg = Some(crate::ui::StatusMsg::error(
                            "Track unavailable, skipping...".to_string(),
                        ));
                        if player.next() {
                            result.needs_sync = true;
                        } else if parked_has_queue {
                            result.needs_crossover = true;
                            state.playback.is_playing = false;
                        } else if (self.radio_mode || self.autoplay_enabled) && !self.local_active {
                            result.needs_radio_refill = true;
                        } else {
                            result.needs_crossover = true;
                            state.playback.is_playing = false;
                        }
                    }
                    PlayerNotification::PairingRequired => {
                        state.status_msg = Some(crate::ui::StatusMsg::info(
                            "Spotify pairing needed: open the Spotify app and select the 'isi-music' device"
                                .to_string(),
                        ));
                    }
                    PlayerNotification::SessionLost => {
                        if !self.spotify_streaming_disabled {
                            state.status_msg = Some(crate::ui::StatusMsg::info(
                                "Session lost, reconnecting...".to_string(),
                            ));
                            result.needs_reconnect = true;
                        }
                    }
                    PlayerNotification::FreeAccountDetected => {
                        if !self.spotify_streaming_disabled && !self.product_check_pending {
                            tracing::warn!(
                                "Consecutive unavailable tracks - verifying account product"
                            );
                            debug_overlay.log(
                                LogLevel::Api,
                                "Consecutive unavailable tracks - verifying account product"
                                    .to_string(),
                            );
                            self.product_check_pending = true;
                            result.needs_product_check = true;
                        }
                    }
                    PlayerNotification::PreloadNextTrack => {
                        player.preload_next();
                    }
                }
            }
        }

        result
    }

    pub fn disable_streaming(&mut self, state: &mut UiState, debug_overlay: &DebugOverlay) {
        if self.spotify_streaming_disabled {
            return;
        }
        tracing::warn!("Spotify free account confirmed - switching to local-only mode");
        self.spotify_streaming_disabled = true;
        debug_overlay.log(
            LogLevel::Api,
            "Free account confirmed - switched to local-only mode".to_string(),
        );
        state.status_msg = Some(crate::ui::StatusMsg::info(
            "Spotify Premium required. Switched to local-only mode.".to_string(),
        ));
        self.player = None;
        self.band_energies = None;
        if self.parked_player.is_some() {
            std::mem::swap(&mut self.player, &mut self.parked_player);
            self.local_active = true;
            self.band_energies = self.player.as_ref().and_then(|p| p.band_energies());
        }
    }
}

#[derive(Default)]
pub struct NotificationResult {
    pub needs_sync: bool,
    pub needs_reconnect: bool,
    pub needs_crossover: bool,
    pub needs_radio_refill: bool,
    pub needs_product_check: bool,
}

#[cfg(test)]
#[path = "../../tests/app/player_mgr.rs"]
mod tests;
