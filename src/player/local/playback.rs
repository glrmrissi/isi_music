use rodio::Source;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;
use tracing::warn;

use super::LocalPlayer;
use super::decoder::LocalDecoder;
use crate::audio::audio_sink::AnalyzingSource;
use crate::audio::eq::EqSource;
use crate::audio::mono::MonoSource;
use crate::player::PlayerNotification;
use crate::utils::lock::lock_or_recover;

enum ProbeOutcome {
    Ready(Box<LocalDecoder>),
    Failed,
    TimedOut,
}

const DECODER_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);
const PROBE_BLOCK_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(30);

fn probe_decoder(path: PathBuf) -> ProbeOutcome {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let outcome = match LocalDecoder::open(&path) {
            Some(d) => ProbeOutcome::Ready(Box::new(d)),
            None => ProbeOutcome::Failed,
        };
        let _ = tx.send(outcome);
    });
    match rx.recv_timeout(DECODER_PROBE_TIMEOUT) {
        Ok(o) => o,
        Err(_) => ProbeOutcome::TimedOut,
    }
}

impl LocalPlayer {
    fn probe_blocked(&self) -> bool {
        self.probe_blocked_until
            .is_some_and(|t| t.elapsed() < PROBE_BLOCK_COOLDOWN)
    }

    fn spawn_waveform_loader(&mut self, path: PathBuf) {
        *lock_or_recover(&self.waveform) = None;
        *lock_or_recover(&self.duration_measured) = None;
        if let Some(task) = self.waveform_task.take() {
            task.abort();
        }
        let waveform = Arc::clone(&self.waveform);
        let duration_measured = Arc::clone(&self.duration_measured);
        let token = self.track_token.fetch_add(1, Ordering::SeqCst) + 1;
        let token_arc = Arc::clone(&self.track_token);
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            warn!("waveform worker unavailable outside a Tokio runtime");
            return;
        };
        let task = runtime.spawn_blocking(move || {
            if let Some((dur, data)) =
                crate::utils::waveform::generate_for_file_with_cancel(&path, || {
                    token_arc.load(Ordering::SeqCst) != token
                })
                && token_arc.load(Ordering::SeqCst) == token
            {
                if let Ok(mut w) = waveform.lock() {
                    *w = Some(data);
                }
                if dur > 0
                    && let Ok(mut d) = duration_measured.lock()
                {
                    *d = Some(dur);
                }
            }
        });
        self.waveform_task = Some(task.abort_handle());
    }

    pub(super) fn load_track_inner(&mut self, idx: usize, record_history: bool) -> bool {
        if self.probe_blocked() {
            return false;
        }
        let Some(track) = self.queue.get(idx) else {
            return false;
        };
        let path = track.path.clone();

        let decoder = match probe_decoder(path.clone()) {
            ProbeOutcome::Ready(d) => MonoSource::new(
                EqSource::new(*d, Arc::clone(&self.eq_gains)),
                Arc::clone(&self.mono_enabled),
            ),
            ProbeOutcome::TimedOut => {
                warn!(
                    "Decoder probe timed out for {}; skipping probes for {}s",
                    path.display(),
                    PROBE_BLOCK_COOLDOWN.as_secs()
                );
                self.probe_blocked_until = Some(Instant::now());
                return false;
            }
            ProbeOutcome::Failed => {
                warn!("Decoder probe failed for {}", path.display());
                return false;
            }
        };

        self.sink.clear();
        self.sink.stop();

        if let Some(total) = decoder.total_duration()
            && let Some(track) = self.queue.get_mut(idx)
        {
            track.duration_ms = total.as_millis() as u64;
        }

        if self.analyzer.enabled() {
            if let Some(handle) = self.analyzer.handle() {
                let analyzing = AnalyzingSource::with_handle(decoder, handle);
                self.sink.append(analyzing);
            } else {
                self.sink.append(decoder);
            }
        } else {
            self.sink.append(decoder);
        }
        self.sink.set_speed(self.speed);
        self.sink.play();

        if record_history
            && self.shuffle
            && let Some(prev) = self.current_idx
            && prev != idx
        {
            crate::player::remember_play_history(&mut self.play_history, prev);
        }
        self.current_idx = Some(idx);
        self.temp_playing = None;
        self.temp_queue.clear();
        self.playing_queued = None;
        self.is_playing = true;
        self.spawn_waveform_loader(path);

        let _ = self.event_tx.send(PlayerNotification::Playing);
        true
    }

    pub(super) fn load_temp_track(&mut self, temp_idx: usize) -> bool {
        if self.probe_blocked() {
            return false;
        }
        let Some(track) = self.temp_queue.get(temp_idx) else {
            return false;
        };
        let path = track.path.clone();

        let decoder = match probe_decoder(path.clone()) {
            ProbeOutcome::Ready(d) => MonoSource::new(
                EqSource::new(*d, Arc::clone(&self.eq_gains)),
                Arc::clone(&self.mono_enabled),
            ),
            ProbeOutcome::TimedOut => {
                warn!(
                    "Decoder probe timed out for {}; skipping probes for {}s",
                    path.display(),
                    PROBE_BLOCK_COOLDOWN.as_secs()
                );
                self.probe_blocked_until = Some(Instant::now());
                return false;
            }
            ProbeOutcome::Failed => {
                warn!("Decoder probe failed for {}", path.display());
                return false;
            }
        };

        self.sink.clear();
        self.sink.stop();

        if self.analyzer.enabled() {
            if let Some(handle) = self.analyzer.handle() {
                let analyzing = AnalyzingSource::with_handle(decoder, handle);
                self.sink.append(analyzing);
            } else {
                self.sink.append(decoder);
            }
        } else {
            self.sink.append(decoder);
        }
        self.sink.set_speed(self.speed);
        self.sink.play();

        self.current_idx = None;
        self.temp_playing = Some(temp_idx);
        self.playing_context = None;
        self.playing_context_pos = None;
        self.is_playing = true;
        self.spawn_waveform_loader(path);

        let _ = self.event_tx.send(PlayerNotification::Playing);
        true
    }

    pub(super) fn try_load_track(&mut self, idx: usize) -> bool {
        self.load_track_inner(idx, true)
    }

    pub(super) fn load_index_priv(&mut self, idx: usize) -> bool {
        self.load_track_inner(idx, false)
    }

    pub(super) fn load_and_play(&mut self, start_idx: usize) {
        let len = self.queue.len();

        for attempt in 0..len {
            let idx = (start_idx + attempt) % len;
            if self.try_load_track(idx) {
                return;
            }
        }

        self.is_playing = false;
        warn!("LocalPlayer: no playable tracks found");
        let _ = self.event_tx.send(PlayerNotification::TrackUnavailable);
    }

    pub(super) fn poll_sink(&mut self) {
        if let Ok(mut d) = self.duration_measured.lock()
            && let Some(dur) = d.take()
        {
            if let Some(idx) = self.current_idx
                && let Some(t) = self.queue.get_mut(idx)
            {
                t.duration_ms = dur;
            } else if let Some(temp_idx) = self.temp_playing
                && let Some(t) = self.temp_queue.get_mut(temp_idx)
            {
                t.duration_ms = dur;
            }
        }

        if self.is_playing && self.sink.empty() {
            self.is_playing = false;
            let _ = self.event_tx.send(PlayerNotification::TrackEnded);
        }
    }

    pub fn waveform(&self) -> Option<Vec<u8>> {
        self.waveform.lock().ok().and_then(|w| w.clone())
    }
}

