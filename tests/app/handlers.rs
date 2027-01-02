use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use super::super::App;
use crate::keybinds::Action;
use crate::player::{QueuedTrack, RepeatMode};
use crate::spotify::RepeatState;
use crate::spotify::TrackSummary;
use crate::ui::Focus;

#[allow(clippy::duplicate_mod)]
#[path = "mock_player.rs"]
mod mock_player;
use mock_player::MockPlayer;

// ---------------------------------------------------------------------------
// Pure action tests (no player, no spotify)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn dispatch_toggle_radio_toggles_on_and_off() {
    let mut app = App::new_for_test().await;
    assert!(!app.state.playback.radio_mode);

    app.dispatch(Action::ToggleRadio);
    assert!(app.state.playback.radio_mode);
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("Radio mode on")
    );

    app.dispatch(Action::ToggleRadio);
    assert!(!app.state.playback.radio_mode);
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("Radio mode off")
    );
}

#[tokio::test]
async fn dispatch_toggle_compact_toggles_mode() {
    let mut app = App::new_for_test().await;
    assert!(!app.state.compact_mode);

    app.dispatch(Action::ToggleCompact);
    assert!(app.state.compact_mode);

    app.dispatch(Action::ToggleCompact);
    assert!(!app.state.compact_mode);
}

#[tokio::test]
async fn dispatch_toggle_compact_when_in_library_focus_switches_to_tracks() {
    let mut app = App::new_for_test().await;
    app.state.compact_mode = false;
    app.state.focus = Focus::Library;

    app.dispatch(Action::ToggleCompact);
    assert!(app.state.compact_mode);
    assert_eq!(app.state.focus, Focus::Tracks);
}

#[tokio::test]
async fn dispatch_toggle_compact_keeps_search_focus() {
    let mut app = App::new_for_test().await;
    app.state.compact_mode = false;
    app.state.focus = Focus::Search;

    app.dispatch(Action::ToggleCompact);
    assert!(app.state.compact_mode);
    assert_eq!(app.state.focus, Focus::Search);
}

#[tokio::test]
async fn dispatch_toggle_fullscreen_no_title_is_noop() {
    let mut app = App::new_for_test().await;
    app.state.playback.title.clear();
    app.state.fullscreen_player = false;

    app.dispatch(Action::ToggleFullscreen);
    assert!(!app.state.fullscreen_player);
}

#[tokio::test]
async fn dispatch_toggle_fullscreen_with_title_toggles() {
    let mut app = App::new_for_test().await;
    app.state.playback.title = "Test Song".to_string();
    app.state.fullscreen_player = false;

    app.dispatch(Action::ToggleFullscreen);
    assert!(app.state.fullscreen_player);

    app.dispatch(Action::ToggleFullscreen);
    assert!(!app.state.fullscreen_player);
}

#[tokio::test]
async fn dispatch_toggle_visualizer_toggles() {
    let mut app = App::new_for_test().await;
    app.state.show_visualizer = false;

    app.dispatch(Action::ToggleVisualizer);
    assert!(app.state.show_visualizer);
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("Visualizer enabled")
    );
    assert_eq!(
        app.settings_panel
            .as_ref()
            .and_then(|p| p.config.ui.show_visualizer),
        Some(true)
    );

    app.dispatch(Action::ToggleVisualizer);
    assert!(!app.state.show_visualizer);
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("Visualizer disabled")
    );
    assert_eq!(
        app.settings_panel
            .as_ref()
            .and_then(|p| p.config.ui.show_visualizer),
        Some(false)
    );
}

#[tokio::test]
async fn dispatch_toggle_lyrics_toggles_and_sets_status() {
    let mut app = App::new_for_test().await;
    app.state.show_lyrics = false;

    app.dispatch(Action::ToggleLyrics);
    assert!(app.state.show_lyrics);
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("Lyrics panel on")
    );
    assert_eq!(
        app.settings_panel
            .as_ref()
            .and_then(|p| p.config.ui.show_lyrics),
        Some(true)
    );
    assert_eq!(
        app.settings_panel
            .as_ref()
            .and_then(|p| p.settings.lock().ok())
            .and_then(|s| s.config.ui.show_lyrics),
        Some(true)
    );

    app.dispatch(Action::ToggleLyrics);
    assert!(!app.state.show_lyrics);
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("Lyrics panel off")
    );
    assert_eq!(
        app.settings_panel
            .as_ref()
            .and_then(|p| p.config.ui.show_lyrics),
        Some(false)
    );
    assert_eq!(
        app.settings_panel
            .as_ref()
            .and_then(|p| p.settings.lock().ok())
            .and_then(|s| s.config.ui.show_lyrics),
        Some(false)
    );
}

#[tokio::test]
async fn settings_lyrics_display_toggle_persists() {
    let mut app = App::new_for_test().await;
    app.state.show_lyrics = false;
    {
        let panel = app.settings_panel.as_mut().unwrap();
        panel.visible = true;
        panel.focused_section = crate::ui::options::SettingsSection::General;
        #[cfg(feature = "album-art")]
        {
            panel.selected_item = 3;
        }
        #[cfg(not(feature = "album-art"))]
        {
            panel.selected_item = 1;
        }
    }

    app.handle_key(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    )
    .expect("handle_key");

    assert!(app.state.show_lyrics);
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("Lyrics panel on")
    );
    assert_eq!(
        app.settings_panel
            .as_ref()
            .and_then(|p| p.config.ui.show_lyrics),
        Some(true)
    );
    assert_eq!(
        app.settings_panel
            .as_ref()
            .and_then(|p| p.settings.lock().ok())
            .and_then(|s| s.config.ui.show_lyrics),
        Some(true)
    );
}

#[tokio::test]
async fn settings_mono_audio_toggle_persists_and_reaches_player() {
    let mut app = App::new_for_test().await;
    app.state.mono_audio = false;
    let mono_flag = Arc::new(AtomicBool::new(false));
    let mut mock = MockPlayer::new(Arc::default(), Arc::default());
    mock.mono_enabled = Arc::clone(&mono_flag);
    app.player_mgr.player = Some(Box::new(mock));
    {
        let panel = app.settings_panel.as_mut().unwrap();
        panel.visible = true;
        panel.focused_section = crate::ui::options::SettingsSection::General;
        #[cfg(feature = "album-art")]
        {
            panel.selected_item = 5;
        }
        #[cfg(not(feature = "album-art"))]
        {
            panel.selected_item = 3;
        }
    }

    app.handle_key(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    )
    .expect("handle_key");

    assert!(app.state.mono_audio);
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("Mono audio enabled")
    );
    assert!(mono_flag.load(Ordering::Relaxed));
    assert_eq!(
        app.settings_panel.as_ref().map(|p| p.config.audio.mono),
        Some(true)
    );
    assert_eq!(
        app.settings_panel
            .as_ref()
            .and_then(|p| p.settings.lock().ok())
            .map(|s| s.config.audio.mono),
        Some(true)
    );
}

#[tokio::test]
async fn settings_equalizer_adjusts_band_and_reaches_player() {
    let mut app = App::new_for_test().await;
    let eq_flag = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let mut mock = MockPlayer::new(Arc::default(), Arc::default());
    mock.eq_gains = Arc::clone(&eq_flag);
    app.player_mgr.player = Some(Box::new(mock));
    {
        let panel = app.settings_panel.as_mut().unwrap();
        panel.visible = true;
        panel.focused_section = crate::ui::options::SettingsSection::Equalizer;
        panel.selected_item = 1;
    }

    app.handle_key(
        crossterm::event::KeyCode::Right,
        crossterm::event::KeyModifiers::NONE,
    )
    .expect("handle_key");

    assert_eq!(app.state.eq_gains[0], 1);
    assert_eq!(
        app.settings_panel
            .as_ref()
            .map(|p| p.config.audio.eq_gains[0]),
        Some(1)
    );
    assert_eq!(
        eq_flag.load(Ordering::Relaxed),
        crate::audio::eq::pack_gains(&[1, 0, 0, 0, 0, 0])
    );

    app.handle_key(
        crossterm::event::KeyCode::Left,
        crossterm::event::KeyModifiers::NONE,
    )
    .expect("handle_key");

    assert_eq!(app.state.eq_gains[0], 0);
    assert_eq!(eq_flag.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn settings_equalizer_preset_cycles_and_reset_restores_flat() {
    let mut app = App::new_for_test().await;
    {
        let panel = app.settings_panel.as_mut().unwrap();
        panel.visible = true;
        panel.focused_section = crate::ui::options::SettingsSection::Equalizer;
        panel.selected_item = 0;
    }

    app.handle_key(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    )
    .expect("handle_key");

    assert_eq!(app.state.eq_gains, crate::audio::eq::EQ_PRESETS[1].1);
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("EQ: Bass Booster")
    );

    {
        let panel = app.settings_panel.as_mut().unwrap();
        panel.selected_item = crate::audio::eq::EQ_BANDS + 1;
    }
    app.handle_key(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    )
    .expect("handle_key");

    assert_eq!(app.state.eq_gains, [0; crate::audio::eq::EQ_BANDS]);
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("EQ: Flat")
    );
}

