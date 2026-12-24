use crate::keybinds::Action;

pub struct PaletteEntry {
    pub title: &'static str,
    pub category: &'static str,
    pub detail: &'static str,
    pub action: Option<Action>,
    pub prefix: Option<&'static str>,
}

const PLAYBACK: &str = "Playback";
const NAV: &str = "Navigation";
const UI: &str = "Interface";
const CMD: &str = "Commands";

pub fn entries() -> &'static [PaletteEntry] {
    use Action::*;
    &[
        PaletteEntry {
            title: "Play / Pause",
            category: PLAYBACK,
            detail: "Toggle playback",
            action: Some(PlayPause),
            prefix: None,
        },
        PaletteEntry {
            title: "Next track",
            category: PLAYBACK,
            detail: "Skip forward",
            action: Some(NextTrack),
            prefix: None,
        },
        PaletteEntry {
            title: "Previous track",
            category: PLAYBACK,
            detail: "Skip backward",
            action: Some(PrevTrack),
            prefix: None,
        },
        PaletteEntry {
            title: "Volume up",
            category: PLAYBACK,
            detail: "",
            action: Some(VolumeUp),
            prefix: None,
        },
        PaletteEntry {
            title: "Volume down",
            category: PLAYBACK,
            detail: "",
            action: Some(VolumeDown),
            prefix: None,
        },
        PaletteEntry {
            title: "Seek forward",
            category: PLAYBACK,
            detail: "+5s, accelerates when held",
            action: Some(SeekForward),
            prefix: None,
        },
        PaletteEntry {
            title: "Seek backward",
            category: PLAYBACK,
            detail: "-5s, accelerates when held",
            action: Some(SeekBackward),
            prefix: None,
        },
        PaletteEntry {
            title: "Toggle shuffle",
            category: PLAYBACK,
            detail: "",
            action: Some(ToggleShuffle),
            prefix: None,
        },
        PaletteEntry {
            title: "Cycle repeat mode",
            category: PLAYBACK,
            detail: "off > all > one",
            action: Some(CycleRepeat),
            prefix: None,
        },
        PaletteEntry {
            title: "Toggle radio",
            category: PLAYBACK,
            detail: "Auto-refill queue with similar tracks",
            action: Some(ToggleRadio),
            prefix: None,
        },
        PaletteEntry {
            title: "Get recommendations",
            category: PLAYBACK,
            detail: "Based on current track",
            action: Some(GetRecommendations),
            prefix: None,
        },
        PaletteEntry {
            title: "Like / unlike track",
            category: PLAYBACK,
            detail: "Current selection or playing",
            action: Some(LikeTrack),
            prefix: None,
        },
        PaletteEntry {
            title: "Add to queue",
            category: PLAYBACK,
            detail: "Selected track",
            action: Some(AddToQueue),
            prefix: None,
        },
        PaletteEntry {
            title: "Remove from queue",
            category: PLAYBACK,
            detail: "Selected queue entry",
            action: Some(RemoveFromQueue),
            prefix: None,
        },
        PaletteEntry {
            title: "Move queue item up",
            category: PLAYBACK,
            detail: "Reorder selected queue item",
            action: Some(QueueMoveUp),
            prefix: None,
        },
        PaletteEntry {
            title: "Move queue item down",
            category: PLAYBACK,
            detail: "Reorder selected queue item",
            action: Some(QueueMoveDown),
            prefix: None,
        },
        PaletteEntry {
            title: "Clear queue",
            category: PLAYBACK,
            detail: "Remove all queued items",
            action: Some(QueueClear),
            prefix: None,
        },
        PaletteEntry {
            title: "Save queue as playlist",
            category: PLAYBACK,
            detail: "Spotify playlist and/or local .m3u",
            action: Some(QueueSave),
            prefix: None,
        },
        PaletteEntry {
            title: "Set loop point A",
            category: PLAYBACK,
            detail: "Start of A-B loop",
            action: Some(LoopSetA),
            prefix: None,
        },
        PaletteEntry {
            title: "Set loop point B",
            category: PLAYBACK,
            detail: "End of A-B loop",
            action: Some(LoopSetB),
            prefix: None,
        },
        PaletteEntry {
            title: "Clear A-B loop",
            category: PLAYBACK,
            detail: "Disable segment looping",
            action: Some(LoopClear),
            prefix: None,
        },
        PaletteEntry {
            title: "Playback speed up",
            category: PLAYBACK,
            detail: "Local audio (+0.1x)",
            action: Some(SpeedUp),
            prefix: None,
        },
        PaletteEntry {
            title: "Playback speed down",
            category: PLAYBACK,
            detail: "Local audio (-0.1x)",
            action: Some(SpeedDown),
            prefix: None,
        },
        PaletteEntry {
            title: "Reset playback speed",
            category: PLAYBACK,
            detail: "Local audio (1.0x)",
            action: Some(SpeedReset),
            prefix: None,
        },
        PaletteEntry {
            title: "Jump to artist / album",
            category: NAV,
            detail: "Open menu for selected or playing track",
            action: Some(JumpToArtistAlbum),
            prefix: None,
        },
        PaletteEntry {
            title: "Jump to playing",
            category: NAV,
            detail: "Reveal the playing track",
            action: Some(JumpToPlaying),
            prefix: None,
        },
        PaletteEntry {
            title: "Search",
            category: NAV,
            detail: "Full Spotify search",
            action: Some(Search),
            prefix: None,
        },
        PaletteEntry {
            title: "Filter current list",
            category: NAV,
            detail: "Fuzzy filter visible tracks",
            action: Some(QuickSearch),
            prefix: None,
        },
        PaletteEntry {
            title: "Focus library",
            category: NAV,
            detail: "",
            action: Some(FocusLibrary),
            prefix: None,
        },
        PaletteEntry {
            title: "Focus playlists",
            category: NAV,
            detail: "",
            action: Some(FocusPlaylists),
            prefix: None,
        },
        PaletteEntry {
            title: "Focus tracks",
            category: NAV,
            detail: "",
            action: Some(FocusTracks),
            prefix: None,
        },
        PaletteEntry {
            title: "Focus queue",
            category: NAV,
            detail: "",
            action: Some(FocusQueue),
            prefix: None,
        },
        PaletteEntry {
            title: "Toggle visualizer",
            category: UI,
            detail: "",
            action: Some(ToggleVisualizer),
            prefix: None,
        },
        PaletteEntry {
            title: "Toggle lyrics",
            category: UI,
            detail: "",
            action: Some(ToggleLyrics),
            prefix: None,
        },
        PaletteEntry {
            title: "Toggle compact mode",
            category: UI,
            detail: "",
            action: Some(ToggleCompact),
            prefix: None,
        },
        PaletteEntry {
            title: "Toggle fullscreen player",
            category: UI,
            detail: "",
            action: Some(ToggleFullscreen),
            prefix: None,
        },
        PaletteEntry {
            title: "Toggle breadcrumb",
            category: UI,
            detail: "",
            action: Some(ToggleBreadcrumb),
            prefix: None,
        },
        PaletteEntry {
            title: "Toggle debug overlay",
            category: UI,
            detail: "",
            action: Some(ToggleDebug),
            prefix: None,
        },
        PaletteEntry {
            title: "Open settings",
            category: UI,
            detail: "",
            action: Some(OptionsPanel),
            prefix: None,
        },
        PaletteEntry {
            title: "Copy track link",
            category: UI,
            detail: "Share URL of current track",
            action: Some(CopyTrackLink),
            prefix: None,
        },
        PaletteEntry {
            title: "Keybind cheatsheet",
            category: UI,
            detail: "All keys for the current context",
            action: Some(Help),
            prefix: None,
        },
        PaletteEntry {
            title: "Open Spotify URI or link",
            category: CMD,
            detail: "Paste a spotify: URI or open.spotify.com link",
            action: None,
            prefix: Some("play "),
        },
        PaletteEntry {
            title: "Create playlist",
            category: CMD,
            detail: "Type the new playlist name",
            action: None,
            prefix: Some("newplaylist "),
        },
        PaletteEntry {
            title: "Add current track to playlist",
            category: CMD,
            detail: "Type the playlist name",
            action: None,
            prefix: Some("ap "),
        },
        PaletteEntry {
            title: "Sort tracks",
            category: UI,
            detail: "Cycle sort order",
            action: Some(SortTracks),
            prefix: None,
        },
        PaletteEntry {
            title: "Quit",
            category: CMD,
            detail: "Exit isi-music",
            action: Some(Quit),
            prefix: None,
        },
    ]
}

