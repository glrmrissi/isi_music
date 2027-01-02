use anyhow::{Context, Result};
use chrono::Local;
use std::path::PathBuf;

use crate::App;
use crate::app::deferred::AppEvent;
use crate::player::QueuedTrack;
use crate::player::local::LocalTrack;
use crate::ui::Focus;

impl App {
    pub fn queue_move(&mut self, delta: isize) {
        if delta == 0 {
            return;
        }
        if self.state.focus != Focus::Queue {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Focus the Queue panel (4) to reorder items".to_string(),
            ));
            return;
        }
        let Some(idx) = self.state.queue_list.selected() else {
            return;
        };
        let active_len = self
            .player_mgr
            .player
            .as_ref()
            .map(|p| p.user_queue().len())
            .unwrap_or(0);
        let parked_len = self
            .player_mgr
            .parked_player
            .as_ref()
            .map(|p| p.user_queue().len())
            .unwrap_or(0);

        let (moved, new_idx) = if idx < active_len {
            let Some(target) = checked_offset(idx, delta, active_len) else {
                return;
            };
            let ok = self
                .player_mgr
                .player
                .as_mut()
                .is_some_and(|p| p.move_in_user_queue(idx, target));
            (ok, target)
        } else if idx < active_len + parked_len {
            let local = idx - active_len;
            let Some(target) = checked_offset(local, delta, parked_len) else {
                return;
            };
            let ok = self
                .player_mgr
                .parked_player
                .as_mut()
                .is_some_and(|p| p.move_in_user_queue(local, target));
            (ok, active_len + target)
        } else {
            let pending_start = active_len + parked_len;
            let local = idx - pending_start;
            let pending_len = self.player_mgr.pending_queue.len();
            let Some(target) = checked_offset(local, delta, pending_len) else {
                return;
            };
            let item = self.player_mgr.pending_queue.remove(local);
            self.player_mgr.pending_queue.insert(target, item);
            (true, pending_start + target)
        };

        if moved {
            self.sync_queue_display();
            self.state.queue_list.select(Some(new_idx));
            self.needs_redraw = true;
        }
    }

    pub fn queue_clear(&mut self) {
        if let Some(player) = self.player_mgr.player.as_mut() {
            player.clear_user_queue();
        }
        if let Some(player) = self.player_mgr.parked_player.as_mut() {
            player.clear_user_queue();
        }
        self.player_mgr.pending_queue.clear();
        self.sync_queue_display();
        self.state.queue_list.select(None);
        self.state.status_msg = Some(crate::ui::StatusMsg::info("Queue cleared".to_string()));
        self.needs_redraw = true;
    }

    pub fn queue_save(&mut self) {
        self.queue_save_with_reply(None);
    }

    pub fn queue_save_with_reply(
        &mut self,
        reply_tx: Option<tokio::sync::oneshot::Sender<String>>,
    ) {
        let mut all = Vec::new();
        if let Some(p) = self.player_mgr.player.as_ref() {
            all.extend(p.user_queue().iter().cloned());
        }
        if let Some(p) = self.player_mgr.parked_player.as_ref() {
            all.extend(p.user_queue().iter().cloned());
        }
        all.extend(self.player_mgr.pending_queue.iter().cloned());

        if all.is_empty() {
            let msg = "Queue is empty".to_string();
            self.state.status_msg = Some(crate::ui::StatusMsg::info(msg.clone()));
            if let Some(tx) = reply_tx {
                let _ = tx.send(msg);
            }
            return;
        }

        let (local, spotify_tracks): (Vec<_>, Vec<_>) =
            all.into_iter().partition(|t| t.uri.starts_with("file://"));
        let spotify_uris: Vec<String> = spotify_tracks
            .into_iter()
            .map(|t| t.uri)
            .filter(|u| u.starts_with("spotify:"))
            .collect();

        let stamp = Local::now().format("%Y%m%d-%H%M%S").to_string();
        let playlist_name = format!("isi-music queue {stamp}");
        let tx = self.app_event_tx.clone();
        let can_spotify = !spotify_uris.is_empty()
            && self.spotify_enabled
            && self
                .spotify
                .authenticated
                .load(std::sync::atomic::Ordering::Relaxed);
        let spotify_skipped = !spotify_uris.is_empty() && !can_spotify;

        if !local.is_empty() && !can_spotify {
            tokio::task::spawn_blocking(move || {
                let res = save_local_m3u(&local, &stamp);
                let _ = tx.send(AppEvent::apply(move |app| {
                    let msg = match res {
                        Ok(path) => {
                            let m = if spotify_skipped {
                                format!(
                                    "Saved local queue to {} (Spotify tracks skipped: not connected)",
                                    path.display()
                                )
                            } else {
                                format!("Saved queue to {}", path.display())
                            };
                            app.state.status_msg = Some(crate::ui::StatusMsg::info(m.clone()));
                            m
                        }
                        Err(e) => {
                            let m = format!("Failed to save queue: {e}");
                            app.state.status_msg = Some(crate::ui::StatusMsg::error(m.clone()));
                            m
                        }
                    };
                    if let Some(reply) = reply_tx {
                        let _ = reply.send(msg);
                    }
                }));
            });
            return;
        }

        if !can_spotify {
            let msg = "Connect Spotify to save streaming queue items".to_string();
            self.state.status_msg = Some(crate::ui::StatusMsg::info(msg.clone()));
            if let Some(tx) = reply_tx {
                let _ = tx.send(msg);
            }
            return;
        }

        let spotify = std::sync::Arc::clone(&self.spotify);
        tokio::spawn(async move {
            let m3u_res = if local.is_empty() {
                None
            } else {
                let stamp_copy = stamp.clone();
                Some(
                    tokio::task::spawn_blocking(move || save_local_m3u(&local, &stamp_copy))
                        .await
                        .map_err(|e| anyhow::anyhow!("m3u task failed: {e}"))
                        .and_then(|r| r),
                )
            };

            let pl_res = async {
                let pl = spotify
                    .create_playlist(&playlist_name, false, Some("Saved from isi-music queue"))
                    .await?;
                for chunk in spotify_uris.chunks(100) {
                    spotify
                        .add_tracks_to_playlist(&pl.id, chunk, None)
                        .await
                        .map_err(|e| {
                            anyhow::anyhow!(
                                "created playlist \"{}\" but failed adding tracks: {e}",
                                pl.name
                            )
                        })?;
                }
                Ok::<_, anyhow::Error>(pl)
            }
            .await;

            let _ = tx.send(AppEvent::apply(move |app| {
                let msg = match (pl_res, m3u_res) {
                    (Ok(pl), Some(Ok(path))) => {
                        let m = format!("Saved \"{}\" and {}", pl.name, path.display());
                        app.state.playlists.push(pl);
                        app.state.status_msg = Some(crate::ui::StatusMsg::info(m.clone()));
                        m
                    }
                    (Ok(pl), None) => {
                        let m = format!("Saved queue as playlist \"{}\"", pl.name);
                        app.state.playlists.push(pl);
                        app.state.status_msg = Some(crate::ui::StatusMsg::info(m.clone()));
                        m
                    }
                    (Ok(pl), Some(Err(e))) => {
                        let m = format!("Saved \"{}\" but failed local .m3u: {e}", pl.name);
                        app.state.playlists.push(pl);
                        app.state.status_msg = Some(crate::ui::StatusMsg::error(m.clone()));
                        m
                    }
                    (Err(e), Some(Ok(path))) => {
                        let m =
                            format!("Saved {}, but Spotify playlist failed: {e}", path.display());
                        app.state.status_msg = Some(crate::ui::StatusMsg::error(m.clone()));
                        m
                    }
                    (Err(e), _) => {
                        let m = format!("Failed to save queue playlist: {e}");
                        app.state.status_msg = Some(crate::ui::StatusMsg::error(m.clone()));
                        m
                    }
                };
                if let Some(reply) = reply_tx {
                    let _ = reply.send(msg);
                }
            }));
        });
    }
}

