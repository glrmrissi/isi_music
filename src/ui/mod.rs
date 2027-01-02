pub mod layout;
pub mod local_tree;
pub mod options;
pub mod palette;
pub mod playback;
pub mod render;
pub mod search;
pub mod state;

pub use local_tree::{LIBRARY_ITEMS, LocalFileTree, LocalNode, library_items};
pub use options::SettingsPanel;
pub use playback::PlaybackState;
pub use search::{PodcastSelection, SearchResults};
pub use state::{
    ActiveContent, AddToPlaylistEntry, CompactItem, ConfirmAction, ConfirmDialog, Focus, JumpMenu,
    Osd, SearchPanel, StatusLevel, StatusMsg, UiState,
};

use crate::utils::debug_overlay::DebugOverlay;
use crate::utils::theme::{
    BorderConfig, LayoutNode, SerializableConstraint, SerializableDirection, Theme, UiWidget,
};
use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph},
};
#[cfg(feature = "album-art")]
use ratatui_image::protocol::StatefulProtocol;
use std::sync::Arc;

#[cfg(feature = "album-art")]
pub struct AlbumArtData {
    pub image_state: Option<StatefulProtocol>,
}

pub struct Ui {
    theme: Theme,
    debug_overlay: Arc<DebugOverlay>,
    cached_fullscreen: Option<LayoutNode>,
    cached_fullscreen_show_lyrics: bool,
    cached_fullscreen_show_album_art: bool,
}

pub(crate) fn panel_block(
    theme: &Theme,
    widget: UiWidget,
    focused: bool,
    title: &str,
) -> Block<'static> {
    use crate::utils::theme::BorderStyle as B;

    let cfg: BorderConfig = theme.borders.get(&widget).cloned().unwrap_or_default();

    let color = if focused {
        cfg.color_focused.unwrap_or(theme.border_active)
    } else {
        cfg.color_unfocused.unwrap_or(theme.border_subtle)
    };

    let mut block = match cfg.style {
        B::LeftBar => Block::default()
            .borders(Borders::LEFT)
            .border_type(BorderType::Thick),
        B::Rounded => Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded),
        B::Thick => Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Thick),
        B::None => Block::default(),
    };

    block = block.border_style(Style::default().fg(color));
    if !theme.transparent_background {
        block = block.style(Style::default().bg(theme.background_panel));
    }
    block.title_top(
        Line::from(vec![Span::styled(
            format!(" {} ", title),
            Style::default()
                .fg(theme.primary)
                .add_modifier(Modifier::BOLD),
        )])
        .alignment(Alignment::Left),
    )
}

impl Ui {
    pub fn new(theme: Theme, debug_overlay: Arc<DebugOverlay>) -> Self {
        Self {
            theme,
            debug_overlay,
            cached_fullscreen: None,
            cached_fullscreen_show_lyrics: false,
            cached_fullscreen_show_album_art: false,
        }
    }

    pub fn theme_snapshot(&self) -> Theme {
        self.theme.clone()
    }

    pub fn set_transparent_background(&mut self, enabled: bool) {
        self.theme.transparent_background = enabled;
    }

