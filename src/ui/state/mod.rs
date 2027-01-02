mod nav;
mod search;
mod session;
mod sort;

use ratatui::widgets::ListState;
use std::collections::HashMap;

use super::SearchResults;
use crate::utils::theme::UiWidget;

#[cfg(test)]
pub use crate::ui::LIBRARY_ITEMS;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Focus {
    Library,
    Playlists,
    Tracks,
    Search,
    Queue,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum SearchPanel {
    Tracks,
    Artists,
    Albums,
    Playlists,
    Podcasts,
}

impl SearchPanel {
    pub fn next(self) -> Self {
        match self {
            Self::Tracks => Self::Artists,
            Self::Artists => Self::Albums,
            Self::Albums => Self::Playlists,
            Self::Playlists => Self::Podcasts,
            Self::Podcasts => Self::Tracks,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Tracks => Self::Podcasts,
            Self::Artists => Self::Tracks,
            Self::Albums => Self::Artists,
            Self::Playlists => Self::Albums,
            Self::Podcasts => Self::Playlists,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum CompactItem {
    LibraryItem(usize),
    PlaylistItem(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StatusLevel {
    Info,
    Error,
    Action,
}

#[derive(Debug, Clone)]
pub struct StatusMsg {
    pub text: String,
    pub level: StatusLevel,
    pub created: std::time::Instant,
}

impl StatusMsg {
    pub fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            level: StatusLevel::Info,
            created: std::time::Instant::now(),
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            level: StatusLevel::Error,
            created: std::time::Instant::now(),
        }
    }

    pub fn action(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            level: StatusLevel::Action,
            created: std::time::Instant::now(),
        }
    }

    pub fn is_expired(&self) -> bool {
        let ttl = match self.level {
            StatusLevel::Info => std::time::Duration::from_secs(6),
            StatusLevel::Error => std::time::Duration::from_secs(15),
            StatusLevel::Action => std::time::Duration::from_secs(60),
        };
        self.created.elapsed() > ttl
    }
}

#[derive(Debug, Clone)]
pub struct Osd {
    pub text: String,
    pub detail: Option<String>,
    pub bar: Option<(u16, u16)>,
    pub created: std::time::Instant,
}

impl Osd {
    pub fn new(text: impl Into<String>, detail: Option<String>) -> Self {
        Self {
            text: text.into(),
            detail,
            bar: None,
            created: std::time::Instant::now(),
        }
    }

    pub fn with_bar(mut self, value: u16, max: u16) -> Self {
        self.bar = Some((value, max));
        self
    }

    pub fn is_expired(&self) -> bool {
        self.created.elapsed() > std::time::Duration::from_secs(2)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ConfirmAction {
    DeletePlaylist,
    ClearAllCache,
    DisconnectLastfm,
    RemoveFromPlaylist,
    ClearQueue,
}

#[derive(Debug, Clone)]
pub struct JumpMenu {
    pub track_uri: String,
    pub track_name: String,
    pub album_selected: bool,
}

impl JumpMenu {
    pub fn new(track_uri: impl Into<String>, track_name: impl Into<String>) -> Self {
        Self {
            track_uri: track_uri.into(),
            track_name: track_name.into(),
            album_selected: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConfirmDialog {
    pub title: String,
    pub action: ConfirmAction,
    pub yes_selected: bool,
    pub target_id: Option<String>,
    pub track_uri: Option<String>,
}

impl ConfirmDialog {
    pub fn new(title: impl Into<String>, action: ConfirmAction) -> Self {
        Self {
            title: title.into(),
            action,
            yes_selected: false,
            target_id: None,
            track_uri: None,
        }
    }

    pub fn with_target_id(mut self, id: impl Into<String>) -> Self {
        self.target_id = Some(id.into());
        self
    }

    pub fn with_track_uri(mut self, uri: impl Into<String>) -> Self {
        self.track_uri = Some(uri.into());
        self
    }
}

#[derive(Debug, Clone)]
pub struct AddToPlaylistEntry {
    pub uri: String,
    pub name: String,
    pub total_tracks: u32,
}

#[derive(Clone)]
pub struct NavEntry {
    pub active_content: ActiveContent,
    pub focus: Focus,
    pub active_playlist_uri: Option<String>,
    pub active_playlist_id: Option<String>,
    pub active_artist_name: Option<String>,
    pub search_results: Option<SearchResults>,
    pub tracks: Vec<crate::spotify::TrackSummary>,
    pub sorted_track_indices: Vec<usize>,
    pub track_sort_by: TrackSortBy,
    pub label: String,
}

#[derive(Debug, Default, PartialEq, Clone)]
pub enum ActiveContent {
    #[default]
    None,
    Tracks,
    Albums,
    Artists,
    Shows,
    LocalFiles,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrackSortBy {
    Default,
    Title,
    Artist,
    Album,
    Duration,
    DateAdded,
}

impl TrackSortBy {
    pub fn next(self) -> Self {
        match self {
            TrackSortBy::Default => TrackSortBy::Title,
            TrackSortBy::Title => TrackSortBy::Artist,
            TrackSortBy::Artist => TrackSortBy::Album,
            TrackSortBy::Album => TrackSortBy::Duration,
            TrackSortBy::Duration => TrackSortBy::DateAdded,
            TrackSortBy::DateAdded => TrackSortBy::Default,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TrackSortBy::Default => "Default",
            TrackSortBy::Title => "Title",
            TrackSortBy::Artist => "Artist",
            TrackSortBy::Album => "Album",
            TrackSortBy::Duration => "Duration",
            TrackSortBy::DateAdded => "Date Added",
        }
    }
}

pub struct UiState {
    pub focus: Focus,
    pub library_list: ListState,
    pub playlists: Vec<crate::spotify::PlaylistSummary>,
    pub playlist_list: ListState,
    pub active_content: ActiveContent,
    pub tracks: Vec<crate::spotify::TrackSummary>,
    pub track_list: ListState,
    pub local_tree: super::LocalFileTree,
    pub local_tree_list: ListState,
    pub active_playlist_uri: Option<String>,
    pub active_playlist_id: Option<String>,
    pub tracks_offset: u32,
    pub tracks_api_offset: u32,
    pub tracks_total: u32,
    pub tracks_loading: bool,
    pub tracks_cursor: Option<String>,
    pub albums: Vec<crate::spotify::AlbumSummary>,
    pub album_list: ListState,
    pub albums_offset: u32,
    pub albums_total: u32,
    pub artists: Vec<crate::spotify::ArtistSummary>,
    pub artist_list: ListState,
    pub active_artist_name: Option<String>,
    pub shows: Vec<crate::spotify::ShowSummary>,
    pub show_list: ListState,
    pub shows_offset: u32,
    pub shows_total: u32,
    pub search_results: Option<SearchResults>,
    pub fullscreen_player: bool,
    pub queue_items: Vec<(String, String)>,
    pub queue_list: ListState,
    pub show_album_art: bool,
    #[cfg(feature = "album-art")]
    pub album_art: Option<super::AlbumArtData>,
    pub playback: super::PlaybackState,
    pub status_msg: Option<StatusMsg>,
    pub search_query: String,
    pub search_active: bool,
    pub quick_search_active: bool,
    pub quick_search_query: String,
    pub spin_angle: f64,
    pub marquee_offset: usize,
    pub show_breadcrumb: bool,
    pub show_ascii_art: bool,
    pub show_track_thumbs: bool,
    #[cfg(feature = "album-art")]
    pub thumb_protocols:
        std::collections::HashMap<String, ratatui_image::protocol::StatefulProtocol>,
    pub marquee_ms: u64,
    pub viz_bands: Vec<f32>,
    pub art_url: Option<String>,
    pub show_visualizer: bool,
    pub mono_audio: bool,
    pub eq_gains: [i8; crate::audio::eq::EQ_BANDS],
    pub reactive_theme_enabled: bool,
    pub track_sort_by: TrackSortBy,
    pub sorted_track_indices: Vec<usize>,
    pub show_lyrics: bool,
    pub compact_mode: bool,
    pub compact_effective: bool,
    pub nav_stack: Vec<NavEntry>,
    pub add_to_playlist_mode: bool,
    pub add_to_playlist_list: ListState,
    pub add_to_playlist_entries: Vec<AddToPlaylistEntry>,
    pub command_mode: bool,
    pub command_buffer: String,
    pub palette_selected: usize,
    pub palette_hints: Vec<String>,
    pub help_open: bool,
    pub help_scroll: usize,
    pub help_lines: Vec<(String, Vec<String>)>,
    pub osd: Option<Osd>,
    pub loading: bool,
    pub confirm: Option<ConfirmDialog>,
    pub jump_menu: Option<JumpMenu>,
    pub last_jump: Option<JumpMenu>,
    pub jump_result_context: Option<String>,
    pub lastfm_connected: bool,
    pub lastfm_pending: bool,
    pub spotify_pending: bool,
    pub first_run: bool,
    pub spotify_authenticated: bool,
    pub spotify_enabled: bool,
    pub search_history: std::collections::VecDeque<String>,
    pub history_idx: Option<usize>,
    pub history_stash: String,
    pub last_filter: String,
    pub pre_filter_selection: Option<usize>,
    pub pre_search_focus: Option<Focus>,
    /// Library entries shown in the left panel (filtered when Spotify is disabled).
    pub library_items: &'static [&'static str],
    pub widget_rects: HashMap<UiWidget, ratatui::layout::Rect>,
}

impl UiState {
    pub fn new() -> Self {
        let mut library_list = ListState::default();
        library_list.select(Some(0));
        Self {
            focus: Focus::Library,
            library_list,
            playlists: Vec::new(),
            playlist_list: ListState::default(),
            active_content: ActiveContent::None,
            tracks: Vec::new(),
            track_list: ListState::default(),
            local_tree: super::LocalFileTree::default(),
            local_tree_list: ListState::default(),
            active_playlist_uri: None,
            active_playlist_id: None,
            tracks_offset: 0,
            tracks_api_offset: 0,
            tracks_total: 0,
            tracks_loading: false,
            tracks_cursor: None,
            albums: Vec::new(),
            album_list: ListState::default(),
            albums_offset: 0,
            albums_total: 0,
            artists: Vec::new(),
            artist_list: ListState::default(),
            active_artist_name: None,
            shows: Vec::new(),
            show_list: ListState::default(),
            shows_offset: 0,
            shows_total: 0,
            search_results: None,
            fullscreen_player: false,
            queue_items: Vec::new(),
            queue_list: ListState::default(),
            show_album_art: true,
            #[cfg(feature = "album-art")]
            album_art: None,
            playback: super::PlaybackState::default(),
            status_msg: None,
            search_query: String::new(),
            search_active: false,
            quick_search_active: false,
            quick_search_query: String::new(),
            spin_angle: 0.0,
            marquee_offset: 0,
            show_breadcrumb: false,
            show_ascii_art: false,
            show_track_thumbs: false,
            #[cfg(feature = "album-art")]
            thumb_protocols: std::collections::HashMap::new(),
            marquee_ms: 0,
            viz_bands: Vec::new(),
            art_url: None,
            show_visualizer: true,
            mono_audio: false,
            eq_gains: [0; crate::audio::eq::EQ_BANDS],
            reactive_theme_enabled: false,
            track_sort_by: TrackSortBy::Default,
            sorted_track_indices: Vec::new(),
            show_lyrics: false,
            compact_mode: false,
            compact_effective: false,
            nav_stack: Vec::new(),
            add_to_playlist_mode: false,
            add_to_playlist_list: ListState::default(),
            add_to_playlist_entries: Vec::new(),
            command_mode: false,
            command_buffer: String::new(),
            palette_selected: 0,
            palette_hints: Vec::new(),
            help_open: false,
            help_scroll: 0,
            help_lines: Vec::new(),
            osd: None,
            loading: false,
            confirm: None,
            jump_menu: None,
            last_jump: None,
            jump_result_context: None,
            lastfm_connected: false,
            lastfm_pending: false,
            spotify_pending: false,
            first_run: false,
            spotify_authenticated: false,
            spotify_enabled: true,
            search_history: std::collections::VecDeque::new(),
            history_idx: None,
            history_stash: String::new(),
            last_filter: String::new(),
            pre_filter_selection: None,
            pre_search_focus: None,
            library_items: crate::ui::LIBRARY_ITEMS,
            widget_rects: HashMap::new(),
        }
    }

    /// Clears only transient Info messages; Error/Action persist until
    /// replaced or expired by `expire_status`.
    pub fn clear_transient_status(&mut self) {
        if self
            .status_msg
            .as_ref()
            .is_some_and(|m| m.level == StatusLevel::Info)
        {
            self.status_msg = None;
        }
    }

    /// Clears a status message past its TTL. Returns true if cleared.
    pub fn expire_status(&mut self) -> bool {
        if self.status_msg.as_ref().is_some_and(|m| m.is_expired()) {
            self.status_msg = None;
            true
        } else {
            false
        }
    }

    pub fn selected_track_index(&self) -> Option<usize> {
        self.track_list.selected()
    }

    pub fn clear_widget_rects(&mut self) {
        self.widget_rects.clear();
    }

    pub fn store_widget_rect(&mut self, widget: UiWidget, rect: ratatui::layout::Rect) {
        self.widget_rects.insert(widget, rect);
    }

    pub fn widget_at(&self, x: u16, y: u16) -> Option<UiWidget> {
        self.widget_rects
            .iter()
            .find(|(_, r)| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)
            .map(|(w, _)| *w)
    }

    pub fn selected_album_index(&self) -> Option<usize> {
        self.album_list.selected()
    }

    pub fn selected_artist_index(&self) -> Option<usize> {
        self.artist_list.selected()
    }

    pub fn selected_show_index(&self) -> Option<usize> {
        self.show_list.selected()
    }
}

#[cfg(test)]
#[path = "../../../tests/ui/state.rs"]
mod tests;
