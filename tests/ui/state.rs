use super::*;

#[test]
fn new_sets_default_state() {
    let s = UiState::new();
    assert_eq!(s.focus, Focus::Library);
    assert!(!s.compact_mode);
    assert!(!s.compact_effective);
    assert!(!s.fullscreen_player);
    assert_eq!(s.library_list.selected(), Some(0));
    assert!(s.show_album_art);
    assert!(s.show_visualizer);
    assert!(!s.show_lyrics);
    assert!(!s.search_active);
    assert!(!s.quick_search_active);
}

#[test]
fn start_search_sets_active() {
    let mut s = UiState::new();
    s.start_search();
    assert!(s.search_active);
    assert!(s.search_query.is_empty());
}

#[test]
fn cancel_search_clears() {
    let mut s = UiState::new();
    s.start_search();
    s.search_query.push('x');
    s.cancel_search();
    assert!(!s.search_active);
    assert!(s.search_query.is_empty());
}

#[test]
fn search_push_pop() {
    let mut s = UiState::new();
    s.search_push('a');
    assert_eq!(s.search_query, "a");
    s.search_push('b');
    assert_eq!(s.search_query, "ab");
    s.search_pop();
    assert_eq!(s.search_query, "a");
}

#[test]
fn start_quick_search_sets_active() {
    let mut s = UiState::new();
    s.start_quick_search();
    assert!(s.quick_search_active);
}

#[test]
fn cancel_quick_search_clears() {
    let mut s = UiState::new();
    s.start_quick_search();
    s.quick_search_query.push('x');
    s.cancel_quick_search();
    assert!(!s.quick_search_active);
    assert!(s.quick_search_query.is_empty());
}

#[test]
fn nav_up_library_wraps() {
    let mut s = UiState::new();
    s.focus = Focus::Library;
    s.library_list.select(Some(0));
    s.nav_up();
    assert_eq!(s.library_list.selected(), Some(LIBRARY_ITEMS.len() - 1));
}

#[test]
fn nav_down_library_wraps() {
    let mut s = UiState::new();
    s.focus = Focus::Library;
    s.library_list.select(Some(LIBRARY_ITEMS.len() - 1));
    s.nav_down();
    assert_eq!(s.library_list.selected(), Some(0));
}

#[test]
fn nav_up_empty_playlist_noop() {
    let mut s = UiState::new();
    s.focus = Focus::Playlists;
    s.playlists.clear();
    s.nav_up();
}

#[test]
fn nav_first_selects_zero() {
    let mut s = UiState::new();
    s.focus = Focus::Library;
    s.library_list.select(Some(3));
    s.nav_first();
    assert_eq!(s.library_list.selected(), Some(0));
}

#[test]
fn nav_last_selects_last() {
    let mut s = UiState::new();
    s.focus = Focus::Library;
    s.nav_last();
    assert_eq!(s.library_list.selected(), Some(LIBRARY_ITEMS.len() - 1));
}

#[test]
fn nav_middle_selects_middle_item() {
    let mut s = UiState::new();
    s.focus = Focus::Library;
    s.nav_middle();
    assert_eq!(s.library_list.selected(), Some(LIBRARY_ITEMS.len() / 2));
}

#[test]
fn nav_middle_empty_list_is_noop() {
    let mut s = UiState::new();
    s.focus = Focus::Playlists;
    s.nav_middle();
    assert_eq!(s.playlist_list.selected(), None);
}

#[test]
fn switch_focus_cycles() {
    let mut s = UiState::new();
    s.focus = Focus::Library;
    s.switch_focus();
    assert_eq!(s.focus, Focus::Playlists);
    s.switch_focus();
    assert_eq!(s.focus, Focus::Tracks);
    s.switch_focus();
    assert_eq!(s.focus, Focus::Queue);
    s.switch_focus();
    assert_eq!(s.focus, Focus::Library);
}

#[test]
fn switch_focus_prev_reverses() {
    let mut s = UiState::new();
    s.focus = Focus::Library;
    s.switch_focus_prev();
    assert_eq!(s.focus, Focus::Queue);
    s.switch_focus_prev();
    assert_eq!(s.focus, Focus::Tracks);
    s.switch_focus_prev();
    assert_eq!(s.focus, Focus::Playlists);
    s.switch_focus_prev();
    assert_eq!(s.focus, Focus::Library);
}

#[test]
fn switch_focus_compact_follows_cycle() {
    let mut s = UiState::new();
    s.compact_effective = true;
    s.focus = Focus::Library;
    s.switch_focus();
    assert_eq!(s.focus, Focus::Playlists);
    s.focus = Focus::Queue;
    s.switch_focus();
    assert_eq!(s.focus, Focus::Library);
}

#[test]
fn sort_tracks_cycles() {
    use TrackSortBy::*;
    assert_eq!(Default.next(), Title);
    assert_eq!(Title.next(), Artist);
    assert_eq!(Artist.next(), Album);
    assert_eq!(Album.next(), Duration);
    assert_eq!(Duration.next(), DateAdded);
    assert_eq!(DateAdded.next(), Default);
}

