use std::time::Instant;

use crate::App;
use crate::app::handlers::fmt_seek;

impl App {
    pub fn ab_loop_set_a(&mut self) {
        let pos = self.state.playback.progress_ms;
        self.state.playback.loop_a_ms = Some(pos);
        if self.state.playback.loop_b_ms.is_some_and(|b| b <= pos) {
            self.state.playback.loop_b_ms = None;
        }
        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
            "Loop A set at {}",
            fmt_seek(pos)
        )));
    }

    pub fn ab_loop_set_b(&mut self) {
        let Some(a) = self.state.playback.loop_a_ms else {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Set loop point A first".to_string(),
            ));
            return;
        };
        let b = self.state.playback.progress_ms;
        if b <= a {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Loop B must be after point A".to_string(),
            ));
            return;
        }
        self.state.playback.loop_b_ms = Some(b);
        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!(
            "Loop A-B active ({} - {})",
            fmt_seek(a),
            fmt_seek(b)
        )));
    }

    pub fn ab_loop_clear(&mut self) {
        self.state.playback.loop_a_ms = None;
        self.state.playback.loop_b_ms = None;
        self.state.status_msg = Some(crate::ui::StatusMsg::info("A-B loop cleared".to_string()));
    }

    pub fn tick_ab_loop(&mut self) {
        if !self.state.playback.is_playing || self.player_mgr.player.is_none() {
            return;
        }
        let (Some(a), Some(b)) = (self.state.playback.loop_a_ms, self.state.playback.loop_b_ms)
        else {
            return;
        };
        if b <= a || self.state.playback.progress_ms < b {
            return;
        }
        self.state.playback.progress_ms = a;
        self.player_mgr.progress_at_play_start = a;
        self.player_mgr.playing_started_at = Some(Instant::now());
        let _ = self.seek_tx.send(a as u32);
        self.needs_redraw = true;
    }

    pub fn adjust_speed(&mut self, delta: f32) {
        let current = self.state.playback.speed;
        self.set_playback_speed(current + delta);
    }

    pub fn reset_speed(&mut self) {
        self.set_playback_speed(1.0);
    }

    pub fn set_playback_speed(&mut self, speed: f32) {
        let Some(player) = self.player_mgr.player.as_mut() else {
            self.no_player_status();
            return;
        };
        if !player.set_speed(speed) {
            self.state.status_msg = Some(crate::ui::StatusMsg::info(
                "Playback speed is only supported for local audio".to_string(),
            ));
            return;
        }
        let actual = player.speed();
        if self.state.playback.is_playing {
            self.player_mgr.progress_at_play_start = self.state.playback.progress_ms;
            self.player_mgr.playing_started_at = Some(Instant::now());
        }
        self.state.playback.speed = actual;
        let label = format!("{actual:.2}x");
        self.state.osd = Some(crate::ui::Osd::new("Speed", Some(label.clone())));
        self.state.status_msg = Some(crate::ui::StatusMsg::info(format!("Speed {label}")));
        self.needs_redraw = true;
    }
}