#[tokio::test]
async fn settings_equalizer_preset_row_arrows_cycle_presets() {
    let mut app = App::new_for_test().await;
    {
        let panel = app.settings_panel.as_mut().unwrap();
        panel.visible = true;
        panel.focused_section = crate::ui::options::SettingsSection::Equalizer;
        panel.selected_item = 0;
    }

    app.handle_key(
        crossterm::event::KeyCode::Right,
        crossterm::event::KeyModifiers::NONE,
    )
    .expect("handle_key");
    assert_eq!(app.state.eq_gains, crate::audio::eq::EQ_PRESETS[1].1);

    app.handle_key(
        crossterm::event::KeyCode::Left,
        crossterm::event::KeyModifiers::NONE,
    )
    .expect("handle_key");
    assert_eq!(app.state.eq_gains, [0; crate::audio::eq::EQ_BANDS]);

    app.handle_key(
        crossterm::event::KeyCode::Left,
        crossterm::event::KeyModifiers::NONE,
    )
    .expect("handle_key");
    assert_eq!(
        app.state.eq_gains,
        crate::audio::eq::EQ_PRESETS[crate::audio::eq::EQ_PRESETS.len() - 1].1
    );
}

#[tokio::test]
async fn settings_equalizer_reset_row_arrows_are_noop() {
    let mut app = App::new_for_test().await;
    {
        let panel = app.settings_panel.as_mut().unwrap();
        panel.visible = true;
        panel.focused_section = crate::ui::options::SettingsSection::Equalizer;
        panel.selected_item = crate::audio::eq::EQ_BANDS + 1;
        panel.config.audio.eq_gains = [3; crate::audio::eq::EQ_BANDS];
        app.state.eq_gains = [3; crate::audio::eq::EQ_BANDS];
    }

    app.handle_key(
        crossterm::event::KeyCode::Left,
        crossterm::event::KeyModifiers::NONE,
    )
    .expect("handle_key");

    assert_eq!(app.state.eq_gains, [3; crate::audio::eq::EQ_BANDS]);
    assert!(app.state.status_msg.is_none());
}

#[cfg(feature = "album-art")]
#[tokio::test]
async fn settings_track_thumbnails_toggle_persists() {
    let mut app = App::new_for_test().await;
    app.state.show_track_thumbs = false;
    {
        let panel = app.settings_panel.as_mut().unwrap();
        panel.visible = true;
        panel.focused_section = crate::ui::options::SettingsSection::General;
        panel.selected_item = 1;
    }

    app.handle_key(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    )
    .expect("handle_key");

    assert!(app.state.show_track_thumbs);
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("Track thumbnails enabled")
    );
    assert_eq!(
        app.settings_panel
            .as_ref()
            .and_then(|p| p.config.ui.track_thumbnails),
        Some(true)
    );
}

#[tokio::test]
async fn settings_ascii_art_toggle_flips_state() {
    let mut app = App::new_for_test().await;
    app.state.show_ascii_art = false;
    {
        let panel = app.settings_panel.as_mut().unwrap();
        panel.visible = true;
        panel.focused_section = crate::ui::options::SettingsSection::General;
        #[cfg(feature = "album-art")]
        {
            panel.selected_item = 8;
        }
        #[cfg(not(feature = "album-art"))]
        {
            panel.selected_item = 6;
        }
    }

    app.handle_key(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    )
    .expect("handle_key");

    assert!(app.state.show_ascii_art);
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("ASCII art enabled")
    );
}

#[tokio::test]
async fn settings_transparent_background_toggle_flips_ui_theme() {
    let mut app = App::new_for_test().await;
    assert!(!app.ui.theme_snapshot().transparent_background);
    {
        let panel = app.settings_panel.as_mut().unwrap();
        panel.visible = true;
        panel.focused_section = crate::ui::options::SettingsSection::General;
        #[cfg(feature = "album-art")]
        {
            panel.selected_item = 9;
        }
        #[cfg(not(feature = "album-art"))]
        {
            panel.selected_item = 7;
        }
    }

    app.handle_key(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    )
    .expect("handle_key");

    assert!(app.ui.theme_snapshot().transparent_background);
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("Transparent background enabled")
    );
}

#[tokio::test]
async fn settings_general_renders_lyrics_display() {
    let mut app = App::new_for_test().await;
    let panel = app.settings_panel.as_mut().unwrap();
    panel.visible = true;
    panel.focused_section = crate::ui::options::SettingsSection::General;

    let mut terminal =
        ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).expect("test terminal");
    let theme = crate::utils::theme::Theme::default();
    terminal
        .draw(|frame| panel.render(frame, &app.state, &theme, true))
        .expect("render settings");

    let rendered = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect::<String>();
    assert!(rendered.contains("Lyrics Display"));
}

#[tokio::test]
async fn dispatch_toggle_lyrics_warns_when_fetching_disabled() {
    let mut app = App::new_for_test().await;
    app.state.show_lyrics = false;
    app.enable_lyrics = false;

    app.dispatch(Action::ToggleLyrics);
    assert!(app.state.show_lyrics);
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("Lyrics panel on (fetching disabled in Settings)")
    );
}

#[tokio::test]
async fn dispatch_quit_sets_flag() {
    let mut app = App::new_for_test().await;
    assert!(!app.should_quit);

    app.dispatch(Action::Quit);
    assert!(app.should_quit);
}

#[tokio::test]
async fn dispatch_search_starts_search() {
    let mut app = App::new_for_test().await;
    app.state.search_active = false;

    app.dispatch(Action::Search);
    assert!(app.state.search_active);
}

#[tokio::test]
async fn dispatch_back_exits_fullscreen() {
    let mut app = App::new_for_test().await;
    app.state.fullscreen_player = true;

    app.dispatch(Action::Back);
    assert!(!app.state.fullscreen_player);
}

#[tokio::test]
async fn dispatch_back_clears_search_results() {
    let mut app = App::new_for_test().await;
    app.state.search_results = Some(crate::ui::SearchResults::new(
        "test".into(),
        crate::spotify::FullSearchResults::empty(),
    ));

    app.dispatch(Action::Back);
    assert!(app.state.search_results.is_none());
}

#[tokio::test]
async fn dispatch_toggle_debug_does_not_panic() {
    let mut app = App::new_for_test().await;
    app.dispatch(Action::ToggleDebug);
    app.dispatch(Action::ToggleDebug);
}

#[tokio::test]
async fn dispatch_sort_tracks_no_crash() {
    let mut app = App::new_for_test().await;
    app.state.active_content = crate::ui::ActiveContent::Tracks;
    app.dispatch(Action::SortTracks);
}

#[tokio::test]
async fn dispatch_options_panel_toggles() {
    let mut app = App::new_for_test().await;
    let was_visible = app.settings_panel.as_ref().unwrap().visible;

    app.dispatch(Action::OptionsPanel);
    assert_ne!(app.settings_panel.as_ref().unwrap().visible, was_visible);

    app.dispatch(Action::OptionsPanel);
    assert_eq!(app.settings_panel.as_ref().unwrap().visible, was_visible);
}

