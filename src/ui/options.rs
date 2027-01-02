// TODO: modularize this file (~1042 lines) into smaller modules
use crate::config::AppConfig;
use crate::settings::Settings;
use crate::utils::cache::{CacheManager, CacheStats};
use crate::utils::theme::{Theme, UiWidget};
use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, BorderType, Borders, Clear, List, ListItem, Paragraph, Wrap},
};
use std::cell::Cell;
use std::sync::{Arc, Mutex};

use super::{UiState, panel_block};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SettingsAction {
    None,
    Close,
    ToggleItem,
    EqChanged,
    ClearAllCache,
    CleanupExpired,
    RefreshStats,
    RefreshPlaylists,
    SetupSpotify,
    SetupLastfm,
    EditMusicDir,
    SaveMusicDir,
    JumpToLibrary(usize),
}

pub struct SettingsPanel {
    pub visible: bool,
    pub focused_section: SettingsSection,
    pub selected_item: usize,
    pub cache_manager: CacheManager,
    pub settings: Arc<Mutex<Settings>>,
    pub config: AppConfig,
    pub cache_stats: Option<CacheStats>,
    pub loading: bool,
    pub help_text: Vec<String>,
    pub help_scroll: usize,
    pub music_dir_editing: bool,
    pub music_dir_input: String,
    pub panel_rect: Cell<Rect>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SettingsSection {
    General,
    Equalizer,
    Account,
    Cache,
    QuickAccess,
    Help,
}

const SECTIONS: &[SettingsSection] = &[
    SettingsSection::General,
    SettingsSection::Equalizer,
    SettingsSection::Account,
    SettingsSection::Cache,
    SettingsSection::QuickAccess,
    SettingsSection::Help,
];

fn bg_style(theme: &Theme) -> Style {
    Style::default().bg(theme.background)
}

fn section_block(title: &str, theme: &Theme) -> Block<'static> {
    panel_block(theme, UiWidget::Settings, false, title)
}

impl SettingsPanel {
    pub fn new(cache_manager: CacheManager, settings: Arc<Mutex<Settings>>) -> Self {
        let config = settings
            .lock()
            .map(|guard| guard.config.clone())
            .unwrap_or_default();
        Self {
            visible: false,
            focused_section: SettingsSection::General,
            selected_item: 0,
            cache_manager,
            settings,
            config,
            cache_stats: None,
            loading: false,
            help_text: Vec::new(),
            help_scroll: 0,
            music_dir_editing: false,
            music_dir_input: String::new(),
            panel_rect: Cell::new(Rect::default()),
        }
    }

    pub fn save_config(&self) {
        if let Ok(mut guard) = self.settings.lock() {
            if guard.load_failed {
                return;
            }
            guard.config = self.config.clone();
            guard.mark_dirty();
            if !cfg!(test) {
                let _ = guard.save();
            }
        }
    }

    pub fn set_help_text(&mut self, text: Vec<String>) {
        self.help_text = text;
        self.help_scroll = 0;
    }

    pub fn toggle(
        &mut self,
        tx: &tokio::sync::mpsc::UnboundedSender<crate::app::deferred::AppEvent>,
    ) {
        self.visible = !self.visible;
        if self.visible {
            self.selected_item = self.first_selectable();
            self.load_cache_stats(tx);
        } else {
            self.cache_stats = None;
        }
    }

    pub fn load_cache_stats(
        &mut self,
        tx: &tokio::sync::mpsc::UnboundedSender<crate::app::deferred::AppEvent>,
    ) {
        self.loading = true;
        let cm = self.cache_manager.clone();
        let tx = tx.clone();
        tokio::spawn(async move {
            let stats = cm.get_stats().await;
            let _ = tx.send(crate::app::deferred::AppEvent::apply(move |app| {
                if let Some(p) = app.settings_panel.as_mut() {
                    p.cache_stats = Some(stats);
                    p.loading = false;
                }
            }));
        });
    }

