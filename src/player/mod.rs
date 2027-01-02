pub mod local;
mod native;
pub mod soloist;
mod token;
mod types;

pub use local::LocalPlayer;
pub use native::NativePlayer;
pub(crate) use native::mercury::fetch_playlist_tracks_via_mercury;
pub(crate) use token::obtain_streaming_token;
pub use token::{StreamingAuthError, ensure_streaming_auth};
pub(crate) use types::remember_play_history;
pub use types::{PlayerNotification, QueuedTrack, RepeatMode};
// Re-exported for tests/app/player.rs.
#[allow(unused_imports)]
pub(crate) use types::MAX_PLAY_HISTORY;

use crate::spotify::TrackSummary;
use crate::ui::PlaybackState;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub(crate) async fn build_streaming_player(
    spotify: std::sync::Arc<crate::spotify::SpotifyClient>,
    bitrate: librespot_playback::config::Bitrate,
    gapless: bool,
) -> anyhow::Result<Box<dyn AudioPlayer>> {
    let cfg = crate::config::AppConfig::load().unwrap_or_default();
    if cfg.soloist_backend() {
        let device = cfg.soloist_device_name();
        let p = soloist::SoloistPlayer::new(spotify, &device).await?;
        return Ok(Box::new(p) as Box<dyn AudioPlayer>);
    }
    let token = spotify.get_access_token().await?;
    let p = NativePlayer::new(token, false, bitrate, gapless).await?;
    Ok(Box::new(p) as Box<dyn AudioPlayer>)
}

pub(crate) async fn build_streaming_player_timed(
    spotify: std::sync::Arc<crate::spotify::SpotifyClient>,
    bitrate: librespot_playback::config::Bitrate,
    gapless: bool,
    timeout_msg: &str,
) -> Result<Box<dyn AudioPlayer>, crate::app::deferred::PlayerBuildError> {
    use crate::app::deferred::PlayerBuildError;
    let cfg = crate::config::AppConfig::load().unwrap_or_default();
    if cfg.soloist_backend() {
        let device = cfg.soloist_device_name();
        let outcome = tokio::time::timeout(
            std::time::Duration::from_secs(180),
            soloist::binary::ensure_binary(&spotify.http),
        )
        .await
        .map_err(|_| PlayerBuildError::Timeout("Soloist download timed out".to_string()))?
        .map_err(PlayerBuildError::from_anyhow)?;
        let path = match outcome {
            soloist::binary::EnsureOutcome::Ready(p)
            | soloist::binary::EnsureOutcome::Refreshed(p)
            | soloist::binary::EnsureOutcome::ReadyOffline(p) => p,
        };
        return tokio::time::timeout(
            std::time::Duration::from_secs(20),
            soloist::SoloistPlayer::new_with_binary(spotify, &device, path),
        )
        .await
        .map_err(|_| PlayerBuildError::Timeout(timeout_msg.to_string()))
        .and_then(|r| {
            r.map(|p| Box::new(p) as Box<dyn AudioPlayer>)
                .map_err(PlayerBuildError::from_anyhow)
        });
    }
    tokio::time::timeout(std::time::Duration::from_secs(20), async move {
        let token = spotify.get_access_token().await?;
        let p = NativePlayer::new(token, false, bitrate, gapless).await?;
        Ok::<_, anyhow::Error>(Box::new(p) as Box<dyn AudioPlayer>)
    })
    .await
    .map_err(|_| PlayerBuildError::Timeout(timeout_msg.to_string()))
    .and_then(|r| r.map_err(PlayerBuildError::from_anyhow))
}

pub trait AudioPlayer: Send {
    fn set_queue(&mut self, uris: Vec<String>, start_index: usize);
    fn add_to_queue(
        &mut self,
        uri: String,
        name: String,
        artist: String,
        album: String,
        duration_ms: u64,
        cover_path: Option<PathBuf>,
    );
    fn user_queue(&self) -> &[QueuedTrack];
    fn remove_from_user_queue(&mut self, index: usize);
    fn move_in_user_queue(&mut self, _from: usize, _to: usize) -> bool {
        false
    }
    fn clear_user_queue(&mut self) {}
    fn take_playing_queued(&mut self) -> Option<QueuedTrack>;
    fn play_from_user_queue(&mut self, index: usize) -> bool;

    fn set_speed(&mut self, _speed: f32) -> bool {
        false
    }
    fn speed(&self) -> f32 {
        1.0
    }

    fn set_queue_tracks(&mut self, tracks: &[TrackSummary], start_index: usize) {
        let uris = tracks.iter().map(|t| t.uri.clone()).collect();
        self.set_queue(uris, start_index);
    }

    fn play(&mut self);
    fn pause(&mut self);
    fn toggle(&mut self);
    fn next(&mut self) -> bool;
    fn prev(&mut self) -> bool;
    fn play_at(&mut self, index: usize);
    fn seek(&self, position_ms: u32);
    fn seek_mut(&mut self, position_ms: u32) {
        self.seek(position_ms);
    }
    fn seek_checked(&mut self, position_ms: u32) -> bool {
        self.seek_mut(position_ms);
        true
    }

    fn is_playing(&self) -> bool;
    fn volume(&self) -> u8;
    fn shuffle(&self) -> bool;
    fn repeat(&self) -> RepeatMode;
    fn current_index(&self) -> Option<usize>;
    fn current_track_summary(&self) -> Option<TrackSummary>;

    /// Whether this backend restores lazily: queue metadata is loaded but
    /// playback is never auto-started on restore (the server keeps its own
    /// persisted state, so resume is one explicit play away).
    fn lazy_restore(&self) -> bool {
        false
    }

    /// Load queue metadata without starting playback. Only meaningful for
    /// backends with lazy_restore(); the default just plays like set_queue.
    fn restore_queue_state(&mut self, uris: Vec<String>, start_index: usize) {
        self.set_queue(uris, start_index);
    }

    /// Remove already-played tracks from the front of the queue.
    /// Returns true if the queue was actually trimmed.
    fn trim_played(&mut self, _keep_behind: usize) -> bool {
        false
    }

    fn volume_up(&mut self);
    fn volume_down(&mut self);
    fn set_volume(&mut self, volume: u8);
    fn toggle_shuffle(&mut self);
    fn cycle_repeat(&mut self);

    fn try_recv_event(&mut self) -> Option<PlayerNotification>;
    fn preload_next(&mut self) {}

    fn snapshot_queue(&self) -> (Vec<String>, Option<usize>) {
        (vec![], None)
    }
    fn snapshot_user_queue(&self) -> Vec<QueuedTrack> {
        vec![]
    }
    fn set_visualizer_enabled(&mut self, _enabled: bool) {}
    fn set_mono_enabled(&mut self, _enabled: bool) {}
    fn set_eq_gains(&mut self, _gains: [i8; crate::audio::eq::EQ_BANDS]) {}
    fn band_energies(&self) -> Option<Arc<Mutex<Vec<f32>>>> {
        None
    }
    fn current_playback_state(&self) -> Option<PlaybackState> {
        None
    }

    fn session_handle(&self) -> Option<librespot_core::session::Session> {
        None
    }
}