#[tokio::test]
async fn dispatch_scroll_unsynced_lyrics() {
    let mut app = App::new_for_test().await;
    app.state.fullscreen_player = true;
    app.state.playback.lyrics = Some(crate::utils::lyrics::LyricsData {
        is_synced: false,
        lines: vec![
            crate::utils::lyrics::LyricLine {
                time_ms: 0,
                text: "line 1".into(),
            },
            crate::utils::lyrics::LyricLine {
                time_ms: 1000,
                text: "line 2".into(),
            },
        ],
    });

    app.dispatch(Action::ScrollDown);
    assert_eq!(app.state.playback.lyrics_scroll, 4);

    app.dispatch(Action::ScrollUp);
    assert_eq!(app.state.playback.lyrics_scroll, 0);
}

#[tokio::test]
async fn dispatch_scroll_synced_lyrics_is_noop() {
    let mut app = App::new_for_test().await;
    app.state.fullscreen_player = true;
    app.state.playback.lyrics = Some(crate::utils::lyrics::LyricsData {
        is_synced: true,
        lines: vec![
            crate::utils::lyrics::LyricLine {
                time_ms: 0,
                text: "line 1".into(),
            },
            crate::utils::lyrics::LyricLine {
                time_ms: 1000,
                text: "line 2".into(),
            },
        ],
    });

    app.dispatch(Action::ScrollDown);
    assert_eq!(app.state.playback.lyrics_scroll, 0);
}

// ---------------------------------------------------------------------------
// Player action tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn dispatch_play_pause_pauses_playing_track() {
    let mut app = App::new_for_test().await;
    let mut mock = Box::new(MockPlayer::new(Arc::default(), Arc::default()));
    mock.is_playing = true;
    app.player_mgr.player = Some(mock);
    app.state.playback.is_playing = true;

    app.dispatch(Action::PlayPause);

    assert!(!app.state.playback.is_playing);
    assert!(!app.player_mgr.player.as_ref().unwrap().is_playing());
}

#[tokio::test]
async fn dispatch_play_pause_resumes_paused_track() {
    let mut app = App::new_for_test().await;
    let mock = Box::new(MockPlayer::new(Arc::default(), Arc::default()));
    app.player_mgr.player = Some(mock);
    app.state.playback.is_playing = false;

    app.dispatch(Action::PlayPause);

    assert!(app.state.playback.is_playing);
    assert!(app.player_mgr.player.as_ref().unwrap().is_playing());
}

#[tokio::test]
async fn dispatch_next_track_calls_player_next() {
    let mut app = App::new_for_test().await;
    let next_flag = Arc::new(AtomicBool::new(false));
    let mock = Box::new(MockPlayer::new(Arc::clone(&next_flag), Arc::default()));
    app.player_mgr.player = Some(mock);

    app.dispatch(Action::NextTrack);

    assert!(next_flag.load(Ordering::Relaxed));
}

#[tokio::test]
async fn dispatch_prev_track_calls_player_prev() {
    let mut app = App::new_for_test().await;
    let prev_flag = Arc::new(AtomicBool::new(false));
    let mock = Box::new(MockPlayer::new(Arc::default(), Arc::clone(&prev_flag)));
    app.player_mgr.player = Some(mock);

    app.dispatch(Action::PrevTrack);

    assert!(prev_flag.load(Ordering::Relaxed));
}

#[tokio::test]
async fn dispatch_next_track_without_player_does_not_panic() {
    let mut app = App::new_for_test().await;
    app.player_mgr.player = None;

    app.dispatch(Action::NextTrack);
}

#[tokio::test]
async fn dispatch_volume_up_increases_volume() {
    let mut app = App::new_for_test().await;
    let mut mock = Box::new(MockPlayer::new(Arc::default(), Arc::default()));
    mock.volume = 40;
    app.player_mgr.player = Some(mock);
    app.state.playback.volume = 40;

    app.dispatch(Action::VolumeUp);

    assert_eq!(app.state.playback.volume, 50);
}

#[tokio::test]
async fn dispatch_volume_down_decreases_volume() {
    let mut app = App::new_for_test().await;
    let mut mock = Box::new(MockPlayer::new(Arc::default(), Arc::default()));
    mock.volume = 40;
    app.player_mgr.player = Some(mock);
    app.state.playback.volume = 40;

    app.dispatch(Action::VolumeDown);

    assert_eq!(app.state.playback.volume, 30);
}

#[tokio::test]
async fn dispatch_volume_no_player_does_not_panic() {
    let mut app = App::new_for_test().await;
    app.player_mgr.player = None;

    app.dispatch(Action::VolumeUp);
}

#[tokio::test]
async fn dispatch_toggle_shuffle_toggles() {
    let mut app = App::new_for_test().await;
    let mut mock = Box::new(MockPlayer::new(Arc::default(), Arc::default()));
    mock.shuffle = false;
    app.player_mgr.player = Some(mock);
    app.state.playback.shuffle = false;

    app.dispatch(Action::ToggleShuffle);

    assert!(app.state.playback.shuffle);
}

#[tokio::test]
async fn dispatch_cycle_repeat_cycles_through_modes() {
    let mut app = App::new_for_test().await;
    let mut mock = Box::new(MockPlayer::new(Arc::default(), Arc::default()));
    mock.repeat = RepeatMode::Off;
    app.player_mgr.player = Some(mock);

    app.dispatch(Action::CycleRepeat);
    assert_eq!(app.state.playback.repeat, RepeatState::Context);

    app.dispatch(Action::CycleRepeat);
    assert_eq!(app.state.playback.repeat, RepeatState::Track);

    app.dispatch(Action::CycleRepeat);
    assert_eq!(app.state.playback.repeat, RepeatState::Off);
}

#[tokio::test]
async fn dispatch_add_to_queue_appends_to_player_queue() {
    let mut app = App::new_for_test().await;
    let mock = Box::new(MockPlayer::new(Arc::default(), Arc::default()));
    app.player_mgr.player = Some(mock);
    app.state.active_content = crate::ui::ActiveContent::Tracks;
    app.state.tracks = vec![TrackSummary {
        uri: "spotify:track:abc".into(),
        name: "Test Track".into(),
        artist: "Test Artist".into(),
        album: "Test Album".into(),
        duration_ms: 200_000,
        cover_path: None,
        thumb_url: None,
        added_at: None,
    }];
    app.state.track_list.select(Some(0));
    app.state.sorted_track_indices = vec![0];

    app.dispatch(Action::AddToQueue);

    let player = app.player_mgr.player.as_ref().unwrap();
    assert_eq!(player.user_queue().len(), 1);
    assert_eq!(player.user_queue()[0].name, "Test Track");
}

#[tokio::test]
async fn dispatch_add_to_queue_uses_search_results_when_present() {
    let mut app = App::new_for_test().await;
    let mock = Box::new(MockPlayer::new(Arc::default(), Arc::default()));
    app.player_mgr.player = Some(mock);

    let search_track = TrackSummary {
        uri: "spotify:track:search".into(),
        name: "Search Track".into(),
        artist: "Search Artist".into(),
        album: "Search Album".into(),
        duration_ms: 180_000,
        cover_path: None,
        thumb_url: None,
        added_at: None,
    };
    let full = crate::spotify::FullSearchResults {
        tracks: vec![search_track],
        artists: vec![],
        albums: vec![],
        playlists: vec![],
        shows: vec![],
        episodes: vec![],
        tracks_total: 1,
        artists_total: 0,
        albums_total: 0,
        playlists_total: 0,
        shows_total: 0,
        episodes_total: 0,
    };
    app.state.search_results = Some(crate::ui::SearchResults::new("query".into(), full));

    app.state.active_content = crate::ui::ActiveContent::Tracks;
    app.state.tracks = vec![TrackSummary {
        uri: "spotify:track:library".into(),
        name: "Library Track".into(),
        artist: "Library Artist".into(),
        album: "Library Album".into(),
        duration_ms: 200_000,
        cover_path: None,
        thumb_url: None,
        added_at: None,
    }];
    app.state.track_list.select(Some(0));
    app.state.sorted_track_indices = vec![0];

    app.dispatch(Action::AddToQueue);

    let player = app.player_mgr.player.as_ref().unwrap();
    assert_eq!(player.user_queue().len(), 1);
    assert_eq!(player.user_queue()[0].uri, "spotify:track:search");
}

