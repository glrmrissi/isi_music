use crate::utils::theme::UiWidget;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{List, ListItem, ListState, Paragraph},
};
#[cfg(feature = "album-art")]
use ratatui_image::protocol::StatefulProtocol;

use super::{Ui, UiState};

impl Ui {
    pub fn render_now_playing_widget(&self, frame: &mut Frame, state: &mut UiState, area: Rect) {
        if area.width < 10 || area.height < 5 {
            return;
        }

        #[cfg(feature = "album-art")]
        let info_area = if state.show_album_art {
            let art_size = area.height.min(18).min(area.width / 4).max(12);
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Length(art_size),
                    Constraint::Length(3),
                    Constraint::Min(0),
                ])
                .split(area);

            let art_area = cols[0];
            if let Some(art) = &mut state.album_art
                && let Some(img_state) = &mut art.image_state
            {
                frame.render_stateful_widget(
                    ratatui_image::StatefulImage::<StatefulProtocol>::default(),
                    art_area,
                    img_state,
                );
            }
            cols[2]
        } else {
            area
        };

        #[cfg(not(feature = "album-art"))]
        let info_area = area;

        let info_grid = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(2),
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Min(0),
            ])
            .split(info_area);

        let title_area = info_grid[0];
        let artist_area = info_grid[1];
        let album_area = info_grid[2];
        let progress_area = info_grid[4];
        state.store_widget_rect(UiWidget::Progress, progress_area);

        let pb = &state.playback;

        frame.render_widget(
            Paragraph::new(vec![Line::from(Span::styled(
                pb.title.as_str(),
                Style::default()
                    .fg(self.theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            ))]),
            title_area,
        );

        frame.render_widget(
            Paragraph::new(vec![Line::from(vec![
                Span::styled(
                    "Artist  ",
                    Style::default()
                        .fg(self.theme.text_secondary)
                        .add_modifier(Modifier::DIM),
                ),
                Span::styled(
                    pb.artist.as_str(),
                    Style::default().fg(self.theme.text_primary),
                ),
            ])]),
            artist_area,
        );

        let album_split = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(0), Constraint::Length(12)])
            .split(album_area);

        frame.render_widget(
            Paragraph::new(vec![Line::from(vec![
                Span::styled(
                    "Album   ",
                    Style::default()
                        .fg(self.theme.text_secondary)
                        .add_modifier(Modifier::DIM),
                ),
                Span::styled(
                    pb.album.as_str(),
                    Style::default().fg(self.theme.text_primary),
                ),
            ])]),
            album_split[0],
        );

        frame.render_widget(
            Paragraph::new(vec![Line::from(vec![Span::styled(
                format!(" Vol: {}% ", pb.volume),
                Style::default().fg(self.theme.text_secondary),
            )])])
            .alignment(ratatui::layout::Alignment::Right),
            album_split[1],
        );

        self.render_progress(frame, &state.playback, progress_area);
    }

    pub fn render_add_to_playlist(&self, frame: &mut Frame, state: &mut UiState, area: Rect) {
        let block = self.build_panel_block(UiWidget::MainContent, true, "Add to Playlist");

        let mut items: Vec<ListItem> = state
            .add_to_playlist_entries
            .iter()
            .map(|e| {
                ListItem::new(Line::from(vec![
                    Span::raw(format!(" {} ", e.name)),
                    Span::styled(
                        format!("({})", e.total_tracks),
                        Style::default().fg(self.theme.text_secondary),
                    ),
                ]))
            })
            .collect();

        items.push(ListItem::new(Line::from(vec![Span::styled(
            " + Create new playlist",
            Style::default()
                .fg(self.theme.accent_color)
                .add_modifier(Modifier::BOLD),
        )])));

        let list = List::new(items)
            .block(block)
            .highlight_style(
                Style::default()
                    .bg(self.theme.highlight_bg)
                    .fg(self.theme.primary)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol(self.theme.highlight_symbol.as_str());

        frame.render_stateful_widget(list, area, &mut state.add_to_playlist_list);
    }

    pub fn render_confirm(&self, frame: &mut Frame, state: &mut UiState, area: Rect) {
        let Some(dialog) = state.confirm.as_ref() else {
            return;
        };

        let block = self.build_panel_block(UiWidget::MainContent, true, &dialog.title);

        let selected = Style::default()
            .fg(self.theme.accent_color)
            .add_modifier(Modifier::BOLD);
        let normal = Style::default().fg(self.theme.text_primary);
        let (yes_style, no_style) = if dialog.yes_selected {
            (selected, normal)
        } else {
            (normal, selected)
        };

        let items = vec![
            ListItem::new(Line::from(Span::styled("  Yes (y)", yes_style))),
            ListItem::new(Line::from(Span::styled("  No (n)", no_style))),
            ListItem::new(Line::from("")),
            ListItem::new(Line::from(Span::styled(
                "  Arrows/j/k select - Enter confirm - Esc cancel",
                Style::default().fg(self.theme.text_secondary),
            ))),
        ];

        let list = List::new(items)
            .block(block)
            .highlight_style(
                Style::default()
                    .bg(self.theme.highlight_bg)
                    .fg(self.theme.primary)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol(self.theme.highlight_symbol.as_str());

        let mut list_state = ListState::default();
        list_state.select(Some(if dialog.yes_selected { 0 } else { 1 }));

        frame.render_stateful_widget(list, area, &mut list_state);
    }

    pub fn render_jump_menu(&self, frame: &mut Frame, state: &mut UiState, area: Rect) {
        let Some(menu) = state.jump_menu.as_ref() else {
            return;
        };

        const MAX_TRACK: usize = 42;
        let track_w = menu.track_name.chars().count().min(MAX_TRACK);
        let options_w = " Artist ".len() + 4 + " Album ".len() + 2;
        let width = ((track_w + 4).max(options_w + 2) as u16)
            .clamp(24, 48)
            .min(area.width);
        let height = 4;
        if area.width < width + 2 || area.height < height + 2 {
            return;
        }
        let rect = Rect {
            x: area.x + area.width - width - 2,
            y: area.y + 1,
            width,
            height,
        };

        frame.render_widget(ratatui::widgets::Clear, rect);
        let block = ratatui::widgets::Block::default()
            .borders(ratatui::widgets::Borders::ALL)
            .border_style(Style::default().fg(self.theme.accent_color))
            .title(" Jump to ")
            .title_style(
                Style::default()
                    .fg(self.theme.accent_color)
                    .add_modifier(Modifier::BOLD),
            )
            .style(Style::default().bg(self.theme.background));

        let inner = width.saturating_sub(4) as usize;
        let truncated: String = menu.track_name.chars().take(inner.max(1)).collect();
        let track_line = Line::from(Span::styled(
            format!(" {truncated}"),
            Style::default().fg(self.theme.text_secondary),
        ));

        let pill_selected = Style::default()
            .fg(self.theme.primary)
            .bg(self.theme.accent_color)
            .add_modifier(Modifier::BOLD);
        let pill_normal = Style::default().fg(self.theme.text_secondary);
        let (artist_style, album_style) = if menu.album_selected {
            (pill_normal, pill_selected)
        } else {
            (pill_selected, pill_normal)
        };

        let options_line = Line::from(vec![
            Span::raw(" "),
            Span::styled(" Artist ", artist_style),
            Span::raw("    "),
            Span::styled(" Album ", album_style),
        ]);

        let paragraph =
            ratatui::widgets::Paragraph::new(vec![track_line, options_line]).block(block);
        frame.render_widget(paragraph, rect);
    }

    pub fn render_command_palette(&self, frame: &mut Frame, state: &mut UiState, area: Rect) {
        let block = self.build_panel_block(UiWidget::MainContent, true, "Commands");
        let filtered = crate::ui::palette::filter_entries(&state.command_buffer);
        let entries = crate::ui::palette::entries();

        let mut items: Vec<ListItem> = Vec::new();
        let mut last_cat = "";
        for (idx, _) in filtered.iter() {
            let e = &entries[*idx];
            if e.category != last_cat {
                last_cat = e.category;
                items.push(ListItem::new(Line::from(Span::styled(
                    format!(" {}", e.category),
                    Style::default()
                        .fg(self.theme.text_secondary)
                        .add_modifier(Modifier::BOLD),
                ))));
            }
            let hint = state.palette_hints.get(*idx).cloned().unwrap_or_default();
            let title = format!("  {} ", e.title);
            let detail = if e.detail.is_empty() {
                String::new()
            } else {
                format!(" - {}", e.detail)
            };
            let width = area.width.saturating_sub(4) as usize;
            let left_len = title.chars().count() + detail.chars().count();
            let pad = width.saturating_sub(left_len + hint.chars().count());
            let mut spans = vec![
                Span::styled(title, Style::default().fg(self.theme.text_primary)),
                Span::styled(detail, Style::default().fg(self.theme.text_secondary)),
            ];
            if !hint.is_empty() {
                spans.push(Span::raw(" ".repeat(pad)));
                spans.push(Span::styled(
                    format!("{hint} "),
                    Style::default().fg(self.theme.accent_color),
                ));
            }
            items.push(ListItem::new(Line::from(spans)));
        }

        if items.is_empty() {
            items.push(ListItem::new(Line::from(Span::styled(
                "  No matching command",
                Style::default().fg(self.theme.text_secondary),
            ))));
        }

        let list = List::new(items)
            .block(block)
            .highlight_style(
                Style::default()
                    .bg(self.theme.highlight_bg)
                    .fg(self.theme.primary)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol(self.theme.highlight_symbol.as_str());

        let mut list_state = ListState::default();
        if !filtered.is_empty() {
            let headers_before = count_headers_before(&filtered, entries, state.palette_selected);
            list_state.select(Some(state.palette_selected + headers_before));
        }

        frame.render_stateful_widget(list, area, &mut list_state);
    }

    pub fn render_help_overlay(&self, frame: &mut Frame, state: &mut UiState, area: Rect) {
        let block = self.build_panel_block(UiWidget::MainContent, true, "Keybinds");

        let mut lines: Vec<Line> = Vec::new();
        for (cat, entries) in &state.help_lines {
            lines.push(Line::from(Span::styled(
                format!(" {cat}"),
                Style::default()
                    .fg(self.theme.accent_color)
                    .add_modifier(Modifier::BOLD),
            )));
            for entry in entries {
                lines.push(Line::from(vec![
                    Span::raw("  "),
                    Span::styled(entry.clone(), Style::default().fg(self.theme.text_primary)),
                ]));
            }
            lines.push(Line::from(""));
        }
        lines.push(Line::from(Span::styled(
            " j/k scroll - Esc/q/? close",
            Style::default().fg(self.theme.text_secondary),
        )));

        let total = lines.len();
        let view_h = area.height.saturating_sub(2) as usize;
        let max_scroll = total.saturating_sub(view_h);
        let scroll = state.help_scroll.min(max_scroll);
        let visible: Vec<Line> = lines.into_iter().skip(scroll).collect();

        frame.render_widget(Paragraph::new(visible).block(block), area);
    }

    pub fn render_osd(&self, frame: &mut Frame, state: &UiState, area: Rect) {
        let Some(osd) = &state.osd else {
            return;
        };
        const BAR_WIDTH: usize = 16;
        let text_w = osd
            .detail
            .as_ref()
            .map(|d| d.chars().count())
            .unwrap_or(0)
            .max(osd.text.chars().count()) as u16;
        let bar_w = if osd.bar.is_some() {
            (BAR_WIDTH + 5) as u16
        } else {
            0
        };
        let width = (text_w.max(bar_w) + 4).clamp(14, 50).min(area.width);
        let height = 3 + osd.bar.is_some() as u16 + osd.detail.is_some() as u16;
        if area.width < width + 2 || area.height < height + 2 {
            return;
        }
        let rect = Rect {
            x: area.x + area.width - width - 2,
            y: area.y + 1,
            width,
            height,
        };

        frame.render_widget(ratatui::widgets::Clear, rect);
        let block = ratatui::widgets::Block::default()
            .borders(ratatui::widgets::Borders::ALL)
            .border_style(Style::default().fg(self.theme.accent_color))
            .style(Style::default().bg(self.theme.background));

        let mut lines = vec![Line::from(Span::styled(
            format!(" {}", osd.text),
            Style::default()
                .fg(self.theme.text_primary)
                .add_modifier(Modifier::BOLD),
        ))];
        if let Some((value, max)) = osd.bar {
            const PARTIALS: [char; 7] = ['▏', '▎', '▍', '▌', '▋', '▊', '▉'];
            let frac = if max == 0 {
                0.0
            } else {
                (value as f64 / max as f64).clamp(0.0, 1.0)
            };
            let eighths = (frac * BAR_WIDTH as f64 * 8.0).round() as usize;
            let full_cells = (eighths / 8).min(BAR_WIDTH);
            let rem = if full_cells >= BAR_WIDTH {
                0
            } else {
                eighths % 8
            };
            let empty_cells = BAR_WIDTH - full_cells - usize::from(rem > 0);

            let mut spans = vec![Span::raw(" ".to_string())];
            if full_cells > 0 {
                spans.push(Span::styled(
                    "█".repeat(full_cells),
                    Style::default().fg(self.theme.accent_color),
                ));
            }
            if rem > 0 {
                spans.push(Span::styled(
                    PARTIALS[rem - 1].to_string(),
                    Style::default().fg(self.theme.accent_color),
                ));
            }
            if empty_cells > 0 {
                spans.push(Span::styled(
                    "░".repeat(empty_cells),
                    Style::default().fg(self.theme.border_subtle),
                ));
            }
            spans.push(Span::styled(
                format!(" {value}%"),
                Style::default().fg(self.theme.text_primary),
            ));
            lines.push(Line::from(spans));
        }
        if let Some(detail) = &osd.detail {
            lines.push(Line::from(Span::styled(
                format!(" {detail}"),
                Style::default().fg(self.theme.text_secondary),
            )));
        }

        frame.render_widget(Paragraph::new(lines).block(block), rect);
    }
}

fn count_headers_before(
    filtered: &[(usize, i64)],
    entries: &[crate::ui::palette::PaletteEntry],
    selected: usize,
) -> usize {
    let mut headers: usize = 0;
    let mut last_cat = "";
    for (pos, (idx, _)) in filtered.iter().enumerate() {
        if pos > selected {
            break;
        }
        let cat = entries[*idx].category;
        if cat != last_cat {
            last_cat = cat;
            headers += 1;
        }
    }
    headers
}