    pub fn build_panel_block(&self, widget: UiWidget, focused: bool, title: &str) -> Block<'_> {
        panel_block(&self.theme, widget, focused, title)
    }

    pub fn list_insets(&self, widget: UiWidget) -> (u16, u16) {
        use crate::utils::theme::BorderStyle as B;
        let cfg: BorderConfig = self.theme.borders.get(&widget).cloned().unwrap_or_default();
        let bottom = match cfg.style {
            B::Rounded | B::Thick => 1,
            B::LeftBar | B::None => match widget {
                UiWidget::Library => 0,
                _ => 1,
            },
        };
        (1, bottom)
    }

    fn build_fullscreen_tree(&mut self, state: &UiState) {
        let rebuild = self.cached_fullscreen.is_none()
            || state.show_lyrics != self.cached_fullscreen_show_lyrics
            || state.show_album_art != self.cached_fullscreen_show_album_art;

        if !rebuild {
            return;
        }

        let mut tree = self.theme.fullscreen_layout.clone();
        if !state.show_lyrics
            && let Some(children) = &mut tree.children
            && let Some(idx) = children.iter().position(|c| {
                c.widget == Some(UiWidget::FullscreenLyrics) || c.widget == Some(UiWidget::Lyrics)
            })
        {
            children[idx].widget = Some(UiWidget::Spacer);
        }
        if let Some(viz_h) = self.theme.visualizer.height {
            let viz_idx = tree.children.as_ref().and_then(|c| {
                c.iter()
                    .position(|n| n.widget == Some(UiWidget::Visualizer))
            });
            if let (Some(idx), Some(constraints)) = (viz_idx, &mut tree.constraints)
                && idx < constraints.len()
            {
                constraints[idx] = SerializableConstraint::Length(viz_h);
            }
        }
        if !state.show_album_art
            && let Some(constraints) = &mut tree.constraints
            && let Some(children) = &tree.children
            && let Some(idx) = children
                .iter()
                .position(|c| c.widget == Some(UiWidget::NowPlaying))
            && idx < constraints.len()
        {
            constraints[idx] = SerializableConstraint::Length(8);
        }
        self.cached_fullscreen = Some(tree);
        self.cached_fullscreen_show_lyrics = state.show_lyrics;
        self.cached_fullscreen_show_album_art = state.show_album_art;
    }

    pub fn render(&mut self, frame: &mut Frame, state: &mut UiState) {
        state.clear_widget_rects();
        let area = frame.area();

        frame.render_widget(Clear, area);
        if !self.theme.transparent_background {
            frame.render_widget(
                Block::default().style(Style::default().bg(self.theme.background)),
                area,
            );
        }

        let root_area = Rect {
            x: area.x + 1,
            y: area.y + 1,
            width: area.width.saturating_sub(2),
            height: area.height.saturating_sub(2),
        };

        state.compact_effective = state.compact_mode || root_area.width < 100;

        if state.fullscreen_player {
            let inner = Rect {
                x: root_area.x + 2,
                y: root_area.y + 1,
                width: root_area.width.saturating_sub(4),
                height: root_area.height.saturating_sub(3),
            };
            let footer_area = Rect {
                x: root_area.x + 2,
                y: root_area.y + root_area.height.saturating_sub(2),
                width: root_area.width.saturating_sub(4),
                height: 1,
            };

            if inner.width >= 10 && inner.height >= 5 {
                self.build_fullscreen_tree(state);
                if let Some(ref layout_tree) = self.cached_fullscreen {
                    self.render_recursive(frame, state, inner, layout_tree);
                }
            }

            let footer = Line::from(vec![
                Span::styled(
                    " isi-music ",
                    Style::default().fg(self.theme.text_secondary),
                ),
                Span::styled(
                    format!("v{} ", env!("CARGO_PKG_VERSION")),
                    Style::default().fg(self.theme.border_subtle),
                ),
            ]);
            frame.render_widget(
                Paragraph::new(footer).alignment(Alignment::Left),
                footer_area,
            );
        } else if state.compact_effective {
            let layout_tree = self.build_compact_layout(state);
            self.render_recursive(frame, state, root_area, &layout_tree);
        } else {
            let mut layout_tree = self.theme.layout_tree.clone();
            if state.show_lyrics && !layout_has_lyrics(&layout_tree) {
                layout_tree = inject_lyrics_strip(layout_tree);
            }
            if state.show_ascii_art
                && let Some(lines) = self.theme.load_ascii_art()
                && !lines.is_empty()
            {
                let art_w = lines
                    .iter()
                    .map(|l| {
                        l.chars()
                            .map(|c| unicode_width::UnicodeWidthChar::width(c).unwrap_or(0) as u16)
                            .sum::<u16>()
                    })
                    .max()
                    .unwrap_or(0)
                    .saturating_add(2)
                    .clamp(10, 60);
                layout_tree = LayoutNode {
                    direction: Some(SerializableDirection::Horizontal),
                    constraints: Some(vec![
                        SerializableConstraint::Length(art_w),
                        SerializableConstraint::Fill(1),
                    ]),
                    widget: None,
                    children: Some(vec![
                        LayoutNode {
                            widget: Some(UiWidget::AsciiArt),
                            direction: None,
                            constraints: None,
                            children: None,
                        },
                        layout_tree,
                    ]),
                };
            }
            self.render_recursive(frame, state, root_area, &layout_tree);
        }

        self.render_jump_menu(frame, state, area);
        self.render_osd(frame, state, area);
        self.debug_overlay.render(frame, area);
    }
}

fn layout_has_lyrics(node: &LayoutNode) -> bool {
    if matches!(
        node.widget,
        Some(UiWidget::Lyrics | UiWidget::FullscreenLyrics)
    ) {
        return true;
    }
    node.children
        .as_deref()
        .is_some_and(|children| children.iter().any(layout_has_lyrics))
}

fn inject_lyrics_strip(mut root: LayoutNode) -> LayoutNode {
    let strip = LayoutNode {
        widget: Some(UiWidget::Lyrics),
        direction: None,
        constraints: None,
        children: None,
    };
    if root.direction == Some(SerializableDirection::Vertical)
        && let Some(children) = root.children.as_mut()
        && let Some(constraints) = root.constraints.as_mut()
        && children.len() >= 2
        && children.len() == constraints.len()
    {
        let insert_at = children.len() - 1;
        children.insert(insert_at, strip);
        constraints.insert(insert_at, SerializableConstraint::Length(3));
        return root;
    }
    LayoutNode {
        direction: Some(SerializableDirection::Vertical),
        constraints: Some(vec![
            SerializableConstraint::Fill(1),
            SerializableConstraint::Length(3),
        ]),
        widget: None,
        children: Some(vec![root, strip]),
    }
}