#[tokio::test]
async fn dispatch_add_to_queue_does_not_queue_when_spotify_disabled() {
    let mut app = App::new_for_test().await;
    app.spotify_enabled = false;
    app.state.active_content = crate::ui::ActiveContent::Tracks;
    app.state.tracks = vec![TrackSummary {
        uri: "spotify:track:disabled".into(),
        name: "Disabled Track".into(),
        artist: "Artist".into(),
        album: "Album".into(),
        duration_ms: 180_000,
        cover_path: None,
        thumb_url: None,
        added_at: None,
    }];
    app.state.track_list.select(Some(0));
    app.state.sorted_track_indices = vec![0];

    app.dispatch(Action::AddToQueue);

    assert!(app.player_mgr.pending_queue.is_empty());
    assert!(app.state.status_msg.is_some());
}

#[tokio::test]
async fn dispatch_enter_on_pending_queue_item_sets_status() {
    let mut app = App::new_for_test().await;
    app.player_mgr.pending_queue.push(QueuedTrack {
        uri: "spotify:track:pending".into(),
        name: "Pending Track".into(),
        artist: "Artist".into(),
        album: String::new(),
        duration_ms: 180_000,
        cover_path: None,
    });
    app.sync_queue_display();
    app.state.focus = Focus::Queue;
    app.state.queue_list.select(Some(0));

    app.dispatch(Action::Enter);

    assert_eq!(app.player_mgr.pending_queue.len(), 1);
    assert!(
        app.state
            .status_msg
            .as_ref()
            .is_some_and(|m| m.text.contains("waiting for its player"))
    );
}

#[tokio::test]
async fn dispatch_remove_from_queue_removes_item() {
    let mut app = App::new_for_test().await;
    let mut mock = Box::new(MockPlayer::new(Arc::default(), Arc::default()));
    mock.user_queue.push(QueuedTrack {
        uri: "spotify:track:abc".into(),
        name: "Track 1".into(),
        artist: "Artist".into(),
        album: String::new(),
        duration_ms: 200_000,
        cover_path: None,
    });
    app.player_mgr.player = Some(mock);
    app.state.focus = Focus::Queue;
    app.state.queue_list.select(Some(0));
    app.sync_queue_display();

    app.dispatch(Action::RemoveFromQueue);

    let player = app.player_mgr.player.as_ref().unwrap();
    assert!(player.user_queue().is_empty());
}

#[tokio::test]
async fn dispatch_play_pause_without_player_does_not_panic() {
    let mut app = App::new_for_test().await;
    app.player_mgr.player = None;
    app.state.playback.is_playing = false;

    app.dispatch(Action::PlayPause);
}

#[tokio::test]
async fn dispatch_seek_forward_and_backward() {
    let mut app = App::new_for_test().await;
    let mock = Box::new(MockPlayer::new(Arc::default(), Arc::default()));
    app.player_mgr.player = Some(mock);
    app.state.playback.duration_ms = 100_000;
    app.state.playback.progress_ms = 20_000;

    app.dispatch(Action::SeekForward);
    assert_eq!(app.state.playback.progress_ms, 25_000);

    app.dispatch(Action::SeekBackward);
    assert_eq!(app.state.playback.progress_ms, 20_000);
}

