mod dispatch;
mod dispatch_helpers;
mod enter;
mod enter_search;
mod key;
mod mouse;
mod navigation;
mod playback;
mod playlist_cmds;
mod search;

/// Map a mouse click (cx, cy) to a list item index, given the widget's outer
/// rect (including borders) and the list's scroll offset. Returns None if the
/// click is on the border or outside the list items.
fn click_to_list_index(
    rect: &ratatui::layout::Rect,
    cx: u16,
    cy: u16,
    total: usize,
    scroll_offset: usize,
    insets: (u16, u16),
) -> Option<usize> {
    if total == 0 {
        return None;
    }
    let (top, bottom) = insets;
    let inner_y = rect.y + top;
    let inner_h = rect.height.saturating_sub(top + bottom) as usize;

    if inner_h == 0 {
        return None;
    }
    if cy < inner_y || cy >= inner_y + inner_h as u16 {
        return None;
    }
    let _ = cx;

    let visible_row = (cy - inner_y) as usize;
    let global_index = scroll_offset + visible_row;
    if global_index >= total {
        return None;
    }
    Some(global_index)
}

/// Format milliseconds as MM:SS for the seek status message.
pub(crate) fn fmt_seek(ms: u64) -> String {
    let secs = ms / 1000;
    let m = secs / 60;
    let s = secs % 60;
    format!("{m:02}:{s:02}")
}

impl crate::App {
    pub(super) fn list_insets(&self, widget: crate::utils::theme::UiWidget) -> (u16, u16) {
        if self.state.compact_effective {
            (0, 0)
        } else {
            self.ui.list_insets(widget)
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/app/handlers.rs"]
mod tests;