    fn items_in_section(&self) -> usize {
        match self.focused_section {
            SettingsSection::General => {
                let count = {
                    #[cfg(all(feature = "album-art", feature = "palette"))]
                    {
                        13
                    }
                    #[cfg(all(feature = "album-art", not(feature = "palette")))]
                    {
                        12
                    }
                    #[cfg(not(feature = "album-art"))]
                    {
                        10
                    }
                };
                #[cfg(windows)]
                {
                    count + 2
                }
                #[cfg(not(windows))]
                {
                    count
                }
            }
            SettingsSection::Equalizer => crate::audio::eq::EQ_BANDS + 2,
            SettingsSection::Account => {
                if self.config.spotify_enabled() {
                    5
                } else {
                    3
                }
            }
            SettingsSection::Cache => 8,
            SettingsSection::QuickAccess => {
                crate::ui::library_items(self.config.spotify_enabled()).len()
            }
            SettingsSection::Help => 1,
        }
    }

    pub fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> SettingsAction {
        // Music dir inline text input mode takes priority
        if self.music_dir_editing {
            return match code {
                KeyCode::Esc => {
                    self.music_dir_editing = false;
                    self.music_dir_input.clear();
                    SettingsAction::None
                }
                KeyCode::Enter => {
                    let path = self.music_dir_input.trim().to_string();
                    let path = if cfg!(windows) {
                        path.replace('\\', "/")
                    } else {
                        path
                    };
                    if path.is_empty() {
                        self.music_dir_editing = false;
                        self.music_dir_input.clear();
                        return SettingsAction::None;
                    }
                    self.config.local.music_dir = Some(path);
                    self.save_config();
                    self.music_dir_editing = false;
                    self.music_dir_input.clear();
                    SettingsAction::SaveMusicDir
                }
                KeyCode::Backspace => {
                    self.music_dir_input.pop();
                    SettingsAction::None
                }
                KeyCode::Char(c)
                    if !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    self.music_dir_input.push(c);
                    SettingsAction::None
                }
                _ => SettingsAction::None,
            };
        }