#[test]
fn sort_tracks_labels() {
    use TrackSortBy::*;
    assert_eq!(Default.label(), "Default");
    assert_eq!(Title.label(), "Title");
    assert_eq!(Artist.label(), "Artist");
    assert_eq!(Album.label(), "Album");
    assert_eq!(Duration.label(), "Duration");
    assert_eq!(DateAdded.label(), "Date Added");
}

#[test]
fn search_panel_next_cycles() {
    use SearchPanel::*;
    assert_eq!(Tracks.next(), Artists);
    assert_eq!(Artists.next(), Albums);
    assert_eq!(Albums.next(), Playlists);
    assert_eq!(Playlists.next(), Podcasts);
    assert_eq!(Podcasts.next(), Tracks);
}

#[test]
fn active_content_default_is_none() {
    assert_eq!(ActiveContent::default(), ActiveContent::None);
}

#[test]
fn track_sort_cycles_default() {
    let mut s = UiState::new();
    let start = s.track_sort_by;
    s.sort_tracks();
    assert_ne!(s.track_sort_by, start);
    assert_eq!(s.track_sort_by, TrackSortBy::Title);
}

#[test]
fn apply_quick_filter_empty_tracks_populates_all() {
    let mut s = UiState::new();
    s.active_content = ActiveContent::Tracks;
    s.apply_quick_filter();
    assert!(s.sorted_track_indices.is_empty());
}

#[test]
fn nav_first_playlist_empty_noop() {
    let mut s = UiState::new();
    s.focus = Focus::Playlists;
    s.playlists.clear();
    s.nav_first();
}

#[test]
fn nav_last_playlist_empty_noop() {
    let mut s = UiState::new();
    s.focus = Focus::Playlists;
    s.playlists.clear();
    s.nav_last();
}

#[test]
fn selected_track_index_returns_none_initially() {
    let s = UiState::new();
    assert!(s.selected_track_index().is_none());
}

#[test]
fn selected_album_index_returns_none_initially() {
    let s = UiState::new();
    assert!(s.selected_album_index().is_none());
}

#[test]
fn selected_artist_index_returns_none_initially() {
    let s = UiState::new();
    assert!(s.selected_artist_index().is_none());
}

#[test]
fn selected_show_index_returns_none_initially() {
    let s = UiState::new();
    assert!(s.selected_show_index().is_none());
}

#[test]
fn switch_search_panel_no_panels() {
    let mut s = UiState::new();
    s.switch_search_panel();
}

#[test]
fn nav_with_compact_mode_selectable() {
    let mut s = UiState::new();
    s.compact_effective = true;
    s.focus = Focus::Tracks;
    s.active_content = ActiveContent::None;
    s.library_list.select(Some(1));
    s.nav_down();
    let selectable = s.compact_selectable_positions();
    if !selectable.is_empty() {
        assert!(s.library_list.selected().is_some());
    }
}

#[test]
fn cancel_search_also_clears_active() {
    let mut s = UiState::new();
    s.start_search();
    assert!(s.search_active);
    s.cancel_search();
    assert!(!s.search_active);
}

#[test]
fn rebuild_sort_indices_no_tracks() {
    let mut s = UiState::new();
    s.active_content = ActiveContent::Tracks;
    s.tracks = vec![];
    s.rebuild_sort_indices();
    assert!(s.track_list.selected().is_none());
}

fn make_track(name: &str, artist: &str, album: &str) -> crate::spotify::TrackSummary {
    crate::spotify::TrackSummary {
        name: name.to_string(),
        artist: artist.to_string(),
        album: album.to_string(),
        duration_ms: 1000,
        uri: format!("spotify:track:{name}"),
        cover_path: None,
        thumb_url: None,
        added_at: None,
    }
}

#[test]
fn quick_filter_fuzzy_subsequence() {
    let mut s = UiState::new();
    s.active_content = ActiveContent::Tracks;
    s.tracks = vec![
        make_track("Desperado", "Eagles", "Desperado"),
        make_track("Riptide", "Vance Joy", "Dream Your Life Away"),
    ];
    s.rebuild_sort_indices();
    s.quick_search_query = "dsp".to_string();
    s.apply_quick_filter();
    assert_eq!(s.sorted_track_indices, vec![0]);
    s.quick_search_query = "xyzq".to_string();
    s.apply_quick_filter();
    assert!(s.sorted_track_indices.is_empty());
}

#[test]
fn apply_quick_filter_records_last_filter() {
    let mut s = UiState::new();
    s.active_content = ActiveContent::Tracks;
    s.quick_search_query = "abc".to_string();
    s.apply_quick_filter();
    assert_eq!(s.last_filter, "abc");
    s.quick_search_query.clear();
    s.apply_quick_filter();
    assert_eq!(s.last_filter, "abc");
}