#[tokio::test]
async fn liked_songs_claims_context_when_reentered_from_artist() {
    let mut app = App::new_for_test().await;
    if let Some(spotify) = Arc::get_mut(&mut app.spotify) {
        spotify
            .authenticated
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
    app.spotify_enabled = true;
    app.state.spotify_enabled = true;
    app.state.active_playlist_id = Some("artist:abc".to_string());
    app.state.active_playlist_uri = Some("spotify:artist:abc".to_string());

    app.handle_library_item(0);

    assert_eq!(
        app.state.active_playlist_id.as_deref(),
        Some("liked_songs"),
        "liked songs must claim active_playlist_id eagerly or streamed events are dropped as stale"
    );
    assert_eq!(
        app.state.active_playlist_uri.as_deref(),
        Some("liked_songs")
    );
}

#[tokio::test]
async fn spotify_search_submit_clears_stale_playlist_context() {
    let mut app = App::new_for_test().await;
    if let Some(spotify) = Arc::get_mut(&mut app.spotify) {
        spotify
            .authenticated
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
    app.spotify_enabled = true;
    app.state.spotify_enabled = true;
    app.state.active_playlist_id = Some("playlist_xyz".to_string());
    app.state.active_playlist_uri = Some("spotify:playlist:xyz".to_string());

    app.state.start_search();
    for c in "metallica".chars() {
        app.state.search_push(c);
    }
    app.handle_search_key(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    )
    .expect("search submit");

    assert!(
        app.state.active_playlist_id.is_none(),
        "search must clear stale playlist context or SearchInitial is dropped by the stale-id guard"
    );
    assert!(app.state.active_playlist_uri.is_none());
}

// ---------------------------------------------------------------------------
// Podcasts / shows
// ---------------------------------------------------------------------------

fn show_summary(id: &str, name: &str) -> crate::spotify::ShowSummary {
    crate::spotify::ShowSummary {
        id: id.into(),
        name: name.into(),
        publisher: "Pub".into(),
        total_episodes: 3,
    }
}

fn episode_track(id: &str, name: &str) -> TrackSummary {
    TrackSummary {
        uri: format!("spotify:episode:{id}"),
        name: name.into(),
        artist: "Show".into(),
        album: String::new(),
        duration_ms: 1_800_000,
        cover_path: None,
        thumb_url: None,
        added_at: None,
    }
}

#[tokio::test]
async fn library_item_podcasts_streams_saved_shows() {
    let mut app = App::new_for_test().await;
    if let Some(spotify) = Arc::get_mut(&mut app.spotify) {
        spotify
            .authenticated
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
    app.spotify_enabled = true;
    app.state.spotify_enabled = true;

    app.handle_library_item(3);

    assert!(
        app.fetcher.stream_rx.is_some(),
        "podcasts library item must spawn a saved-shows stream"
    );
    assert!(app.state.loading);
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("Loading saved shows…")
    );
    assert!(app.state.active_playlist_id.is_none());
}

#[tokio::test]
async fn shows_stream_events_populate_show_list() {
    let mut app = App::new_for_test().await;
    app.state.loading = true;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    app.fetcher.stream_rx = Some(rx);

    tx.send(crate::app::fetcher::StreamEvent::ShowsInitial {
        shows: vec![show_summary("s1", "Pod One")],
        total: 2,
    })
    .unwrap();
    tx.send(crate::app::fetcher::StreamEvent::ShowsBatch {
        shows: vec![show_summary("s2", "Pod Two")],
        total: 2,
    })
    .unwrap();

    app.fetcher.poll_pending_fetch(&mut app.state, &app.spotify);

    assert_eq!(app.state.shows.len(), 2);
    assert_eq!(app.state.shows_total, 2);
    assert_eq!(app.state.shows_offset, 2);
    assert_eq!(app.state.active_content, crate::ui::ActiveContent::Shows);
    assert!(!app.state.loading);
    assert_eq!(app.state.show_list.selected(), Some(0));
}

#[tokio::test]
async fn show_tracks_initial_populates_episodes() {
    let mut app = App::new_for_test().await;
    app.state.active_playlist_id = Some("show:s1".to_string());
    app.state.loading = true;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    app.fetcher.stream_rx = Some(rx);

    tx.send(crate::app::fetcher::StreamEvent::ShowTracksInitial {
        show_id: "s1".into(),
        tracks: vec![episode_track("e1", "Episode 1")],
        total: 1,
    })
    .unwrap();

    app.fetcher.poll_pending_fetch(&mut app.state, &app.spotify);

    assert_eq!(app.state.tracks.len(), 1);
    assert_eq!(app.state.tracks[0].uri, "spotify:episode:e1");
    assert_eq!(app.state.active_playlist_id.as_deref(), Some("show:s1"));
    assert_eq!(app.state.active_playlist_uri.as_deref(), Some("show:s1"));
    assert_eq!(app.state.active_content, crate::ui::ActiveContent::Tracks);
    assert!(!app.state.loading);
}

#[tokio::test]
async fn show_tracks_initial_dropped_for_stale_context() {
    let mut app = App::new_for_test().await;
    app.state.active_playlist_id = Some("show:other".to_string());
    app.state.loading = true;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    app.fetcher.stream_rx = Some(rx);

    tx.send(crate::app::fetcher::StreamEvent::ShowTracksInitial {
        show_id: "s1".into(),
        tracks: vec![episode_track("e1", "Episode 1")],
        total: 1,
    })
    .unwrap();

    app.fetcher.poll_pending_fetch(&mut app.state, &app.spotify);

    assert!(app.state.tracks.is_empty());
    assert_eq!(app.state.active_playlist_id.as_deref(), Some("show:other"));
}

#[tokio::test]
async fn enter_on_episode_track_queues_all_tracks() {
    let mut app = App::new_for_test().await;
    let mock = Box::new(MockPlayer::new(Arc::default(), Arc::default()));
    app.player_mgr.player = Some(mock);
    app.state.focus = Focus::Tracks;
    app.state.active_content = crate::ui::ActiveContent::Tracks;
    app.state.tracks = vec![
        TrackSummary {
            uri: "spotify:track:t1".into(),
            name: "Song".into(),
            artist: "A".into(),
            album: String::new(),
            duration_ms: 200_000,
            cover_path: None,
            thumb_url: None,
            added_at: None,
        },
        episode_track("e1", "Episode 1"),
        episode_track("e2", "Episode 2"),
    ];
    app.state.sorted_track_indices = vec![0, 1, 2];
    app.state.track_list.select(Some(1));

    app.dispatch(Action::Enter);

    let player = app.player_mgr.player.as_ref().unwrap();
    let (queue, idx) = player.snapshot_queue();
    assert_eq!(queue.len(), 3);
    assert_eq!(queue[1], "spotify:episode:e1");
    assert_eq!(idx, Some(1));
    assert_eq!(app.state.playback.title, "Episode 1");
    assert_eq!(app.state.playback.artist, "Show");
}

// ---------------------------------------------------------------------------
// Saved episodes (Your Episodes) + podcast search panel
// ---------------------------------------------------------------------------

#[tokio::test]
async fn library_item_your_episodes_streams_saved_episodes() {
    let mut app = App::new_for_test().await;
    if let Some(spotify) = Arc::get_mut(&mut app.spotify) {
        spotify
            .authenticated
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
    app.spotify_enabled = true;
    app.state.spotify_enabled = true;

    app.handle_library_item(4);

    assert!(
        app.fetcher.stream_rx.is_some(),
        "your episodes library item must spawn a saved-episodes stream"
    );
    assert!(app.state.loading);
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("Loading saved episodes…")
    );
    assert_eq!(
        app.state.active_playlist_id.as_deref(),
        Some("saved_episodes")
    );
}

#[tokio::test]
async fn episodes_stream_events_populate_tracks() {
    let mut app = App::new_for_test().await;
    app.state.active_playlist_id = Some("saved_episodes".to_string());
    app.state.loading = true;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    app.fetcher.stream_rx = Some(rx);

    tx.send(crate::app::fetcher::StreamEvent::EpisodesInitial {
        tracks: vec![episode_track("e1", "Episode 1")],
        total: 2,
    })
    .unwrap();
    tx.send(crate::app::fetcher::StreamEvent::EpisodesBatch {
        tracks: vec![
            episode_track("e1", "Episode 1"),
            episode_track("e2", "Episode 2"),
        ],
        total: 2,
    })
    .unwrap();

    app.fetcher.poll_pending_fetch(&mut app.state, &app.spotify);

    assert_eq!(app.state.tracks.len(), 2, "batch must dedupe e1");
    assert_eq!(app.state.tracks[1].uri, "spotify:episode:e2");
    assert_eq!(
        app.state.active_playlist_id.as_deref(),
        Some("saved_episodes")
    );
    assert_eq!(app.state.active_content, crate::ui::ActiveContent::Tracks);
    assert!(!app.state.loading);
}

#[tokio::test]
async fn episodes_initial_dropped_for_stale_context() {
    let mut app = App::new_for_test().await;
    app.state.active_playlist_id = Some("show:s1".to_string());
    app.state.loading = true;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    app.fetcher.stream_rx = Some(rx);

    tx.send(crate::app::fetcher::StreamEvent::EpisodesInitial {
        tracks: vec![episode_track("e1", "Episode 1")],
        total: 1,
    })
    .unwrap();

    app.fetcher.poll_pending_fetch(&mut app.state, &app.spotify);

    assert!(app.state.tracks.is_empty());
    assert_eq!(app.state.active_playlist_id.as_deref(), Some("show:s1"));
}

#[tokio::test]
async fn search_results_selected_podcast_splits_shows_and_episodes() {
    use crate::ui::{PodcastSelection, SearchPanel, SearchResults};

    let results = crate::spotify::FullSearchResults {
        shows: vec![show_summary("s1", "Pod One"), show_summary("s2", "Pod Two")],
        episodes: vec![episode_track("e1", "Episode 1")],
        shows_total: 2,
        episodes_total: 1,
        ..crate::spotify::FullSearchResults::empty()
    };
    let mut sr = SearchResults::new("q".to_string(), results);
    sr.panel = SearchPanel::Podcasts;

    assert_eq!(sr.current_len(), 3);

    sr.podcast_list.select(Some(0));
    match sr.selected_podcast() {
        Some(PodcastSelection::Show(s)) => assert_eq!(s.id, "s1"),
        _ => panic!("index 0 must select a show"),
    }

    sr.podcast_list.select(Some(2));
    match sr.selected_podcast() {
        Some(PodcastSelection::Episode(t)) => assert_eq!(t.uri, "spotify:episode:e1"),
        _ => panic!("index 2 must select an episode"),
    }
}

#[tokio::test]
async fn search_panel_cycle_includes_podcasts() {
    use crate::ui::SearchPanel;

    assert_eq!(SearchPanel::Playlists.next(), SearchPanel::Podcasts);
    assert_eq!(SearchPanel::Podcasts.next(), SearchPanel::Tracks);
    assert_eq!(SearchPanel::Tracks.prev(), SearchPanel::Podcasts);
    assert_eq!(SearchPanel::Podcasts.prev(), SearchPanel::Playlists);
}

#[tokio::test]
async fn search_more_show_episode_merges_and_dedupes() {
    use crate::ui::{SearchPanel, SearchResults};

    let mut app = App::new_for_test().await;
    let initial = crate::spotify::FullSearchResults {
        shows: vec![show_summary("s1", "Pod One")],
        episodes: vec![episode_track("e1", "Episode 1")],
        shows_total: 3,
        episodes_total: 2,
        ..crate::spotify::FullSearchResults::empty()
    };
    let mut sr = SearchResults::new("q".to_string(), initial);
    sr.panel = SearchPanel::Podcasts;
    app.state.search_results = Some(sr);

    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    app.fetcher.stream_rx = Some(rx);

    let page = crate::spotify::FullSearchResults {
        shows: vec![show_summary("s1", "Pod One"), show_summary("s2", "Pod Two")],
        episodes: vec![episode_track("e2", "Episode 2")],
        shows_total: 3,
        episodes_total: 2,
        ..crate::spotify::FullSearchResults::empty()
    };
    tx.send(crate::app::fetcher::StreamEvent::SearchMore {
        stype: "show,episode".to_string(),
        results: Box::new(page),
    })
    .unwrap();

    app.fetcher.poll_pending_fetch(&mut app.state, &app.spotify);

    let sr = app.state.search_results.as_ref().unwrap();
    assert_eq!(sr.shows.len(), 2, "s1 duplicate must be dropped");
    assert_eq!(sr.shows[1].id, "s2");
    assert_eq!(sr.episodes.len(), 2);
    assert_eq!(sr.episodes[1].uri, "spotify:episode:e2");
    assert_eq!(sr.shows_total, 3);
    assert_eq!(sr.episodes_total, 2);
    assert_eq!(sr.podcasts_api_offset, 3);
}

#[tokio::test]
async fn search_more_empty_page_marks_podcasts_done() {
    use crate::ui::{SearchPanel, SearchResults};

    let mut app = App::new_for_test().await;
    let initial = crate::spotify::FullSearchResults {
        shows: vec![show_summary("s1", "Pod One"), show_summary("s2", "Pod Two")],
        episodes: vec![episode_track("e1", "Episode 1")],
        shows_total: 2,
        episodes_total: 1,
        ..crate::spotify::FullSearchResults::empty()
    };
    let mut sr = SearchResults::new("q".to_string(), initial);
    sr.panel = SearchPanel::Podcasts;
    app.state.search_results = Some(sr);

    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    app.fetcher.stream_rx = Some(rx);

    let empty_page = crate::spotify::FullSearchResults {
        shows_total: 2,
        episodes_total: 1,
        ..crate::spotify::FullSearchResults::empty()
    };
    tx.send(crate::app::fetcher::StreamEvent::SearchMore {
        stype: "show,episode".to_string(),
        results: Box::new(empty_page),
    })
    .unwrap();

    app.fetcher.poll_pending_fetch(&mut app.state, &app.spotify);

    let sr = app.state.search_results.as_ref().unwrap();
    assert_eq!(
        sr.podcasts_api_offset,
        sr.shows_total + sr.episodes_total,
        "empty page must snap the shared offset to the combined total"
    );
}

#[tokio::test]
async fn maybe_load_more_podcasts_does_not_fetch_when_all_loaded() {
    use crate::ui::{SearchPanel, SearchResults};

    let mut app = App::new_for_test().await;
    let initial = crate::spotify::FullSearchResults {
        shows: vec![show_summary("s1", "Pod One"), show_summary("s2", "Pod Two")],
        episodes: vec![episode_track("e1", "Episode 1")],
        shows_total: 2,
        episodes_total: 1,
        ..crate::spotify::FullSearchResults::empty()
    };
    let mut sr = SearchResults::new("q".to_string(), initial);
    sr.panel = SearchPanel::Podcasts;
    sr.podcast_list.select(Some(2));
    app.state.search_results = Some(sr);
    app.state.focus = Focus::Search;

    app.maybe_load_more();

    assert!(
        app.fetcher.stream_rx.is_none(),
        "all podcast items loaded: must not fire another search_more"
    );
}

#[tokio::test]
async fn maybe_load_more_podcasts_fetches_when_items_remain() {
    use crate::ui::{SearchPanel, SearchResults};

    let mut app = App::new_for_test().await;
    if let Some(spotify) = Arc::get_mut(&mut app.spotify) {
        spotify
            .authenticated
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
    app.spotify_enabled = true;
    app.state.spotify_enabled = true;
    let initial = crate::spotify::FullSearchResults {
        shows: vec![show_summary("s1", "Pod One")],
        episodes: vec![episode_track("e1", "Episode 1")],
        shows_total: 10,
        episodes_total: 5,
        ..crate::spotify::FullSearchResults::empty()
    };
    let mut sr = SearchResults::new("q".to_string(), initial);
    sr.panel = SearchPanel::Podcasts;
    sr.podcast_list.select(Some(1));
    app.state.search_results = Some(sr);
    app.state.focus = Focus::Search;

    app.maybe_load_more();

    assert!(
        app.fetcher.stream_rx.is_some(),
        "items remaining below total: scroll must trigger pagination"
    );
    app.fetcher.stream_rx = None;
}

// ---------------------------------------------------------------------------
// Playlist items containing episodes
// ---------------------------------------------------------------------------

#[tokio::test]
async fn playlist_item_parser_keeps_episodes() {
    let episode_wrapper = serde_json::json!({
        "added_at": "2024-05-01T00:00:00Z",
        "item": {
            "type": "episode",
            "name": "Ep 42",
            "uri": "spotify:episode:ep42",
            "duration_ms": 1_800_000,
            "show": { "name": "Cool Podcast" }
        }
    });
    let track = crate::spotify::playlist_item_to_track(&episode_wrapper)
        .expect("episode must parse into a track row");
    assert_eq!(track.uri, "spotify:episode:ep42");
    assert_eq!(track.name, "Ep 42");
    assert_eq!(track.artist, "Cool Podcast");
    assert_eq!(track.album, "Cool Podcast");
    assert_eq!(track.added_at.as_deref(), Some("2024-05-01T00:00:00Z"));

    let track_wrapper = serde_json::json!({
        "added_at": "2024-05-01T00:00:00Z",
        "item": {
            "type": "track",
            "name": "Song",
            "uri": "spotify:track:t1",
            "duration_ms": 200_000,
            "artists": [{ "name": "A" }, { "name": "B" }],
            "album": { "name": "Album" }
        }
    });
    let track = crate::spotify::playlist_item_to_track(&track_wrapper)
        .expect("regular track must still parse");
    assert_eq!(track.uri, "spotify:track:t1");
    assert_eq!(track.artist, "A, B");
    assert_eq!(track.album, "Album");

    let null_wrapper = serde_json::json!({ "added_at": null, "item": null, "track": null });
    assert!(crate::spotify::playlist_item_to_track(&null_wrapper).is_none());

    let legacy_wrapper = serde_json::json!({
        "track": {
            "type": "track",
            "name": "Legacy",
            "uri": "spotify:track:legacy",
            "duration_ms": 1
        }
    });
    let track = crate::spotify::playlist_item_to_track(&legacy_wrapper)
        .expect("legacy track field must still parse");
    assert_eq!(track.name, "Legacy");
}

#[tokio::test]
async fn on_track_started_skips_lyrics_fetch_for_episodes() {
    let mut app = App::new_for_test().await;
    app.enable_lyrics = true;
    app.current_track_uri = "spotify:episode:ep1".to_string();
    app.state.playback.title = "Episode 1".to_string();
    app.state.playback.artist = "Podcast".to_string();

    app.on_track_started();

    assert!(!app.state.playback.lyrics_loading);
    assert!(app.fetcher.lyrics.is_none());
}

#[tokio::test]
async fn resource_regression_remote_play_error_translates_no_active_device() {
    let mut app = App::new_for_test().await;
    let e = anyhow::anyhow!("API error: 404 no_active_device");
    assert!(!app.report_remote_play_error(&e, None));
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some(
            "No active Spotify device — streaming player unavailable or start Spotify on a device"
        )
    );
}

#[tokio::test]
async fn resource_regression_remote_play_error_flags_401_for_reconnect() {
    let mut app = App::new_for_test().await;
    let e = anyhow::anyhow!("SPOTIFY_UNAUTHORIZED");
    assert!(app.report_remote_play_error(&e, None));
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("Authorization expired, reconnecting...")
    );
}

#[tokio::test]
async fn resource_regression_remote_play_error_shows_generic_message() {
    let mut app = App::new_for_test().await;
    let e = anyhow::anyhow!("some other failure");
    assert!(!app.report_remote_play_error(&e, None));
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("Error: some other failure")
    );
}