fn checked_offset(idx: usize, delta: isize, len: usize) -> Option<usize> {
    let target = idx.checked_add_signed(delta)?;
    (target < len).then_some(target)
}

pub fn format_m3u(tracks: &[QueuedTrack]) -> String {
    let mut out = String::from("#EXTM3U\n");
    for t in tracks {
        let secs = t.duration_ms / 1000;
        let raw_label = if t.artist.is_empty() {
            t.name.clone()
        } else {
            format!("{} - {}", t.artist, t.name)
        };
        let label = crate::app::metadata::sanitize_inline(&raw_label);
        let path = LocalTrack::uri_to_path(&t.uri);
        out.push_str(&format!("#EXTINF:{secs},{label}\n{}\n", path.display()));
    }
    out
}

fn save_local_m3u(tracks: &[QueuedTrack], stamp: &str) -> Result<PathBuf> {
    let base = dirs::data_dir()
        .or_else(dirs::audio_dir)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("isi-music").join("queues");
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("failed to create queue dir {}", dir.display()))?;
    let mut path = dir.join(format!("queue-{stamp}.m3u"));
    let mut counter = 1u32;
    while path.exists() {
        path = dir.join(format!("queue-{stamp}-{counter}.m3u"));
        counter += 1;
    }
    std::fs::write(&path, format_m3u(tracks))
        .with_context(|| format!("failed to write {}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_m3u_writes_header_extinf_and_path() {
        let tracks = vec![QueuedTrack {
            uri: "file:///tmp/song.flac".into(),
            name: "Song".into(),
            artist: "Artist".into(),
            album: "Album".into(),
            duration_ms: 125_000,
            cover_path: None,
        }];
        let out = format_m3u(&tracks);
        assert!(out.starts_with("#EXTM3U\n"));
        assert!(out.contains("#EXTINF:125,Artist - Song\n"));
        assert!(out.contains("/tmp/song.flac\n"));
    }

    #[test]
    fn checked_offset_respects_segment_bounds() {
        assert_eq!(checked_offset(0, -1, 3), None);
        assert_eq!(checked_offset(2, 1, 3), None);
        assert_eq!(checked_offset(1, -1, 3), Some(0));
        assert_eq!(checked_offset(1, 1, 3), Some(2));
    }
}
