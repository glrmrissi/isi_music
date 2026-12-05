use super::{ActiveContent, UiState};
use crate::ui::{Focus, LocalNode};

impl UiState {
    pub fn start_search(&mut self) {
        self.search_active = true;
        self.search_query.clear();
        self.pre_search_focus = Some(self.focus);
    }

    pub fn start_quick_search(&mut self) {
        self.quick_search_active = true;
        self.quick_search_query.clear();
    }

    pub fn cancel_search(&mut self) {
        self.search_active = false;
        self.search_query.clear();
        self.history_idx = None;
        self.search_results = None;
        let saved = self.pre_search_focus.take();
        if self.focus == Focus::Search {
            self.focus = saved.unwrap_or(Focus::Tracks);
        }
    }

    pub fn cancel_quick_search(&mut self) {
        self.quick_search_active = false;
        self.quick_search_query.clear();
        self.apply_quick_filter();
    }

    pub fn clear_quick_filter_keep_selection(&mut self) {
        self.quick_search_active = false;
        self.quick_search_query.clear();
        self.pre_filter_selection = None;
        self.apply_quick_filter();
    }

    pub fn search_push(&mut self, c: char) {
        self.search_query.push(c);
        self.history_idx = None;
    }

    pub fn quick_search_push(&mut self, c: char) {
        self.quick_search_query.push(c);
        self.apply_quick_filter();
    }

    pub fn search_pop(&mut self) {
        self.search_query.pop();
        self.history_idx = None;
    }

    pub fn quick_search_pop(&mut self) {
        self.quick_search_query.pop();
        self.apply_quick_filter();
    }

    pub fn apply_quick_filter(&mut self) {
        let query = self.quick_search_query.to_lowercase();
        if !query.is_empty() {
            self.last_filter = query.clone();
        }

        match self.active_content {
            ActiveContent::Tracks | ActiveContent::None => {
                if query.is_empty() {
                    self.rebuild_sort_indices();
                    if let Some(pre) = self.pre_filter_selection.take()
                        && let Some(pos) = self.sorted_track_indices.iter().position(|&x| x == pre)
                    {
                        self.track_list.select(Some(pos));
                    }
                    return;
                }
                let selected_real = self
                    .track_list
                    .selected()
                    .and_then(|i| self.sorted_track_indices.get(i).copied());
                if self.pre_filter_selection.is_none() {
                    self.pre_filter_selection = selected_real;
                }
                let mut scored: Vec<(usize, i64)> = (0..self.tracks.len())
                    .filter_map(|i| {
                        let t = self.tracks.get(i)?;
                        let score = [&t.name, &t.artist, &t.album]
                            .into_iter()
                            .filter_map(|s| crate::utils::fuzzy::fuzzy_score(s, &query))
                            .max()?;
                        Some((i, score))
                    })
                    .collect();
                scored.sort_by_key(|s| std::cmp::Reverse(s.1));
                self.sorted_track_indices = scored.into_iter().map(|(i, _)| i).collect();
                match selected_real
                    .and_then(|r| self.sorted_track_indices.iter().position(|&x| x == r))
                {
                    Some(p) => self.track_list.select(Some(p)),
                    None if self.sorted_track_indices.is_empty() => {
                        self.track_list.select(None);
                    }
                    None => self.track_list.select(Some(0)),
                }
            }
            ActiveContent::LocalFiles => {
                let selected_real = self
                    .local_tree_list
                    .selected()
                    .and_then(|i| self.sorted_track_indices.get(i).copied());
                if query.is_empty() {
                    self.sorted_track_indices = (0..self.local_tree.visible_len()).collect();
                    if let Some(pre) = self.pre_filter_selection.take()
                        && let Some(pos) = self.sorted_track_indices.iter().position(|&x| x == pre)
                    {
                        self.local_tree_list.select(Some(pos));
                        return;
                    }
                } else {
                    if self.pre_filter_selection.is_none() {
                        self.pre_filter_selection = selected_real;
                    }
                    let mut scored: Vec<(usize, i64)> = (0..self.local_tree.visible_len())
                        .filter_map(|vi| {
                            let node = self.local_tree.get_visible(vi)?;
                            let score = match node {
                                LocalNode::Folder { name, .. } => {
                                    crate::utils::fuzzy::fuzzy_score(name, &query)
                                }
                                LocalNode::Track { track, .. } => [
                                    crate::utils::fuzzy::fuzzy_score(&track.name, &query),
                                    crate::utils::fuzzy::fuzzy_score(&track.artist, &query),
                                ]
                                .into_iter()
                                .flatten()
                                .max(),
                            }?;
                            Some((vi, score))
                        })
                        .collect();
                    scored.sort_by_key(|s| std::cmp::Reverse(s.1));
                    self.sorted_track_indices = scored.into_iter().map(|(vi, _)| vi).collect();
                }
                match selected_real
                    .and_then(|r| self.sorted_track_indices.iter().position(|&x| x == r))
                {
                    Some(p) => self.local_tree_list.select(Some(p)),
                    None if self.sorted_track_indices.is_empty() => {
                        self.local_tree_list.select(None);
                    }
                    None => self.local_tree_list.select(Some(0)),
                }
            }
            _ => {}
        }
    }