        if self.focused_section == SettingsSection::Help {
            match code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.help_scroll = self.help_scroll.saturating_sub(1);
                    return SettingsAction::None;
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.help_scroll = self.help_scroll.saturating_add(1);
                    return SettingsAction::None;
                }
                KeyCode::Esc => return SettingsAction::Close,
                _ => {}
            }
        }

        if self.focused_section == SettingsSection::Equalizer {
            match code {
                KeyCode::Left | KeyCode::Char('h') => {
                    if self.selected_item == 0 {
                        self.config.audio.eq_gains =
                            crate::audio::eq::prev_preset_gains(&self.config.audio.eq_gains);
                        self.save_config();
                        return SettingsAction::EqChanged;
                    }
                    if self.adjust_eq_band(-1) {
                        return SettingsAction::EqChanged;
                    }
                    return SettingsAction::None;
                }
                KeyCode::Right | KeyCode::Char('l') => {
                    if self.selected_item == 0 {
                        self.config.audio.eq_gains =
                            crate::audio::eq::next_preset_gains(&self.config.audio.eq_gains);
                        self.save_config();
                        return SettingsAction::EqChanged;
                    }
                    if self.adjust_eq_band(1) {
                        return SettingsAction::EqChanged;
                    }
                    return SettingsAction::None;
                }
                KeyCode::Enter => match self.selected_item {
                    0 => {
                        self.config.audio.eq_gains =
                            crate::audio::eq::next_preset_gains(&self.config.audio.eq_gains);
                        self.save_config();
                        return SettingsAction::EqChanged;
                    }
                    n if n == crate::audio::eq::EQ_BANDS + 1 => {
                        self.config.audio.eq_gains = [0; crate::audio::eq::EQ_BANDS];
                        self.save_config();
                        return SettingsAction::EqChanged;
                    }
                    _ => return SettingsAction::None,
                },
                _ => {}
            }
        }

        match code {
            KeyCode::Esc => SettingsAction::Close,
            KeyCode::Up | KeyCode::Char('k') => {
                self.nav_items(-1);
                SettingsAction::None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.nav_items(1);
                SettingsAction::None
            }
            KeyCode::Left | KeyCode::Char('h') => {
                self.navigate_sections(true, false);
                self.selected_item = self.first_selectable();
                SettingsAction::None
            }
            KeyCode::Right | KeyCode::Char('l') => {
                self.navigate_sections(false, true);
                self.selected_item = self.first_selectable();
                SettingsAction::None
            }
            KeyCode::Tab => {
                self.navigate_sections(false, true);
                self.selected_item = self.first_selectable();
                SettingsAction::None
            }
            KeyCode::Enter => match self.focused_section {
                SettingsSection::Cache => match self.selected_item {
                    4 => SettingsAction::ClearAllCache,
                    5 => SettingsAction::CleanupExpired,
                    6 => SettingsAction::RefreshStats,
                    7 => SettingsAction::RefreshPlaylists,
                    _ => SettingsAction::None,
                },
                SettingsSection::Account => {
                    let spotify_offset = if self.config.spotify_enabled() { 0 } else { 2 };
                    let adjusted = self.selected_item + spotify_offset;
                    match adjusted {
                        0 => SettingsAction::SetupSpotify,
                        1 => SettingsAction::ToggleItem,
                        2 => SettingsAction::SetupLastfm,
                        3 => {
                            self.music_dir_editing = true;
                            self.music_dir_input =
                                self.config.local.music_dir.clone().unwrap_or_default();
                            SettingsAction::EditMusicDir
                        }
                        4 => SettingsAction::ToggleItem,
                        _ => SettingsAction::None,
                    }
                }
                SettingsSection::QuickAccess => SettingsAction::JumpToLibrary(self.selected_item),
                _ => SettingsAction::ToggleItem,
            },
            KeyCode::Char('c') | KeyCode::Char('C')
                if self.focused_section == SettingsSection::Cache =>
            {
                SettingsAction::ClearAllCache
            }
            KeyCode::Char('r') | KeyCode::Char('R')
                if self.focused_section == SettingsSection::Cache =>
            {
                SettingsAction::RefreshStats
            }
            KeyCode::Char('f') | KeyCode::Char('F')
                if self.focused_section == SettingsSection::Cache =>
            {
                SettingsAction::CleanupExpired
            }
            KeyCode::Char('p') | KeyCode::Char('P')
                if self.focused_section == SettingsSection::Cache =>
            {
                SettingsAction::RefreshPlaylists
            }
            _ => SettingsAction::None,
        }
    }

    fn first_selectable(&self) -> usize {
        if self.focused_section == SettingsSection::Cache {
            4
        } else {
            0
        }
    }

    pub(crate) fn nav_items(&mut self, delta: i32) {
        let count = self.items_in_section();
        let lo = self.first_selectable();
        let hi = count.saturating_sub(1).max(lo);
        let span = hi + 1 - lo;
        let cur = self.selected_item.clamp(lo, hi) - lo;
        self.selected_item = lo + (cur as i32 + delta).rem_euclid(span as i32) as usize;
    }

    fn adjust_eq_band(&mut self, delta: i8) -> bool {
        let band = self.selected_item.wrapping_sub(1);
        if band >= crate::audio::eq::EQ_BANDS {
            return false;
        }
        let gain = &mut self.config.audio.eq_gains[band];
        *gain = (*gain + delta).clamp(crate::audio::eq::EQ_MIN_DB, crate::audio::eq::EQ_MAX_DB);
        true
    }

    pub fn navigate_sections(&mut self, up: bool, down: bool) {
        if let Some(current) = SECTIONS.iter().position(|s| *s == self.focused_section) {
            let mut new = current;
            if up && new == 0 {
                new = SECTIONS.len() - 1;
            } else if up {
                new -= 1;
            }
            if down && new == SECTIONS.len() - 1 {
                new = 0;
            } else if down {
                new += 1;
            }
            self.focused_section = SECTIONS[new];
        }
    }

    pub fn render(
        &self,
        frame: &mut Frame,
        state: &UiState,
        theme: &Theme,
        autoplay_enabled: bool,
    ) {
        if !self.visible {
            return;
        }

        let bg = Style::default().bg(theme.background);
        let accent_color = theme.accent_color;
        let muted_color = theme.text_secondary;

        let area = frame.area();
        let width = (area.width / 2).clamp(40, 72).min(area.width);
        let area = Rect {
            x: area.x + area.width.saturating_sub(width),
            width,
            ..area
        };
        self.panel_rect.set(area);

        let popup_layout = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(0), Constraint::Length(2)])
            .split(area);

        let content_area = popup_layout[0];
        let footer_area = popup_layout[1];

        // Clean backdrop
        frame.render_widget(Clear, content_area);
        frame.render_widget(Paragraph::new("").style(bg), content_area);

        let block = panel_block(theme, UiWidget::Settings, true, "Settings");

        let inner_area = block.inner(content_area);
        frame.render_widget(block, content_area);

        let sections_layout = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(24), Constraint::Min(0)])
            .split(inner_area);

        let sections_area = sections_layout[0];
        let content_area = sections_layout[1];

        // Clean backdrop for sidebar and content
        frame.render_widget(Clear, sections_area);
        frame.render_widget(Paragraph::new("").style(bg), sections_area);
        frame.render_widget(Clear, content_area);
        frame.render_widget(Paragraph::new("").style(bg), content_area);

        self.render_sections(frame, sections_area, theme);
        self.render_content(frame, state, content_area, theme, autoplay_enabled);

        // Clean footer
        frame.render_widget(Clear, footer_area);
        frame.render_widget(Paragraph::new("").style(bg), footer_area);

        let footer_text = if let Some(msg) = &state.status_msg {
            let color = match msg.level {
                crate::ui::StatusLevel::Info => theme.info,
                crate::ui::StatusLevel::Error => theme.error,
                crate::ui::StatusLevel::Action => theme.warning,
            };
            Line::from(vec![
                Span::styled(format!(" {} ", msg.text), Style::default().fg(color)),
                Span::styled(" Esc: Close ", Style::default().fg(muted_color)),
            ])
        } else {
            Line::from(vec![
                Span::styled(" j/k/Arrows: Navigate ", Style::default().fg(muted_color)),
                Span::styled(" Tab: Sections ", Style::default().fg(muted_color)),
                Span::styled(" Enter: Select ", Style::default().fg(accent_color)),
                Span::styled(" t/Esc: Close ", Style::default().fg(muted_color)),
            ])
        };

        frame.render_widget(
            Paragraph::new(footer_text)
                .style(bg)
                .alignment(Alignment::Center),
            footer_area,
        );
    }

    fn render_sections(&self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let accent_color = theme.accent_color;
        let text_color = theme.text_primary;
        let bg_color = theme.background;

        let items: Vec<ListItem> = SECTIONS
            .iter()
            .map(|section| {
                let label = match section {
                    SettingsSection::General => "General",
                    SettingsSection::Equalizer => "Equalizer",
                    SettingsSection::Account => "Account",
                    SettingsSection::Cache => "Cache",
                    SettingsSection::QuickAccess => "Quick Access",
                    SettingsSection::Help => "Help",
                };
                let is_focused = self.focused_section == *section;
                let style = if is_focused {
                    Style::default()
                        .fg(accent_color)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(text_color)
                };
                ListItem::new(Line::from(Span::styled(label, style)))
            })
            .collect();

        let mut list_state = ratatui::widgets::ListState::default();
        if let Some(idx) = SECTIONS.iter().position(|s| *s == self.focused_section) {
            list_state.select(Some(idx));
        }

        let list = List::new(items)
            .block(panel_block(theme, UiWidget::Settings, true, "Sections"))
            .style(Style::default().bg(bg_color))
            .highlight_style(
                Style::default()
                    .bg(theme.background_element)
                    .fg(theme.primary)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol(theme.highlight_symbol.as_str());

        frame.render_stateful_widget(list, area, &mut list_state);
    }

    fn render_content(
        &self,
        frame: &mut Frame,
        state: &UiState,
        area: Rect,
        theme: &Theme,
        autoplay_enabled: bool,
    ) {
        match self.focused_section {
            SettingsSection::General => {
                self.render_general_section(frame, state, area, theme, autoplay_enabled)
            }
            SettingsSection::Equalizer => self.render_equalizer_section(frame, area, theme),
            SettingsSection::Account => self.render_account_section(frame, state, area, theme),
            SettingsSection::Cache => self.render_cache_section(frame, area, theme),
            SettingsSection::QuickAccess => {
                self.render_quick_access_section(frame, area, theme, state.library_items)
            }
            SettingsSection::Help => self.render_help_section(frame, area, theme),
        }
    }

    fn render_item_list(
        &self,
        frame: &mut Frame,
        area: Rect,
        title: &str,
        items: &[(&str, &str, bool)],
        theme: &Theme,
    ) {
        let accent_color = theme.accent_color;
        let text_color = theme.text_primary;
        let enabled_color = theme.success;
        let disabled_color = theme.error;

        let block = section_block(title, theme);
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let list_items: Vec<ListItem> = items
            .iter()
            .enumerate()
            .map(|(i, &(label, custom_status, enabled))| {
                let is_selected = i == self.selected_item;
                let prefix = " ";
                let (status_str, status_color) = if !custom_status.is_empty() {
                    let color = if enabled {
                        enabled_color
                    } else if custom_status.starts_with("Pending") {
                        theme.warning
                    } else {
                        disabled_color
                    };
                    (custom_status, color)
                } else if enabled {
                    ("On", enabled_color)
                } else {
                    ("Off", theme.text_secondary)
                };
                let line_style = if is_selected {
                    Style::default()
                        .fg(accent_color)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(text_color)
                };
                ListItem::new(Line::from(vec![
                    Span::styled(format!("{}{}: ", prefix, label), line_style),
                    Span::styled(status_str, Style::default().fg(status_color)),
                ]))
            })
            .collect();

        let list = List::new(list_items)
            .style(bg_style(theme))
            .highlight_style(Style::default().bg(theme.highlight_bg));

        let mut list_state =
            ratatui::widgets::ListState::default().with_selected(Some(self.selected_item));

        frame.render_stateful_widget(list, inner, &mut list_state);
    }

    fn general_items(
        &self,
        state: &UiState,
        theme: &Theme,
        autoplay_enabled: bool,
    ) -> Vec<(&'static str, &'static str, bool)> {
        let mut items = vec![
            #[cfg(feature = "album-art")]
            ("Cover Images", "", state.show_album_art),
            #[cfg(feature = "album-art")]
            ("Track Thumbnails", "", state.show_track_thumbs),
            ("Lyrics Fetching", "", self.config.enable_lyrics()),
            ("Lyrics Display", "", state.show_lyrics),
            ("Visualizer Display", "", state.show_visualizer),
            ("Mono Audio", "", state.mono_audio),
            ("Compact Mode", "", state.compact_mode),
            ("Breadcrumb", "", state.show_breadcrumb),
            ("ASCII Art", "", state.show_ascii_art),
            ("Transparent Background", "", theme.transparent_background),
        ];

        let lastfm_text = if state.lastfm_connected {
            "Connected"
        } else if state.lastfm_pending {
            "Pending (check browser)"
        } else {
            "Not Configured"
        };
        items.push(("Last.fm Scrobbling", lastfm_text, state.lastfm_connected));

        items.push(("Autoplay", "", autoplay_enabled));

        #[cfg(all(feature = "album-art", feature = "palette"))]
        items.push((
            "Reactive Theme (album colors)",
            "",
            state.reactive_theme_enabled,
        ));

        #[cfg(windows)]
        items.push((
            "Windows Media Overlay (SMTC)",
            "",
            self.config.smtc_enabled(),
        ));

        #[cfg(windows)]
        items.push(("Global Media Hotkeys", "", self.config.media_keys_enabled()));

        items
    }

    fn render_general_section(
        &self,
        frame: &mut Frame,
        state: &UiState,
        area: Rect,
        theme: &Theme,
        autoplay_enabled: bool,
    ) {
        let items = self.general_items(state, theme, autoplay_enabled);
        self.render_item_list(frame, area, "General", &items, theme);
    }

    fn render_equalizer_section(&self, frame: &mut Frame, area: Rect, theme: &Theme) {
        use crate::audio::eq::{EQ_BAND_LABELS, EQ_BANDS, EQ_MAX_DB, EQ_MIN_DB, preset_name};

        let accent_color = theme.accent_color;
        let text_color = theme.text_primary;
        let muted_color = theme.text_secondary;
        let gains = self.config.audio.eq_gains;

        let block = section_block("Equalizer", theme);
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let bar_width = (inner.width.saturating_sub(22)).clamp(8, 40) as usize;
        let span = (EQ_MAX_DB - EQ_MIN_DB) as i32;
        let center = ((0 - EQ_MIN_DB as i32) * bar_width as i32 / span) as usize;
        let selected_style = Style::default()
            .fg(accent_color)
            .add_modifier(Modifier::BOLD);
        let normal_style = Style::default().fg(text_color);

        let mut items: Vec<ListItem> = Vec::with_capacity(EQ_BANDS + 3);
        items.push(ListItem::new(Line::from(vec![
            Span::styled(
                " Preset: ",
                if self.selected_item == 0 {
                    selected_style
                } else {
                    normal_style
                },
            ),
            Span::styled(preset_name(&gains), Style::default().fg(accent_color)),
        ])));

        for (i, label) in EQ_BAND_LABELS.iter().enumerate() {
            let gain = gains[i];
            let pos = ((gain as i32 - EQ_MIN_DB as i32) * bar_width as i32 / span) as usize;
            let mut bar = String::with_capacity(bar_width);
            for c in 0..bar_width {
                let filled = if pos > center {
                    (center..pos).contains(&c)
                } else {
                    (pos..center).contains(&c)
                };
                if c == center && pos == center {
                    bar.push('│');
                } else if filled {
                    bar.push('█');
                } else {
                    bar.push('░');
                }
            }
            let is_sel = self.selected_item == i + 1;
            let style = if is_sel { selected_style } else { normal_style };
            items.push(ListItem::new(Line::from(vec![
                Span::styled(format!(" {:<6}", label), style),
                Span::styled(
                    format!("[{}]", bar),
                    Style::default().fg(if gain != 0 { accent_color } else { muted_color }),
                ),
                Span::styled(format!(" {:>+3}dB", gain), style),
            ])));
        }

        items.push(ListItem::new(Line::from(Span::styled(
            " Reset",
            if self.selected_item == EQ_BANDS + 1 {
                selected_style
            } else {
                normal_style
            },
        ))));
        items.push(ListItem::new(Line::from(Span::styled(
            " ←/→: adjust/cycle  Enter: preset/reset",
            Style::default().fg(muted_color),
        ))));

        frame.render_widget(List::new(items).style(bg_style(theme)), inner);
    }

    fn render_account_section(
        &self,
        frame: &mut Frame,
        state: &UiState,
        area: Rect,
        theme: &Theme,
    ) {
        let accent_color = theme.accent_color;
        let text_color = theme.text_primary;
        let muted_color = theme.text_secondary;
        let enabled_color = theme.success;
        let disabled_color = theme.error;

        let block = section_block("Account & Integrations", theme);
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let spotify_status = if state.spotify_pending {
            (
                if state.spotify_authenticated {
                    "Re-authorizing..."
                } else {
                    "Pending"
                },
                theme.warning,
            )
        } else if state.spotify_authenticated {
            ("Connected", enabled_color)
        } else {
            ("Not configured", disabled_color)
        };

        let lastfm_status = if state.lastfm_connected {
            ("Connected", enabled_color)
        } else if state.lastfm_pending {
            ("Pending", theme.warning)
        } else {
            ("Not configured", disabled_color)
        };

        let music_dir_status: String = if self.music_dir_editing {
            format!("Editing: {}", self.music_dir_input)
        } else {
            self.config
                .local
                .music_dir
                .clone()
                .unwrap_or_else(|| "Not set".to_string())
        };

        let discord_enabled = self.config.discord.enabled.unwrap_or(false);
        let discord_status = if discord_enabled {
            ("Enabled", enabled_color)
        } else {
            ("Disabled", disabled_color)
        };

        let backend_label = if self.config.soloist_backend() {
            "soloist"
        } else {
            "librespot"
        };

        let mut rows: Vec<(&str, &str, Color)> = Vec::new();
        if self.config.spotify_enabled() {
            rows.push(("Spotify", spotify_status.0, spotify_status.1));
            rows.push(("Backend", backend_label, accent_color));
        }
        rows.push(("Last.fm", lastfm_status.0, lastfm_status.1));
        rows.push((
            "Music dir",
            &music_dir_status,
            if self.music_dir_editing {
                accent_color
            } else {
                text_color
            },
        ));
        rows.push(("Discord", discord_status.0, discord_status.1));

        let list_items: Vec<ListItem> = rows
            .iter()
            .enumerate()
            .map(|(i, (label, status, color))| {
                let is_selected = i == self.selected_item;
                let prefix = " ";
                let line_style = if is_selected {
                    Style::default()
                        .fg(accent_color)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(text_color)
                };
                let mut spans = vec![
                    Span::styled(format!("{}{}: ", prefix, label), line_style),
                    Span::styled(*status, Style::default().fg(*color)),
                ];
                if is_selected && !self.music_dir_editing {
                    let hint = match *label {
                        "Spotify" => {
                            if state.spotify_pending {
                                "  (Enter: cancel auth)"
                            } else if state.spotify_authenticated {
                                "  (Enter: re-authorize)"
                            } else {
                                "  (Enter: authorize)"
                            }
                        }
                        "Backend" => "  (Enter: switch, restart to apply)",
                        "Last.fm" => {
                            if state.lastfm_pending {
                                "  (Enter: cancel auth)"
                            } else if state.lastfm_connected {
                                "  (Enter: disconnect)"
                            } else {
                                "  (Enter: authorize)"
                            }
                        }
                        "Music dir" => "  (Enter: edit path)",
                        "Discord" => "  (Enter: toggle)",
                        _ => "",
                    };
                    spans.push(Span::styled(hint, Style::default().fg(muted_color)));
                }
                ListItem::new(Line::from(spans))
            })
            .collect();

        let list = List::new(list_items)
            .style(bg_style(theme))
            .highlight_style(Style::default().bg(theme.highlight_bg));

        let mut list_state =
            ratatui::widgets::ListState::default().with_selected(Some(self.selected_item));

        frame.render_stateful_widget(list, inner, &mut list_state);

        // Show a hint at the bottom when editing music dir
        if self.music_dir_editing {
            let hint = " Type path, Enter to save, Esc to cancel ";
            frame.render_widget(
                Paragraph::new(hint)
                    .style(Style::default().fg(accent_color).bg(theme.background))
                    .alignment(Alignment::Center),
                area,
            );
        }
    }

    fn render_cache_section(&self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let accent_color = theme.accent_color;
        let text_color = theme.text_primary;
        let muted_color = theme.text_secondary;

        let block = section_block("Cache Management", theme);
        let inner = block.inner(area);
        frame.render_widget(block, area);

        if self.loading {
            let loading_text = Paragraph::new("Loading cache statistics...")
                .alignment(Alignment::Center)
                .style(Style::default().fg(accent_color).bg(theme.background));
            frame.render_widget(loading_text, inner);
            return;
        }

        let mut rows: Vec<ListItem> = Vec::new();

        let stats_items = if let Some(stats) = &self.cache_stats {
            vec![
                format!("Search Cache: {} entries", stats.search_cache_entries),
                format!("Library Cache: {} entries", stats.library_cache_entries),
                format!("Lyrics Cache: {} entries", stats.lyrics_cache_entries),
            ]
        } else {
            vec![
                "Search Cache: N/A".into(),
                "Library Cache: N/A".into(),
                "Lyrics Cache: N/A".into(),
            ]
        };

        for (i, line) in stats_items.iter().enumerate() {
            let is_sel = i == self.selected_item && i < 3;
            let prefix = " ";
            let style = if is_sel {
                Style::default()
                    .fg(accent_color)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(text_color)
            };
            rows.push(ListItem::new(Line::from(Span::styled(
                format!("{}{}", prefix, line),
                style,
            ))));
        }

        rows.push(ListItem::new(Line::from("")));

        let actions = [
            ("Clear All Caches", "c"),
            ("Cleanup Expired", "f"),
            ("Refresh Stats", "r"),
            ("Refresh Playlists", "p"),
        ];

        for (i, (label, key)) in actions.iter().enumerate() {
            let idx = i + 4;
            let is_sel = idx == self.selected_item && idx >= 4;
            let prefix = " ";
            let style = if is_sel {
                Style::default()
                    .fg(accent_color)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(muted_color)
            };
            rows.push(ListItem::new(Line::from(Span::styled(
                format!("{}{} [{}]", prefix, label, key),
                style,
            ))));
        }

        let list = List::new(rows)
            .style(bg_style(theme))
            .highlight_style(Style::default().bg(theme.highlight_bg));

        let mut list_state =
            ratatui::widgets::ListState::default().with_selected(Some(self.selected_item));

        frame.render_stateful_widget(list, inner, &mut list_state);
    }

    fn render_quick_access_section(
        &self,
        frame: &mut Frame,
        area: Rect,
        theme: &Theme,
        items: &[&str],
    ) {
        let block = section_block("Quick Access", theme);
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let list_items: Vec<ListItem> = items
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let style = if i == self.selected_item {
                    Style::default()
                        .fg(theme.accent_color)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.text_primary)
                };
                ListItem::new(Line::from(Span::styled(format!("  {name} "), style)))
            })
            .collect();

        let list = List::new(list_items)
            .style(bg_style(theme))
            .highlight_style(Style::default().bg(theme.highlight_bg))
            .highlight_symbol(theme.highlight_symbol.as_str());

        let mut list_state =
            ratatui::widgets::ListState::default().with_selected(Some(self.selected_item));
        frame.render_stateful_widget(list, inner, &mut list_state);
    }

    fn render_help_section(&self, frame: &mut Frame, area: Rect, theme: &Theme) {
        // Clean backdrop
        let backdrop_style = Style::default().bg(theme.background);
        frame.render_widget(Clear, area);
        frame.render_widget(Paragraph::new("").style(backdrop_style), area);

        let scroll = self.help_scroll;

        // Use theme colors
        let accent_color = theme.accent_color;
        let header_color = theme.warning;
        let text_color = theme.text_primary;
        let border_color = theme.border_subtle;

        let lines: Vec<Line> = self
            .help_text
            .iter()
            .map(|line| {
                if let Some(stripped) = line.strip_prefix('#') {
                    Line::from(Span::styled(
                        stripped,
                        Style::default()
                            .fg(header_color)
                            .add_modifier(Modifier::BOLD),
                    ))
                } else if line.contains("  ")
                    && line
                        .chars()
                        .next()
                        .map(|c| !c.is_whitespace())
                        .unwrap_or(false)
                {
                    let parts: Vec<&str> = line.splitn(2, "  ").collect();
                    if parts.len() == 2 {
                        Line::from(vec![
                            Span::styled(
                                parts[0],
                                Style::default()
                                    .fg(accent_color)
                                    .add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(
                                format!("  {}", parts[1]),
                                Style::default().fg(text_color),
                            ),
                        ])
                    } else {
                        Line::from(Span::styled(line, Style::default().fg(text_color)))
                    }
                } else if line.trim().is_empty() {
                    Line::from("")
                } else {
                    Line::from(Span::styled(line, Style::default().fg(text_color)))
                }
            })
            .collect();

        let total = lines.len();
        let visible = area.height.saturating_sub(3) as usize;
        let max_scroll = total.saturating_sub(visible);
        let offset = scroll.min(max_scroll);

        // Clean title with minimal progress indicator
        let title = if total > visible {
            let pct = (offset * 100).checked_div(max_scroll).unwrap_or(0);
            format!(" Help [{}%] ", pct)
        } else {
            " Help ".to_string()
        };

        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(title)
            .title_alignment(Alignment::Center)
            .title_style(
                Style::default()
                    .fg(header_color)
                    .add_modifier(Modifier::BOLD),
            )
            .border_style(Style::default().fg(border_color))
            .style(Style::default().bg(theme.background));

        let inner = block.inner(area);
        frame.render_widget(block, area);

        // Clear the inner area before rendering to prevent scroll accumulation
        frame.render_widget(Clear, inner);
        frame.render_widget(
            Paragraph::new("").style(Style::default().bg(theme.background)),
            inner,
        );

        let text: Vec<Line> = lines.iter().skip(offset).take(visible).cloned().collect();

        let paragraph = Paragraph::new(Text::from(text))
            .style(Style::default().bg(theme.background))
            .wrap(Wrap { trim: false });
        frame.render_widget(paragraph, inner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::state::UiState;

    fn test_panel() -> SettingsPanel {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = tmp.path().join("cache.db");
        let cm = CacheManager::new_with_path(db.to_str().unwrap()).unwrap();
        std::mem::forget(tmp);
        let settings =
            std::sync::Arc::new(std::sync::Mutex::new(crate::settings::Settings::default()));
        SettingsPanel::new(cm, settings)
    }

    #[test]
    fn general_section_item_count_matches_rendered_items() {
        let panel = test_panel();
        let state = UiState::new();
        let theme = Theme::default();
        let rendered = panel.general_items(&state, &theme, true).len();
        let nav_count = {
            let p = {
                let mut p = test_panel();
                p.focused_section = SettingsSection::General;
                p
            };
            p.items_in_section()
        };
        assert_eq!(
            nav_count, rendered,
            "items_in_section drifted from general_items; update the count"
        );
    }

    #[test]
    fn general_section_last_item_is_reachable() {
        let mut panel = test_panel();
        panel.focused_section = SettingsSection::General;
        let count = panel.items_in_section();
        panel.selected_item = 0;
        for _ in 0..count {
            panel.nav_items(1);
        }
        assert!(panel.selected_item < count);
    }
}