#[test]
fn push_search_history_dedups_and_caps() {
    let mut s = UiState::new();
    s.push_search_history("one");
    s.push_search_history("two");
    s.push_search_history("one");
    assert_eq!(s.search_history.len(), 2);
    assert_eq!(s.search_history.front().map(String::as_str), Some("one"));
    for i in 0..25 {
        s.push_search_history(&format!("q{i}"));
    }
    assert_eq!(s.search_history.len(), 20);
    assert_eq!(s.search_history.front().map(String::as_str), Some("q24"));
}

#[test]
fn history_nav_cycles_and_restores_stash() {
    let mut s = UiState::new();
    s.push_search_history("newer");
    s.push_search_history("older");
    s.search_query = "partial".to_string();
    s.history_nav(true);
    assert_eq!(s.search_query, "older");
    s.history_nav(true);
    assert_eq!(s.search_query, "newer");
    s.history_nav(true);
    assert_eq!(s.search_query, "newer");
    s.history_nav(false);
    assert_eq!(s.search_query, "older");
    s.history_nav(false);
    assert_eq!(s.search_query, "partial");
    assert!(s.history_idx.is_none());
}

#[test]
fn jump_filter_match_wraps_both_directions() {
    let mut s = UiState::new();
    s.active_content = ActiveContent::Tracks;
    s.tracks = vec![
        make_track("Match One", "A", "B"),
        make_track("Other", "C", "D"),
        make_track("Match Two", "E", "F"),
    ];
    s.rebuild_sort_indices();
    s.last_filter = "mtc".to_string();
    s.track_list.select(Some(0));
    assert!(s.jump_filter_match(true));
    assert_eq!(s.track_list.selected(), Some(2));
    assert!(s.jump_filter_match(true));
    assert_eq!(s.track_list.selected(), Some(0));
    assert!(s.jump_filter_match(false));
    assert_eq!(s.track_list.selected(), Some(2));
}

#[test]
fn jump_filter_match_no_query_or_empty_list() {
    let mut s = UiState::new();
    s.active_content = ActiveContent::Tracks;
    assert!(!s.jump_filter_match(true));
    s.last_filter = "x".to_string();
    assert!(!s.jump_filter_match(true));
}

#[test]
fn quick_filter_ranks_best_match_first() {
    let mut s = UiState::new();
    s.active_content = ActiveContent::Tracks;
    s.tracks = vec![
        make_track("Last Order Various Events", "C", "D"),
        make_track("Love Hurts", "A", "B"),
    ];
    s.rebuild_sort_indices();
    s.quick_search_query = "love".to_string();
    s.apply_quick_filter();
    assert_eq!(s.sorted_track_indices, vec![1, 0]);
}

#[test]
fn quick_filter_clear_restores_pre_filter_position() {
    let mut s = UiState::new();
    s.active_content = ActiveContent::Tracks;
    s.tracks = vec![
        make_track("Alpha", "A", "A"),
        make_track("Beta", "B", "B"),
        make_track("Desperado", "C", "C"),
        make_track("Gamma", "D", "D"),
    ];
    s.rebuild_sort_indices();
    s.track_list.select(Some(0));
    s.quick_search_query = "dsp".to_string();
    s.apply_quick_filter();
    assert_eq!(s.sorted_track_indices, vec![2]);
    assert_eq!(s.track_list.selected(), Some(0));
    s.quick_search_query.clear();
    s.apply_quick_filter();
    assert_eq!(s.sorted_track_indices.len(), 4);
    assert_eq!(s.track_list.selected(), Some(0));
}

#[test]
fn quick_filter_cancel_restores_pre_filter_position() {
    let mut s = UiState::new();
    s.active_content = ActiveContent::Tracks;
    s.tracks = vec![
        make_track("Alpha", "A", "A"),
        make_track("Beta", "B", "B"),
        make_track("Desperado", "C", "C"),
    ];
    s.rebuild_sort_indices();
    s.track_list.select(Some(0));
    s.quick_search_query = "dsp".to_string();
    s.apply_quick_filter();
    s.cancel_quick_search();
    assert_eq!(s.sorted_track_indices.len(), 3);
    assert_eq!(s.track_list.selected(), Some(0));
}

#[test]
fn quick_filter_keep_selection_stays_on_chosen_track() {
    let mut s = UiState::new();
    s.active_content = ActiveContent::Tracks;
    s.tracks = vec![
        make_track("Alpha", "A", "A"),
        make_track("Beta", "B", "B"),
        make_track("Desperado", "C", "C"),
    ];
    s.rebuild_sort_indices();
    s.track_list.select(Some(0));
    s.quick_search_query = "dsp".to_string();
    s.apply_quick_filter();
    s.clear_quick_filter_keep_selection();
    assert_eq!(s.sorted_track_indices.len(), 3);
    assert_eq!(s.track_list.selected(), Some(2));
}

#[test]
fn cancel_search_restores_pre_search_focus() {
    let mut s = UiState::new();
    s.focus = Focus::Queue;
    s.start_search();
    s.focus = Focus::Search;
    s.cancel_search();
    assert_eq!(s.focus, Focus::Queue);
    assert!(s.search_results.is_none());
    assert!(!s.search_active);
}