    pub fn push_search_history(&mut self, query: &str) {
        if let Some(pos) = self.search_history.iter().position(|q| q == query) {
            self.search_history.remove(pos);
        }
        self.search_history.push_front(query.to_string());
        while self.search_history.len() > 20 {
            self.search_history.pop_back();
        }
        self.history_idx = None;
    }

    pub fn history_nav(&mut self, older: bool) {
        if self.search_history.is_empty() {
            return;
        }
        match self.history_idx {
            None => {
                if !older {
                    return;
                }
                self.history_stash = self.search_query.clone();
                self.history_idx = Some(0);
            }
            Some(i) if older => {
                if i + 1 < self.search_history.len() {
                    self.history_idx = Some(i + 1);
                }
            }
            Some(0) => {
                self.history_idx = None;
                self.search_query = self.history_stash.clone();
                return;
            }
            Some(i) => {
                self.history_idx = Some(i - 1);
            }
        }
        if let Some(i) = self.history_idx
            && let Some(q) = self.search_history.get(i)
        {
            self.search_query = q.clone();
        }
    }

    pub fn jump_filter_match(&mut self, forward: bool) -> bool {
        if self.last_filter.is_empty() {
            return false;
        }
        let query = self.last_filter.clone();
        match self.active_content {
            ActiveContent::Tracks | ActiveContent::None => {
                let len = self.sorted_track_indices.len();
                if len == 0 {
                    return false;
                }
                let start = self.track_list.selected().unwrap_or(0);
                for step in 1..=len {
                    let pos = if forward {
                        (start + step) % len
                    } else {
                        (start + len - (step % len)) % len
                    };
                    let Some(&idx) = self.sorted_track_indices.get(pos) else {
                        continue;
                    };
                    let hit = self.tracks.get(idx).is_some_and(|t| {
                        crate::utils::fuzzy::fuzzy_match(&t.name, &query)
                            || crate::utils::fuzzy::fuzzy_match(&t.artist, &query)
                            || crate::utils::fuzzy::fuzzy_match(&t.album, &query)
                    });
                    if hit {
                        self.track_list.select(Some(pos));
                        return true;
                    }
                }
                false
            }
            ActiveContent::LocalFiles => {
                let len = self.sorted_track_indices.len();
                if len == 0 {
                    return false;
                }
                let start = self.local_tree_list.selected().unwrap_or(0);
                for step in 1..=len {
                    let pos = if forward {
                        (start + step) % len
                    } else {
                        (start + len - (step % len)) % len
                    };
                    let Some(&vi) = self.sorted_track_indices.get(pos) else {
                        continue;
                    };
                    let hit = self
                        .local_tree
                        .get_visible(vi)
                        .is_some_and(|node| match node {
                            LocalNode::Folder { name, .. } => {
                                crate::utils::fuzzy::fuzzy_match(name, &query)
                            }
                            LocalNode::Track { track, .. } => {
                                crate::utils::fuzzy::fuzzy_match(&track.name, &query)
                                    || crate::utils::fuzzy::fuzzy_match(&track.artist, &query)
                            }
                        });
                    if hit {
                        self.local_tree_list.select(Some(pos));
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }
}
