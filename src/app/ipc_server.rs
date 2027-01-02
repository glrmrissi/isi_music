use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};
use tracing::{info, warn};

use crate::App;
use crate::app::deferred::AppEvent;
use crate::keybinds::Action;
use crate::utils::ipc::IpcListener;

pub struct TuiIpcGuard(bool);

impl TuiIpcGuard {
    #[cfg(test)]
    pub fn disabled() -> Self {
        Self(false)
    }
}

impl Drop for TuiIpcGuard {
    fn drop(&mut self) {
        if self.0 {
            IpcListener::cleanup();
        }
    }
}

pub fn spawn(app_tx: mpsc::UnboundedSender<AppEvent>) -> TuiIpcGuard {
    let mut listener = match IpcListener::bind() {
        Ok(l) => l,
        Err(e) => {
            warn!("TUI IPC unavailable ({e}); continuing without remote control");
            return TuiIpcGuard(false);
        }
    };
    info!("TUI IPC listening on {}", listener.describe());
    tokio::spawn(async move {
        loop {
            let stream = match listener.accept().await {
                Ok(s) => s,
                Err(e) => {
                    warn!("TUI IPC accept error: {e}");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
            };
            let app_tx = app_tx.clone();
            tokio::spawn(async move {
                let (r, mut w) = tokio::io::split(stream);
                let limited = tokio::io::AsyncReadExt::take(r, 4097);
                let mut reader = BufReader::new(limited);
                let mut line = String::new();
                match tokio::time::timeout(Duration::from_secs(5), reader.read_line(&mut line))
                    .await
                {
                    Ok(Ok(n)) if n > 0 && line.len() <= 4096 => {}
                    Ok(Ok(_)) if line.len() > 4096 => {
                        let _ = tokio::time::timeout(
                            Duration::from_secs(5),
                            w.write_all(b"error: command too long\n"),
                        )
                        .await;
                        return;
                    }
                    _ => return,
                }
                let cmd = line.trim().to_string();
                let is_queue_save = cmd == "queue-save";
                let (reply_tx, reply_rx) = oneshot::channel();
                if app_tx
                    .send(AppEvent::apply(move |app| {
                        app.needs_redraw = true;
                        if cmd == "queue-save" {
                            app.queue_save_with_reply(Some(reply_tx));
                        } else {
                            let resp = handle_command(app, &cmd);
                            let _ = reply_tx.send(resp);
                        }
                    }))
                    .is_err()
                {
                    return;
                }
                let wait = if is_queue_save {
                    Duration::from_secs(15)
                } else {
                    Duration::from_secs(2)
                };
                let response = tokio::time::timeout(wait, reply_rx)
                    .await
                    .ok()
                    .and_then(|r| r.ok())
                    .unwrap_or_else(|| "error: TUI did not respond".to_string());
                let _ = tokio::time::timeout(
                    Duration::from_secs(5),
                    w.write_all(format!("{response}\n").as_bytes()),
                )
                .await;
            });
        }
    });
    TuiIpcGuard(true)
}

pub(crate) fn handle_command(app: &mut App, raw: &str) -> String {
    let cmd = raw.trim();
    if cmd == "ping" {
        return "pong".to_string();
    }
    if matches!(cmd, "status" | "now-playing") {
        let pb = &app.state.playback;
        if pb.title.is_empty() {
            return "stopped".to_string();
        }
        let state = if pb.is_playing { "playing" } else { "paused" };
        let cur = crate::app::handlers::fmt_seek(pb.progress_ms);
        let dur = crate::app::handlers::fmt_seek(pb.duration_ms);
        return format!("{state}: {} - {} [{cur}/{dur}]", pb.artist, pb.title);
    }
    if matches!(cmd, "status --json" | "now-playing --json") {
        let pb = &app.state.playback;
        return serde_json::json!({
            "title": pb.title,
            "artist": pb.artist,
            "album": pb.album,
            "uri": app.current_track_uri,
            "is_playing": pb.is_playing,
            "progress_ms": pb.progress_ms,
            "duration_ms": pb.duration_ms,
            "volume": pb.volume,
            "shuffle": pb.shuffle,
            "repeat": format!("{:?}", pb.repeat),
            "speed": pb.speed,
            "loop_a_ms": pb.loop_a_ms,
            "loop_b_ms": pb.loop_b_ms,
            "is_local": pb.is_local,
            "queue_len": app.state.queue_items.len(),
        })
        .to_string();
    }
    if matches!(cmd, "toggle" | "play-pause") {
        app.dispatch(Action::PlayPause);
        return if app.state.playback.is_playing {
            "playing"
        } else {
            "paused"
        }
        .to_string();
    }
    if cmd == "play" {
        if !app.state.playback.is_playing {
            app.dispatch(Action::PlayPause);
        }
        return if app.state.playback.is_playing {
            "playing"
        } else {
            "paused"
        }
        .to_string();
    }
    if cmd == "pause" {
        if app.state.playback.is_playing {
            app.dispatch(Action::PlayPause);
        }
        return if app.state.playback.is_playing {
            "playing"
        } else {
            "paused"
        }
        .to_string();
    }
    if cmd == "next" {
        app.dispatch(Action::NextTrack);
        return "ok".to_string();
    }
    if cmd == "prev" {
        app.dispatch(Action::PrevTrack);
        return "ok".to_string();
    }
    if cmd == "vol+" {
        app.dispatch(Action::VolumeUp);
        return format!("volume: {}", app.state.playback.volume);
    }
    if cmd == "vol-" {
        app.dispatch(Action::VolumeDown);
        return format!("volume: {}", app.state.playback.volume);
    }
    if let Some(arg) = cmd.strip_prefix("volume ") {
        let current = u64::from(app.state.playback.volume);
        let Some(target) = parse_relative_u64(arg.trim(), current, Some(100)) else {
            return "usage: volume <0-100|+n|-n>".to_string();
        };
        if let Some(player) = app.player_mgr.player.as_mut() {
            player.set_volume(target as u8);
            app.state.playback.volume = player.volume();
            app.player_mgr.saved_volume = app.state.playback.volume;
            return format!("volume: {}", app.state.playback.volume);
        }
        return "error: no active player".to_string();
    }
    if let Some(arg) = cmd.strip_prefix("seek ") {
        if app.player_mgr.player.is_none() || app.state.playback.duration_ms == 0 {
            return "error: no active track".to_string();
        }
        let max = Some(app.state.playback.duration_ms);
        let Some(target) = parse_relative_u64(arg.trim(), app.state.playback.progress_ms, max)
        else {
            return "usage: seek <ms|+ms|-ms>".to_string();
        };
        app.state.playback.progress_ms = target;
        app.player_mgr.progress_at_play_start = target;
        if app.state.playback.is_playing {
            app.player_mgr.playing_started_at = Some(Instant::now());
        }
        let _ = app.seek_tx.send(target.min(u64::from(u32::MAX)) as u32);
        return format!("seek: {target}ms");
    }
    if cmd == "loop-a" {
        app.ab_loop_set_a();
        return app
            .state
            .status_msg
            .as_ref()
            .map(|m| m.text.clone())
            .unwrap_or_else(|| "ok".to_string());
    }
    if cmd == "loop-b" {
        app.ab_loop_set_b();
        return app
            .state
            .status_msg
            .as_ref()
            .map(|m| m.text.clone())
            .unwrap_or_else(|| "ok".to_string());
    }
    if cmd == "loop-clear" {
        app.ab_loop_clear();
        return "loop cleared".to_string();
    }
    if cmd == "speed-up" {
        app.adjust_speed(0.1);
        return app
            .state
            .status_msg
            .as_ref()
            .map(|m| m.text.clone())
            .unwrap_or_else(|| "ok".to_string());
    }
    if cmd == "speed-down" {
        app.adjust_speed(-0.1);
        return app
            .state
            .status_msg
            .as_ref()
            .map(|m| m.text.clone())
            .unwrap_or_else(|| "ok".to_string());
    }
    if cmd == "speed-reset" {
        app.reset_speed();
        return app
            .state
            .status_msg
            .as_ref()
            .map(|m| m.text.clone())
            .unwrap_or_else(|| "ok".to_string());
    }
    if let Some(arg) = cmd.strip_prefix("speed ") {
        let Ok(val) = arg.trim().parse::<f32>() else {
            return "usage: speed <0.5-2.0>".to_string();
        };
        if !val.is_finite() {
            return "usage: speed <0.5-2.0>".to_string();
        }
        app.set_playback_speed(val);
        return app
            .state
            .status_msg
            .as_ref()
            .map(|m| m.text.clone())
            .unwrap_or_else(|| "ok".to_string());
    }
    if cmd == "queue-clear" {
        app.queue_clear();
        return "queue cleared".to_string();
    }
    if cmd == "queue-save" {
        app.queue_save();
        return "saving queue".to_string();
    }
    if cmd == "quit" {
        app.dispatch(Action::Quit);
        return "bye".to_string();
    }
    let verb = cmd.split_whitespace().next().unwrap_or("");
    if matches!(
        verb,
        "playlists"
            | "liked"
            | "ls"
            | "search"
            | "search-global"
            | "play-id"
            | "devices"
            | "device"
    ) || cmd.starts_with("play ")
    {
        return format!("error: '{verb}' is only available in daemon mode");
    }
    "unknown command".to_string()
}

pub(crate) fn parse_relative_u64(arg: &str, current: u64, max: Option<u64>) -> Option<u64> {
    let raw = if let Some(rest) = arg.strip_prefix('+') {
        current.saturating_add(rest.parse::<u64>().ok()?)
    } else if let Some(rest) = arg.strip_prefix('-') {
        current.saturating_sub(rest.parse::<u64>().ok()?)
    } else {
        arg.parse::<u64>().ok()?
    };
    Some(match max {
        Some(m) => raw.min(m),
        None => raw,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_relative_u64_handles_abs_and_deltas() {
        assert_eq!(parse_relative_u64("50", 20, Some(100)), Some(50));
        assert_eq!(parse_relative_u64("+25", 90, Some(100)), Some(100));
        assert_eq!(parse_relative_u64("-30", 10, Some(100)), Some(0));
        assert_eq!(parse_relative_u64("abc", 10, Some(100)), None);
    }
}