#[tokio::test]
async fn resource_regression_remote_play_error_preserves_player_creation_failure() {
    let mut app = App::new_for_test().await;
    let player_error = "Failed to create Spotify player: session connect failed";
    app.state.status_msg = Some(crate::ui::StatusMsg::error(player_error.to_string()));
    let e = anyhow::anyhow!("API error: 404 no_active_device");

    assert!(!app.report_remote_play_error(&e, Some(player_error)));
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some(
            "Failed to create Spotify player: session connect failed; Spotify Connect has no active device"
        )
    );
}

#[test]
fn resource_regression_local_scan_guard_prevents_overlapping_scans() {
    let fetcher = crate::app::fetcher::FetchCoordinator::new();
    let first = fetcher.try_start_local_scan();

    assert!(first.is_some());
    assert!(fetcher.try_start_local_scan().is_none());
    drop(first);
    assert!(fetcher.try_start_local_scan().is_some());
}

#[test]
fn resource_regression_cancel_all_pending_drops_local_scan_receiver() {
    let mut fetcher = crate::app::fetcher::FetchCoordinator::new();
    let mut state = crate::ui::UiState::new();
    let guard = fetcher.try_start_local_scan().expect("first scan starts");
    let (tx, rx) = tokio::sync::oneshot::channel();
    fetcher.local_scan_rx = Some(rx);

    fetcher.cancel_all_pending(&mut state);

    assert!(guard.is_cancelled());
    assert!(fetcher.local_scan_rx.is_none());
    assert!(tx.send(Vec::new()).is_err());
}