#[cfg(test)]
mod e2e_validation {
    use super::super::LocalPlayer;
    use super::super::track::LocalTrack;
    use crate::player::PlayerNotification;

    fn write_test_wav(path: &std::path::Path) {
        let sample_rate = 44100u32;
        let secs = 2u32;
        let n = sample_rate * secs;
        let mut data = Vec::with_capacity(44 + n as usize * 2);
        data.extend_from_slice(b"RIFF");
        data.extend_from_slice(&(36 + n * 2).to_le_bytes());
        data.extend_from_slice(b"WAVEfmt ");
        data.extend_from_slice(&16u32.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&sample_rate.to_le_bytes());
        data.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        data.extend_from_slice(&2u16.to_le_bytes());
        data.extend_from_slice(&16u16.to_le_bytes());
        data.extend_from_slice(b"data");
        data.extend_from_slice(&(n * 2).to_le_bytes());
        for i in 0..n {
            let t = i as f32 / sample_rate as f32;
            let v = (16000.0 * (2.0 * std::f32::consts::PI * 440.0 * t).sin()) as i16;
            data.extend_from_slice(&v.to_le_bytes());
        }
        std::fs::write(path, data).unwrap();
    }

    fn wav_track() -> (tempfile::TempDir, LocalTrack) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tone.wav");
        write_test_wav(&path);
        let track = LocalTrack {
            uri: format!("file://{}", path.display()),
            path,
            name: "Tone".to_string(),
            artist: String::new(),
            album: String::new(),
            duration_ms: 2000,
            cover_path: None,
        };
        (dir, track)
    }

    fn make_player() -> Option<(tempfile::TempDir, LocalPlayer)> {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("e2e.db");
        LocalPlayer::new(0, db.to_str().unwrap())
            .ok()
            .map(|p| (dir, p))
    }

    fn drain(p: &mut LocalPlayer, ms: u64) -> Vec<PlayerNotification> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        let mut out = Vec::new();
        while std::time::Instant::now() < deadline {
            p.poll_sink();
            while let Ok(ev) = p.event_rx.try_recv() {
                out.push(ev);
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        out
    }

    #[test]
    fn natural_end_fires_track_ended_once() {
        let Some((_db_dir, mut p)) = make_player() else {
            eprintln!("no audio device; skipping");
            return;
        };
        let (_wav_dir, track) = wav_track();
        p.queue.push(track);
        assert!(p.try_load_track(0));
        let events = drain(&mut p, 5000);
        let ends = events
            .iter()
            .filter(|e| matches!(e, PlayerNotification::TrackEnded))
            .count();
        assert_eq!(ends, 1, "expected exactly one TrackEnded, got {ends}");
    }

    #[test]
    fn no_spurious_track_ended_during_playback() {
        let Some((_db_dir, mut p)) = make_player() else {
            eprintln!("no audio device; skipping");
            return;
        };
        let (_wav_dir, track) = wav_track();
        p.queue.push(track);
        assert!(p.try_load_track(0));
        let events = drain(&mut p, 1200);
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, PlayerNotification::TrackEnded)),
            "spurious TrackEnded in first 1.2s of a 2s track"
        );
    }

    #[test]
    fn seek_near_end_still_ends_cleanly() {
        let Some((_db_dir, mut p)) = make_player() else {
            eprintln!("no audio device; skipping");
            return;
        };
        let (_wav_dir, track) = wav_track();
        p.queue.push(track);
        assert!(p.try_load_track(0));
        std::thread::sleep(std::time::Duration::from_millis(200));
        let _ = p.sink.try_seek(std::time::Duration::from_millis(1800));
        let events = drain(&mut p, 4000);
        assert!(
            events
                .iter()
                .any(|e| matches!(e, PlayerNotification::TrackEnded)),
            "TrackEnded missing after seek near end"
        );
    }
}