pub fn filter_entries(query: &str) -> Vec<(usize, i64)> {
    let q = query.trim().to_lowercase();
    let entries = entries();
    if q.is_empty() {
        return (0..entries.len()).map(|i| (i, 0)).collect();
    }
    let mut scored: Vec<(usize, i64)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let hay = format!("{} {}", e.title, e.category).to_lowercase();
            crate::utils::fuzzy::fuzzy_score(&hay, &q).map(|s| (i, s))
        })
        .collect();
    scored.sort_by_key(|s| std::cmp::Reverse(s.1));
    scored
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_query_returns_all_entries_in_order() {
        let filtered = filter_entries("");
        assert_eq!(filtered.len(), entries().len());
        assert_eq!(filtered[0].0, 0);
    }

    #[test]
    fn volume_query_matches_volume_entries() {
        let filtered = filter_entries("volume");
        assert!(!filtered.is_empty());
        let titles: Vec<&str> = filtered
            .iter()
            .take(2)
            .map(|(i, _)| entries()[*i].title)
            .collect();
        assert!(titles.contains(&"Volume up"));
        assert!(titles.contains(&"Volume down"));
    }

    #[test]
    fn garbage_query_returns_nothing() {
        let filtered = filter_entries("zxqwkj");
        assert!(filtered.is_empty());
    }

    #[test]
    fn quit_is_findable() {
        let filtered = filter_entries("quit");
        assert!(filtered.iter().any(|(i, _)| entries()[*i].title == "Quit"));
    }
}