// ---------------------------------------------------------------------------
// Command palette, help overlay and OSD
// ---------------------------------------------------------------------------

#[tokio::test]
async fn command_prompt_opens_palette_with_hints() {
    let mut app = App::new_for_test().await;
    assert!(!app.state.command_mode);

    app.dispatch(Action::CommandPrompt);

    assert!(app.state.command_mode);
    assert_eq!(app.state.palette_selected, 0);
    assert_eq!(
        app.state.palette_hints.len(),
        crate::ui::palette::entries().len()
    );
}

#[tokio::test]
async fn palette_enter_executes_selected_action() {
    let mut app = App::new_for_test().await;
    let mut mock = Box::new(MockPlayer::new(Arc::default(), Arc::default()));
    mock.shuffle = false;
    app.player_mgr.player = Some(mock);
    app.state.playback.shuffle = false;
    app.dispatch(Action::CommandPrompt);

    for c in "shuffle".chars() {
        app.handle_command_mode_key(
            crossterm::event::KeyCode::Char(c),
            crossterm::event::KeyModifiers::NONE,
        );
    }
    app.handle_command_mode_key(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    );

    assert!(!app.state.command_mode);
    assert!(app.state.command_buffer.is_empty());
    assert!(app.state.playback.shuffle);
}

#[tokio::test]
async fn palette_prefix_entry_prefills_buffer() {
    let mut app = App::new_for_test().await;
    app.dispatch(Action::CommandPrompt);

    for c in "create playlist".chars() {
        app.handle_command_mode_key(
            crossterm::event::KeyCode::Char(c),
            crossterm::event::KeyModifiers::NONE,
        );
    }
    app.handle_command_mode_key(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    );

    assert!(app.state.command_mode);
    assert_eq!(app.state.command_buffer, "newplaylist ");
}

#[tokio::test]
async fn palette_escape_cancels() {
    let mut app = App::new_for_test().await;
    app.dispatch(Action::CommandPrompt);
    app.handle_command_mode_key(
        crossterm::event::KeyCode::Esc,
        crossterm::event::KeyModifiers::NONE,
    );

    assert!(!app.state.command_mode);
    assert!(app.state.command_buffer.is_empty());
}

#[tokio::test]
async fn help_action_toggles_overlay() {
    let mut app = App::new_for_test().await;
    assert!(!app.state.help_open);

    app.dispatch(Action::Help);
    assert!(app.state.help_open);
    assert!(!app.state.help_lines.is_empty());

    app.dispatch(Action::Help);
    assert!(!app.state.help_open);
}

#[tokio::test]
async fn volume_up_sets_osd() {
    let mut app = App::new_for_test().await;
    let mock = MockPlayer::new(
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    app.player_mgr.player = Some(Box::new(mock));

    app.dispatch(Action::VolumeUp);

    let osd = app.state.osd.as_ref().expect("osd should be set");
    assert!(osd.text.starts_with("Volume"));
    assert!(!osd.is_expired());
}

// ---------------------------------------------------------------------------
// Jump to artist/album menu
// ---------------------------------------------------------------------------

fn jump_track(uri: &str, name: &str) -> TrackSummary {
    TrackSummary {
        name: name.to_string(),
        artist: "Artist".to_string(),
        album: "Album".to_string(),
        duration_ms: 1000,
        uri: uri.to_string(),
        cover_path: None,
        thumb_url: None,
        added_at: None,
    }
}

#[tokio::test]
async fn jump_menu_does_not_open_without_any_track() {
    let mut app = App::new_for_test().await;
    app.dispatch(Action::JumpToArtistAlbum);
    assert!(app.state.jump_menu.is_none());
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("No track to jump from")
    );
}

#[tokio::test]
async fn jump_menu_falls_back_to_playing_track() {
    let mut app = App::new_for_test().await;
    app.current_track_uri = "spotify:track:playing1".to_string();
    app.state.playback.title = "Playing Song".to_string();

    app.dispatch(Action::JumpToArtistAlbum);
    let menu = app.state.jump_menu.as_ref().expect("menu should open");
    assert_eq!(menu.track_uri, "spotify:track:playing1");
    assert_eq!(menu.track_name, "Playing Song");
    assert!(!menu.album_selected);
}

#[tokio::test]
async fn jump_menu_prefers_selected_track_over_playing() {
    let mut app = App::new_for_test().await;
    app.state.active_content = crate::ui::ActiveContent::Tracks;
    app.state.tracks = vec![
        jump_track("spotify:track:sel1", "Selected Song"),
        jump_track("spotify:track:sel2", "Other Song"),
    ];
    app.state.track_list.select(Some(1));
    app.current_track_uri = "spotify:track:playing1".to_string();
    app.state.playback.title = "Playing Song".to_string();

    app.dispatch(Action::JumpToArtistAlbum);
    let menu = app.state.jump_menu.as_ref().expect("menu should open");
    assert_eq!(menu.track_uri, "spotify:track:sel2");
    assert_eq!(menu.track_name, "Other Song");
}

#[tokio::test]
async fn jump_menu_rejects_local_files() {
    let mut app = App::new_for_test().await;
    app.state.active_content = crate::ui::ActiveContent::Tracks;
    app.state.tracks = vec![jump_track("file:///music/x.mp3", "Local Song")];
    app.state.track_list.select(Some(0));

    app.dispatch(Action::JumpToArtistAlbum);
    assert!(app.state.jump_menu.is_none());
    assert_eq!(
        app.state.status_msg.as_ref().map(|m| m.text.as_str()),
        Some("Jump is only available for Spotify tracks")
    );
}

#[tokio::test]
async fn jump_menu_key_toggles_and_closes() {
    use crossterm::event::{KeyCode, KeyModifiers};

    let mut app = App::new_for_test().await;
    app.current_track_uri = "spotify:track:playing1".to_string();
    app.state.playback.title = "Playing Song".to_string();
    app.dispatch(Action::JumpToArtistAlbum);
    assert!(app.state.jump_menu.is_some());

    app.handle_key(KeyCode::Char('j'), KeyModifiers::NONE)
        .unwrap();
    assert!(app.state.jump_menu.as_ref().unwrap().album_selected);

    app.handle_key(KeyCode::Char('k'), KeyModifiers::NONE)
        .unwrap();
    assert!(!app.state.jump_menu.as_ref().unwrap().album_selected);

    app.handle_key(KeyCode::Esc, KeyModifiers::NONE).unwrap();
    assert!(app.state.jump_menu.is_none());
}

#[tokio::test]
async fn backspace_reopens_jump_menu_in_jump_result_context() {
    use crossterm::event::{KeyCode, KeyModifiers};

    let mut app = App::new_for_test().await;
    app.current_track_uri = "spotify:track:playing1".to_string();
    app.state.playback.title = "Playing Song".to_string();
    app.dispatch(Action::JumpToArtistAlbum);
    assert!(app.state.jump_menu.is_some());

    // simulate what execute_jump + async chain leave behind
    let menu = app.state.jump_menu.take().unwrap();
    app.state.last_jump = Some(menu);
    app.state.jump_result_context = Some("artist:abc".to_string());
    app.state.active_playlist_uri = Some("artist:abc".to_string());

    app.handle_key(KeyCode::Backspace, KeyModifiers::NONE)
        .unwrap();
    let menu = app.state.jump_menu.as_ref().expect("menu should reopen");
    assert_eq!(menu.track_uri, "spotify:track:playing1");
}

#[tokio::test]
async fn backspace_does_not_reopen_outside_jump_context() {
    use crossterm::event::{KeyCode, KeyModifiers};

    let mut app = App::new_for_test().await;
    app.state.last_jump = Some(crate::ui::JumpMenu::new("spotify:track:x", "X"));
    app.state.jump_result_context = Some("artist:abc".to_string());
    app.state.active_playlist_uri = Some("artist:other".to_string());

    app.handle_key(KeyCode::Backspace, KeyModifiers::NONE)
        .unwrap();
    assert!(app.state.jump_menu.is_none());
}

#[tokio::test]
async fn backspace_without_last_jump_is_noop() {
    use crossterm::event::{KeyCode, KeyModifiers};

    let mut app = App::new_for_test().await;
    app.handle_key(KeyCode::Backspace, KeyModifiers::NONE)
        .unwrap();
    assert!(app.state.jump_menu.is_none());
}

#[tokio::test]
async fn ab_loop_set_tick_and_clear() {
    let mut app = App::new_for_test().await;
    app.player_mgr.player = Some(Box::new(MockPlayer::new(Arc::default(), Arc::default())));
    app.state.playback.is_playing = true;
    app.state.playback.duration_ms = 60_000;
    app.state.playback.progress_ms = 10_000;

    app.ab_loop_set_a();
    assert_eq!(app.state.playback.loop_a_ms, Some(10_000));

    app.state.playback.progress_ms = 5_000;
    app.ab_loop_set_b();
    assert_eq!(app.state.playback.loop_b_ms, None);

    app.state.playback.progress_ms = 20_000;
    app.ab_loop_set_b();
    assert_eq!(app.state.playback.loop_b_ms, Some(20_000));

    app.state.playback.progress_ms = 20_500;
    app.tick_ab_loop();
    assert_eq!(app.state.playback.progress_ms, 10_000);
    assert_eq!(app.seek_rx.try_recv().ok(), Some(10_000));

    app.ab_loop_clear();
    assert_eq!(app.state.playback.loop_a_ms, None);
    assert_eq!(app.state.playback.loop_b_ms, None);
}

#[tokio::test]
async fn speed_rejected_for_non_local_player() {
    let mut app = App::new_for_test().await;
    app.player_mgr.player = Some(Box::new(MockPlayer::new(Arc::default(), Arc::default())));
    app.set_playback_speed(1.5);
    assert!((app.state.playback.speed - 1.0).abs() < f32::EPSILON);
    assert!(
        app.state
            .status_msg
            .as_ref()
            .is_some_and(|m| m.text.contains("local audio"))
    );
}

#[tokio::test]
async fn queue_move_and_clear_active_and_pending() {
    let make = |uri: &str, name: &str| QueuedTrack {
        uri: uri.into(),
        name: name.into(),
        artist: "A".into(),
        album: String::new(),
        duration_ms: 1000,
        cover_path: None,
    };
    let mut app = App::new_for_test().await;
    app.player_mgr.player = Some(Box::new(MockPlayer::with_queue(vec![
        make("spotify:track:1", "One"),
        make("spotify:track:2", "Two"),
    ])));
    app.player_mgr.pending_queue = vec![
        make("file:///tmp/a.wav", "Local A"),
        make("file:///tmp/b.wav", "Local B"),
    ];
    app.sync_queue_display();
    app.state.focus = Focus::Queue;

    app.state.queue_list.select(Some(1));
    app.queue_move(-1);
    assert_eq!(app.state.queue_list.selected(), Some(0));
    assert_eq!(
        app.player_mgr.player.as_ref().unwrap().user_queue()[0].uri,
        "spotify:track:2"
    );

    app.state.queue_list.select(Some(2));
    app.queue_move(1);
    assert_eq!(app.state.queue_list.selected(), Some(3));
    assert_eq!(app.player_mgr.pending_queue[1].uri, "file:///tmp/a.wav");

    app.queue_clear();
    assert!(app.player_mgr.pending_queue.is_empty());
    assert!(
        app.player_mgr
            .player
            .as_ref()
            .unwrap()
            .user_queue()
            .is_empty()
    );
    assert!(app.state.queue_items.is_empty());
}

#[tokio::test]
async fn ipc_handle_command_status_json_and_controls() {
    let mut app = App::new_for_test().await;
    app.player_mgr.player = Some(Box::new(MockPlayer::new(Arc::default(), Arc::default())));
    app.state.playback.title = "Song".into();
    app.state.playback.artist = "Artist".into();
    app.state.playback.duration_ms = 60_000;
    app.state.playback.progress_ms = 12_000;
    app.state.playback.is_playing = true;

    assert_eq!(
        crate::app::ipc_server::handle_command(&mut app, "ping"),
        "pong"
    );
    let raw = crate::app::ipc_server::handle_command(&mut app, "now-playing --json");
    let json: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(json["title"], "Song");
    assert_eq!(json["is_playing"], true);
    assert_eq!(json["progress_ms"], 12_000);

    assert!(crate::app::ipc_server::handle_command(&mut app, "loop-a").contains("Loop A"));
    app.state.playback.progress_ms = 24_000;
    assert!(crate::app::ipc_server::handle_command(&mut app, "loop-b").contains("Loop A-B"));
    assert_eq!(app.state.playback.loop_b_ms, Some(24_000));
    assert_eq!(
        crate::app::ipc_server::handle_command(&mut app, "loop-clear"),
        "loop cleared"
    );
    assert_eq!(
        crate::app::ipc_server::handle_command(&mut app, "seek +5000"),
        "seek: 29000ms"
    );
    assert_eq!(
        crate::app::ipc_server::handle_command(&mut app, "volume 75"),
        "volume: 75"
    );
    assert_eq!(app.state.playback.volume, 75);
    assert!(
        crate::app::ipc_server::handle_command(&mut app, "playlists")
            .contains("only available in daemon mode")
    );
    assert!(
        crate::app::ipc_server::handle_command(&mut app, "play spotify:playlist:abc")
            .contains("only available in daemon mode")
    );
}

#[tokio::test]
async fn queue_clear_action_requires_confirmation() {
    let mut app = App::new_for_test().await;
    app.player_mgr.pending_queue.push(QueuedTrack {
        uri: "file:///tmp/a.wav".into(),
        name: "Local A".into(),
        artist: "A".into(),
        album: String::new(),
        duration_ms: 1000,
        cover_path: None,
    });
    app.sync_queue_display();

    app.dispatch(Action::QueueClear);
    assert_eq!(app.player_mgr.pending_queue.len(), 1);
    assert_eq!(
        app.state.confirm.as_ref().map(|c| c.action),
        Some(crate::ui::ConfirmAction::ClearQueue)
    );
}

#[tokio::test]
async fn queue_move_outside_queue_focus_sets_status() {
    let mut app = App::new_for_test().await;
    app.state.focus = Focus::Tracks;
    app.queue_move(-1);
    assert!(
        app.state
            .status_msg
            .as_ref()
            .is_some_and(|m| m.text.contains("Queue panel"))
    );
}

#[test]
fn progress_bar_bounds_shrinks_with_badges() {
    let area = ratatui::layout::Rect::new(0, 0, 80, 1);
    let plain = crate::ui::PlaybackState {
        progress_ms: 10_000,
        duration_ms: 120_000,
        ..Default::default()
    };
    let with_badges = crate::ui::PlaybackState {
        shuffle: true,
        speed: 1.5,
        loop_a_ms: Some(1_000),
        loop_b_ms: Some(5_000),
        ..plain.clone()
    };
    let (_, _, plain_w) = crate::ui::render::progress_bar_bounds(&plain, area);
    let (_, _, badge_w) = crate::ui::render::progress_bar_bounds(&with_badges, area);
    assert!(badge_w < plain_w);
    assert_eq!(plain_w - badge_w, " Shuf 1.5x A-B".len());
}
