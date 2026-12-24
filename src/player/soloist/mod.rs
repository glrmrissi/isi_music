pub mod binary;
pub mod capture;
pub mod process;
pub mod ws;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use tracing::{info, warn};

use crate::player::{PlayerNotification, QueuedTrack, RepeatMode};
use crate::spotify::RepeatState;
use crate::spotify::{SpotifyClient, TrackSummary};
use crate::ui::PlaybackState;
use crate::utils::lock::lock_or_recover;

use process::SoloistProcess;

#[derive(Default)]
struct SoloState {
    status: String,
    item_uri: String,
    title: String,
    artist: String,
    album: String,
    art_url: Option<String>,
    duration_ms: u64,
    progress_ms: u64,
    progress_at_ms: u64,
    volume: u8,
    shuffle: bool,
    repeat: RepeatState,
    logged_in: bool,
    context_uri: Option<String>,
    queue_uris: Vec<String>,
    current_index: Option<usize>,
    upcoming_len: usize,
    is_active: bool,
    volume_applied: bool,
    boot_pause_pending: bool,
    pending_target: Option<(String, std::time::Instant)>,
}

impl Clone for SoloState {
    fn clone(&self) -> Self {
        Self {
            status: self.status.clone(),
            item_uri: self.item_uri.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            art_url: self.art_url.clone(),
            duration_ms: self.duration_ms,
            progress_ms: self.progress_ms,
            progress_at_ms: self.progress_at_ms,
            volume: self.volume,
            shuffle: self.shuffle,
            repeat: self.repeat,
            logged_in: self.logged_in,
            context_uri: self.context_uri.clone(),
            queue_uris: self.queue_uris.clone(),
            current_index: self.current_index,
            upcoming_len: self.upcoming_len,
            is_active: self.is_active,
            volume_applied: self.volume_applied,
            boot_pause_pending: self.boot_pause_pending,
            pending_target: self.pending_target.clone(),
        }
    }
}

impl SoloState {
    /// Drop stale server-context events while a user-initiated playback start
    /// is in flight. Returns true when the event for `uri` must be ignored.
    fn pending_filters(&mut self, uri: &str) -> bool {
        let Some((target, at)) = &self.pending_target else {
            return false;
        };
        if at.elapsed() > std::time::Duration::from_secs(8) || uri == target {
            self.pending_target = None;
            return false;
        }
        !uri.is_empty()
    }

    fn pending_position_blocked(&mut self) -> bool {
        let Some((target, at)) = &self.pending_target else {
            return false;
        };
        if at.elapsed() > std::time::Duration::from_secs(8) || self.item_uri == *target {
            self.pending_target = None;
            return false;
        }
        true
    }
}

fn dig<'a>(v: &'a serde_json::Value, path: &[&str]) -> Option<&'a serde_json::Value> {
    let mut cur = v;
    for key in path {
        cur = cur.get(*key)?;
    }
    Some(cur)
}

fn dig_str<'a>(v: &'a serde_json::Value, path: &[&str]) -> Option<&'a str> {
    dig(v, path).and_then(|x| x.as_str())
}

fn dig_u64(v: &serde_json::Value, path: &[&str]) -> Option<u64> {
    dig(v, path).and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f as u64)))
}

fn dig_bool(v: &serde_json::Value, path: &[&str]) -> Option<bool> {
    dig(v, path).and_then(|x| x.as_bool())
}

fn dig_f64(v: &serde_json::Value, path: &[&str]) -> Option<f64> {
    dig(v, path).and_then(|x| x.as_f64())
}

fn update_from_item(st: &mut SoloState, item: &serde_json::Value) {
    if let Some(name) = dig_str(item, &["decorations", "identity", "name"]) {
        st.title = name.to_string();
    }
    if let Some(creators) = dig(item, &["decorations", "creators"]).and_then(|c| c.as_array()) {
        let names: Vec<&str> = creators
            .iter()
            .filter_map(|c| dig_str(c, &["entity", "decorations", "identity", "name"]))
            .collect();
        if !names.is_empty() {
            st.artist = names.join(", ");
        }
    }
    if let Some(album) = dig_str(
        item,
        &[
            "decorations",
            "parent",
            "entity",
            "decorations",
            "identity",
            "name",
        ],
    ) {
        st.album = album.to_string();
    }
    if let Some(covers) =
        dig(item, &["decorations", "visual_identity", "cover"]).and_then(|c| c.as_array())
    {
        let mut best: Option<(&str, u64)> = None;
        for c in covers {
            if let Some(url) = c.get("url").and_then(|u| u.as_str()) {
                let rank = match c.get("size").and_then(|s| s.as_str()) {
                    Some("xlarge") => 4,
                    Some("large") => 3,
                    Some("default") => 2,
                    Some("small") => 1,
                    _ => 0,
                };
                if best.is_none_or(|(_, r)| rank > r) {
                    best = Some((url, rank));
                }
            }
        }
        if let Some((url, _)) = best {
            st.art_url = Some(url.to_string());
        }
    }
    if let Some(dur) = dig_u64(item, &["decorations", "playback", "duration_ms"]) {
        st.duration_ms = dur;
    }
}

fn update_from_playback_state(st: &mut SoloState, v: &serde_json::Value) -> bool {
    let mut track_changed = false;
    if let Some(status) = v.get("status").and_then(|s| s.as_str()) {
        st.status = status.to_string();
    }
    if let Some(uri) = dig_str(v, &["item", "uri"])
        && uri != st.item_uri
    {
        if uri.is_empty() {
            st.item_uri.clear();
        } else {
            track_changed = !st.item_uri.is_empty();
            st.item_uri = uri.to_string();
        }
    }
    if let Some(item) = v.get("item") {
        update_from_item(st, item);
    }
    if let Some(pos) =
        dig_u64(v, &["position", "position_ms"]).or_else(|| dig_u64(v, &["position_ms"]))
    {
        st.progress_ms = pos;
        st.progress_at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
    }
    if let Some(vol) = dig_u64(v, &["volume", "volume"]).or_else(|| dig_u64(v, &["volume"])) {
        st.volume = vol.min(100) as u8;
    }
    if let Some(sh) = dig_bool(v, &["options", "shuffle"]).or_else(|| dig_bool(v, &["shuffle"])) {
        st.shuffle = sh;
    }
    if let Some(rep) = dig_str(v, &["options", "repeat"]) {
        st.repeat = match rep {
            "track" => RepeatState::Track,
            "context" => RepeatState::Context,
            _ => RepeatState::Off,
        };
    }
    if let Some(ctx) = dig_str(v, &["context", "uri"])
        && !ctx.is_empty()
    {
        st.context_uri = Some(ctx.to_string());
    }
    track_changed
}

fn reconcile_index(st: &mut SoloState, _prev_uri: &str) {
    if st.item_uri.is_empty() {
        return;
    }
    if let Some(pos) = st.queue_uris.iter().position(|u| *u == st.item_uri) {
        st.current_index = Some(pos);
    }
}

pub struct SoloistPlayer {
    proc: SoloistProcess,
    ws: ws::WsSender,
    state: Arc<Mutex<SoloState>>,
    events: tokio::sync::mpsc::UnboundedReceiver<PlayerNotification>,
    event_tx: tokio::sync::mpsc::UnboundedSender<PlayerNotification>,
    spotify: Arc<SpotifyClient>,
    device_name: String,
    device_id: Arc<Mutex<Option<String>>>,
    user_q: Vec<QueuedTrack>,
    dead_reported: bool,
    analyzer: Arc<crate::audio::audio_sink::SharedAnalyzerState>,
    capture: Option<capture::MonitorCapture>,
    playing_queued: Option<QueuedTrack>,
}

impl SoloistPlayer {
    pub async fn new(spotify: Arc<SpotifyClient>, device_name: &str) -> Result<Self> {
        let outcome = binary::ensure_binary(&spotify.http).await?;
        let path = match outcome {
            binary::EnsureOutcome::Ready(p)
            | binary::EnsureOutcome::Refreshed(p)
            | binary::EnsureOutcome::ReadyOffline(p) => p,
        };
        Self::new_with_binary(spotify, device_name, path).await
    }

    pub async fn new_with_binary(
        spotify: Arc<SpotifyClient>,
        device_name: &str,
        path: PathBuf,
    ) -> Result<Self> {
        if let Ok(key) = std::env::var("SOLOIST_API_KEY")
            && !key.trim().is_empty()
        {
            process::store_api_key(key.trim()).await?;
        }
        let proc = SoloistProcess::spawn(&path, device_name).await?;
        let (ws_tx, ws_rx) = ws::connect(proc.ws_port).await?;

        let state = Arc::new(Mutex::new(SoloState {
            volume: 80,
            boot_pause_pending: true,
            pending_target: None,
            ..SoloState::default()
        }));
        let (event_tx, events) = tokio::sync::mpsc::unbounded_channel();

        {
            let state = Arc::clone(&state);
            let event_tx = event_tx.clone();
            let ws_tx2 = ws_tx.clone();
            tokio::spawn(async move {
                Self::event_loop(ws_rx, state, event_tx, ws_tx2).await;
            });
        }

        for _ in 0..50 {
            if lock_or_recover(&state).logged_in {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        if !lock_or_recover(&state).logged_in {
            warn!("soloist not logged in after 5s; pairing may be required");
            let state2 = Arc::clone(&state);
            let event_tx2 = event_tx.clone();
            tokio::spawn(async move {
                loop {
                    if lock_or_recover(&state2).logged_in {
                        break;
                    }
                    let _ = event_tx2.send(PlayerNotification::PairingRequired);
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                }
            });
        }

        info!("SoloistPlayer ready");
        Ok(Self {
            proc,
            ws: ws_tx,
            state,
            events,
            event_tx,
            spotify,
            device_name: device_name.to_string(),
            device_id: Arc::new(Mutex::new(None)),
            user_q: Vec::new(),
            dead_reported: false,
            analyzer: Arc::new(crate::audio::audio_sink::SharedAnalyzerState::new()),
            capture: None,
            playing_queued: None,
        })
    }

    async fn event_loop(
        mut rx: ws::WsEventRx,
        state: Arc<Mutex<SoloState>>,
        event_tx: tokio::sync::mpsc::UnboundedSender<PlayerNotification>,
        ws_tx: ws::WsSender,
    ) {
        while let Some(evt) = rx.recv().await {
            let ty = evt.get("type").and_then(|t| t.as_str()).unwrap_or("");
            info!("soloist evt: {ty}");
            match ty {
                "playback_state" => {
                    if let Some(uri) = dig_str(&evt, &["item", "uri"]) {
                        let mut st = lock_or_recover(&state);
                        if st.pending_filters(uri) {
                            continue;
                        }
                    }
                    let (track_changed, became_playing, became_paused, ended, boot_pause) = {
                        let mut st = lock_or_recover(&state);
                        let was_playing = st.status == "playing";
                        let had_item = !st.item_uri.is_empty();
                        let prev_uri = st.item_uri.clone();
                        let changed = update_from_playback_state(&mut st, &evt);
                        if changed {
                            reconcile_index(&mut st, &prev_uri);
                        }
                        let mut boot_pause = false;
                        if st.boot_pause_pending && st.status == "playing" {
                            st.boot_pause_pending = false;
                            st.status = "paused".to_string();
                            boot_pause = true;
                        }
                        let now_playing = st.status == "playing";
                        let ended = had_item && st.item_uri.is_empty();
                        (
                            changed,
                            now_playing && !was_playing,
                            was_playing && !now_playing && st.status == "paused",
                            ended,
                            boot_pause,
                        )
                    };
                    if boot_pause {
                        ws::simple(&ws_tx, "pause");
                    }
                    if became_playing {
                        let _ = event_tx.send(PlayerNotification::Playing);
                    }
                    if became_paused {
                        let _ = event_tx.send(PlayerNotification::Paused);
                    }
                    if track_changed {
                        let _ = event_tx.send(PlayerNotification::TrackChanged);
                    }
                    if ended {
                        let _ = event_tx.send(PlayerNotification::TrackEnded);
                    }
                }
                "track_changed" => {
                    if let Some(uri) = dig_str(&evt, &["item", "uri"]) {
                        let mut st = lock_or_recover(&state);
                        if st.pending_filters(uri) {
                            continue;
                        }
                    }
                    let mut st = lock_or_recover(&state);
                    let prev_uri = st.item_uri.clone();
                    if let Some(item) = evt.get("item")
                        && let Some(uri) = item.get("uri").and_then(|u| u.as_str())
                        && !uri.is_empty()
                        && uri != st.item_uri
                    {
                        st.item_uri = uri.to_string();
                        st.progress_ms = 0;
                        st.progress_at_ms = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis() as u64)
                            .unwrap_or(0);
                        update_from_item(&mut st, item);
                        reconcile_index(&mut st, &prev_uri);
                        drop(st);
                        let _ = event_tx.send(PlayerNotification::TrackChanged);
                        continue;
                    }
                }
                "playback_changed" => {
                    let mut st = lock_or_recover(&state);
                    let was_active = st.status == "playing" || st.status == "buffering";
                    if let Some(status) = evt.get("status").and_then(|s| s.as_str()) {
                        st.status = status.to_string();
                    }
                    let now = st.status.clone();
                    let became_playing = now == "playing" && !was_active;
                    let became_paused = now == "paused" && was_active;
                    drop(st);
                    if became_playing {
                        let _ = event_tx.send(PlayerNotification::Playing);
                    }
                    if became_paused {
                        let _ = event_tx.send(PlayerNotification::Paused);
                    }
                }
                "position_sync" => {
                    let (became_playing, became_paused) = {
                        let mut st = lock_or_recover(&state);
                        if st.pending_position_blocked() {
                            continue;
                        }
                        if let Some(pos) = dig_u64(&evt, &["position", "position_ms"])
                            .or_else(|| dig_u64(&evt, &["position_ms"]))
                        {
                            st.progress_ms = pos;
                            st.progress_at_ms = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_millis() as u64)
                                .unwrap_or(0);
                        }
                        let mut became_playing = false;
                        let mut became_paused = false;
                        if let Some(speed) = dig_f64(&evt, &["position", "speed"]) {
                            if speed >= 1.0 && st.status != "playing" {
                                st.status = "playing".to_string();
                                became_playing = true;
                            } else if speed == 0.0 && st.status == "playing" {
                                st.status = "paused".to_string();
                                became_paused = true;
                            }
                        }
                        (became_playing, became_paused)
                    };
                    if became_playing {
                        let _ = event_tx.send(PlayerNotification::Playing);
                    }
                    if became_paused {
                        let _ = event_tx.send(PlayerNotification::Paused);
                    }
                }
                "volume_changed" => {
                    if let Some(vol) = dig_u64(&evt, &["volume"])
                        && let Ok(mut st) = state.lock()
                    {
                        st.volume = vol.min(100) as u8;
                    }
                }
                "queue_changed" => {
                    if let Ok(mut st) = state.lock()
                        && let Some(up) = evt.get("upcoming").and_then(|u| u.as_array())
                    {
                        st.upcoming_len = up.len();
                    }
                }
                "auth_state" => {
                    let logged = dig_bool(&evt, &["logged_in"]).unwrap_or(false)
                        || dig_str(&evt, &["state"]).is_some_and(|s| s == "logged_in");
                    if let Ok(mut st) = state.lock() {
                        st.logged_in = logged;
                    }
                }
                "error" => {
                    let msg = dig_str(&evt, &["message"]).unwrap_or("unknown error");
                    warn!("soloist api error: {msg}");
                }
                "device_changed" => {
                    let mut apply_vol = None;
                    if let Some(active) = dig_bool(&evt, &["is_active"])
                        && let Ok(mut st) = state.lock()
                    {
                        let became_active = active && !st.is_active;
                        st.is_active = active;
                        if became_active && !st.volume_applied {
                            st.volume_applied = true;
                            apply_vol = Some(st.volume);
                        }
                    }
                    if let Some(vol) = apply_vol {
                        let mut extra = serde_json::Map::new();
                        extra.insert("volume".into(), vol.into());
                        ws::send(&ws_tx, "set_volume", extra);
                    }
                }
                _ => {}
            }
        }
        warn!("soloist ws event stream ended");
        let _ = event_tx.send(PlayerNotification::SessionLost);
    }

    async fn find_device_id(http: &reqwest::Client, token: &str, name: &str) -> Option<String> {
        let resp = http
            .get("https://api.spotify.com/v1/me/player/devices")
            .bearer_auth(token)
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let body: serde_json::Value = resp.json().await.ok()?;
        body.get("devices")?
            .as_array()?
            .iter()
            .find(|d| d.get("name").and_then(|n| n.as_str()) == Some(name))
            .and_then(|d| d.get("id"))
            .and_then(|id| id.as_str())
            .map(|s| s.to_string())
    }

    fn play_uris_via_api(&self, uris: Vec<String>, start_index: usize) {
        {
            let mut st = lock_or_recover(&self.state);
            st.boot_pause_pending = false;
            if let Some(target) = uris.get(start_index) {
                st.pending_target = Some((target.clone(), std::time::Instant::now()));
            }
        }
        let spotify = Arc::clone(&self.spotify);
        let device_name = self.device_name.clone();
        let device_id_cache = Arc::clone(&self.device_id);
        tokio::spawn(async move {
            let Ok(token) = spotify.get_access_token().await else {
                warn!("soloist: no access token for playback start");
                return;
            };
            let Some(token) = token else {
                warn!("soloist: empty access token");
                return;
            };

            async fn resolve(
                http: &reqwest::Client,
                token: &str,
                device_name: &str,
                cache: &Arc<Mutex<Option<String>>>,
            ) -> Option<String> {
                if let Some(id) = lock_or_recover(cache).clone() {
                    return Some(id);
                }
                let mut found = None;
                for attempt in 0..10 {
                    found = SoloistPlayer::find_device_id(http, token, device_name).await;
                    if found.is_some() {
                        break;
                    }
                    if attempt < 9 {
                        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
                    }
                }
                if let Some(id) = &found {
                    *lock_or_recover(cache) = Some(id.clone());
                }
                found
            }

            let body = serde_json::json!({
                "uris": uris,
                "offset": { "position": start_index },
            });

            for attempt in 0..2 {
                let Some(device_id) =
                    resolve(&spotify.http, &token, &device_name, &device_id_cache).await
                else {
                    warn!("soloist: device '{device_name}' not found among connect devices");
                    return;
                };
                let resp = spotify
                    .http
                    .put(format!(
                        "https://api.spotify.com/v1/me/player/play?device_id={device_id}"
                    ))
                    .bearer_auth(&token)
                    .json(&body)
                    .send()
                    .await;
                match resp {
                    Ok(r) if r.status().is_success() || r.status().as_u16() == 204 => return,
                    Ok(r) => {
                        let code = r.status().as_u16();
                        if attempt == 0 && (code == 404 || code == 403) {
                            *lock_or_recover(&device_id_cache) = None;
                            continue;
                        }
                        warn!("soloist: play request failed with {}", r.status());
                        return;
                    }
                    Err(e) => {
                        warn!("soloist: play request error: {e}");
                        return;
                    }
                }
            }
        });
    }

    fn estimated_progress(&self, st: &SoloState) -> u64 {
        if st.status != "playing" {
            return st.progress_ms;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let elapsed = now.saturating_sub(st.progress_at_ms);
        let est = st.progress_ms + elapsed;
        if st.duration_ms > 0 {
            est.min(st.duration_ms)
        } else {
            est
        }
    }
}

impl crate::player::AudioPlayer for SoloistPlayer {
    fn set_queue(&mut self, uris: Vec<String>, start_index: usize) {
        let was_playing = {
            let mut st = lock_or_recover(&self.state);
            let playing = st.status == "playing";
            st.queue_uris = uris.clone();
            st.current_index = Some(start_index);
            playing
        };
        if was_playing {
            ws::simple(&self.ws, "pause");
        }
        self.play_uris_via_api(uris, start_index);
    }

    fn add_to_queue(
        &mut self,
        uri: String,
        name: String,
        artist: String,
        album: String,
        duration_ms: u64,
        cover_path: Option<PathBuf>,
    ) {
        self.user_q.push(QueuedTrack {
            uri: uri.clone(),
            name,
            artist,
            album,
            duration_ms,
            cover_path,
        });
        let mut extra = serde_json::Map::new();
        extra.insert("uri".into(), uri.into());
        ws::send(&self.ws, "add_to_queue", extra);
    }

    fn user_queue(&self) -> &[QueuedTrack] {
        &self.user_q
    }

    fn remove_from_user_queue(&mut self, index: usize) {
        if index < self.user_q.len() {
            self.user_q.remove(index);
        }
    }

    fn move_in_user_queue(&mut self, from: usize, to: usize) -> bool {
        if from >= self.user_q.len() || to >= self.user_q.len() || from == to {
            return false;
        }
        let item = self.user_q.remove(from);
        self.user_q.insert(to, item);
        true
    }

    fn clear_user_queue(&mut self) {
        self.user_q.clear();
    }

    fn take_playing_queued(&mut self) -> Option<QueuedTrack> {
        self.playing_queued.take()
    }

    fn play_from_user_queue(&mut self, index: usize) -> bool {
        if index >= self.user_q.len() {
            return false;
        }
        let qt = self.user_q.remove(index);
        {
            let mut st = lock_or_recover(&self.state);
            st.boot_pause_pending = false;
            st.pending_target = Some((qt.uri.clone(), std::time::Instant::now()));
        }
        let mut extra = serde_json::Map::new();
        extra.insert("uri".into(), qt.uri.clone().into());
        ws::send(&self.ws, "play", extra);
        self.playing_queued = Some(qt);
        true
    }

    fn play(&mut self) {
        lock_or_recover(&self.state).boot_pause_pending = false;
        ws::simple(&self.ws, "play");
    }

    fn pause(&mut self) {
        ws::simple(&self.ws, "pause");
    }

    fn lazy_restore(&self) -> bool {
        true
    }

    fn restore_queue_state(&mut self, uris: Vec<String>, start_index: usize) {
        let mut st = lock_or_recover(&self.state);
        st.queue_uris = uris;
        st.current_index = Some(start_index);
    }

    fn set_visualizer_enabled(&mut self, enabled: bool) {
        self.analyzer.set_enabled(enabled);
        if enabled && self.capture.is_none() {
            self.capture = self
                .analyzer
                .handle()
                .and_then(capture::MonitorCapture::spawn);
            if self.capture.is_none() {
                warn!("soloist: system audio capture unavailable, visualizer disabled");
            }
        } else if !enabled {
            self.capture = None;
        }
    }

    fn band_energies(&self) -> Option<Arc<Mutex<Vec<f32>>>> {
        if self.capture.is_some() {
            self.analyzer.band_energies()
        } else {
            None
        }
    }

    fn toggle(&mut self) {
        let playing = lock_or_recover(&self.state).status == "playing";
        if playing {
            self.pause();
        } else {
            self.play();
        }
    }

    fn next(&mut self) -> bool {
        let has_next = {
            let st = lock_or_recover(&self.state);
            match st.current_index {
                Some(i) => i + 1 < st.queue_uris.len() || st.upcoming_len > 0,
                None => st.upcoming_len > 0,
            }
        };
        if has_next {
            let mut st = lock_or_recover(&self.state);
            st.boot_pause_pending = false;
            st.pending_target = None;
            drop(st);
            ws::simple(&self.ws, "skip_next");
        }
        has_next
    }

    fn prev(&mut self) -> bool {
        let mut st = lock_or_recover(&self.state);
        st.boot_pause_pending = false;
        st.pending_target = None;
        drop(st);
        ws::simple(&self.ws, "skip_prev");
        true
    }

    fn play_at(&mut self, index: usize) {
        let uris = {
            let mut st = lock_or_recover(&self.state);
            if st.queue_uris.is_empty() || index >= st.queue_uris.len() {
                return;
            }
            st.current_index = Some(index);
            st.queue_uris.clone()
        };
        self.play_uris_via_api(uris, index);
    }

    fn seek(&self, position_ms: u32) {
        let mut extra = serde_json::Map::new();
        extra.insert("position_ms".into(), position_ms.into());
        ws::send(&self.ws, "seek", extra);
    }

    fn is_playing(&self) -> bool {
        lock_or_recover(&self.state).status == "playing"
    }

    fn volume(&self) -> u8 {
        lock_or_recover(&self.state).volume
    }

    fn shuffle(&self) -> bool {
        lock_or_recover(&self.state).shuffle
    }

    fn repeat(&self) -> RepeatMode {
        match lock_or_recover(&self.state).repeat {
            RepeatState::Off => RepeatMode::Off,
            RepeatState::Context => RepeatMode::Queue,
            RepeatState::Track => RepeatMode::Track,
        }
    }

    fn current_index(&self) -> Option<usize> {
        lock_or_recover(&self.state).current_index
    }

    fn current_track_summary(&self) -> Option<TrackSummary> {
        let st = lock_or_recover(&self.state).clone();
        if st.item_uri.is_empty() {
            return None;
        }
        Some(TrackSummary {
            uri: st.item_uri,
            name: st.title,
            artist: st.artist,
            album: st.album,
            duration_ms: st.duration_ms,
            cover_path: None,
            thumb_url: st.art_url,
            added_at: None,
        })
    }

    fn volume_up(&mut self) {
        let v = self.volume().saturating_add(5).min(100);
        self.set_volume(v);
    }

    fn volume_down(&mut self) {
        let v = self.volume().saturating_sub(5);
        self.set_volume(v);
    }

    fn set_volume(&mut self, volume: u8) {
        let mut extra = serde_json::Map::new();
        extra.insert("volume".into(), volume.min(100).into());
        ws::send(&self.ws, "set_volume", extra);
    }

    fn toggle_shuffle(&mut self) {
        let next = !self.shuffle();
        let mut extra = serde_json::Map::new();
        extra.insert("enabled".into(), next.into());
        ws::send(&self.ws, "set_shuffle", extra);
    }

    fn cycle_repeat(&mut self) {
        fn enabled(v: bool) -> serde_json::Map<String, serde_json::Value> {
            let mut m = serde_json::Map::new();
            m.insert("enabled".into(), v.into());
            m
        }
        let cur = lock_or_recover(&self.state).repeat;
        match cur {
            RepeatState::Off => {
                ws::send(&self.ws, "set_repeat_track", enabled(false));
                ws::send(&self.ws, "set_repeat_context", enabled(true));
            }
            RepeatState::Context => {
                ws::send(&self.ws, "set_repeat_context", enabled(false));
                ws::send(&self.ws, "set_repeat_track", enabled(true));
            }
            RepeatState::Track => {
                ws::send(&self.ws, "set_repeat_track", enabled(false));
                ws::send(&self.ws, "set_repeat_context", enabled(false));
            }
        }
    }

    fn try_recv_event(&mut self) -> Option<PlayerNotification> {
        if !self.proc.is_alive() && !self.dead_reported {
            self.dead_reported = true;
            let _ = self.event_tx.send(PlayerNotification::SessionLost);
        }
        self.events.try_recv().ok()
    }

    fn snapshot_queue(&self) -> (Vec<String>, Option<usize>) {
        let st = lock_or_recover(&self.state);
        (st.queue_uris.clone(), st.current_index)
    }

    fn snapshot_user_queue(&self) -> Vec<QueuedTrack> {
        self.user_q.clone()
    }

    fn current_playback_state(&self) -> Option<PlaybackState> {
        let st = lock_or_recover(&self.state).clone();
        if st.item_uri.is_empty() {
            return None;
        }
        let progress_ms = self.estimated_progress(&st);
        Some(PlaybackState {
            title: st.title,
            artist: st.artist,
            album: st.album,
            is_playing: st.status == "playing",
            shuffle: st.shuffle,
            repeat: st.repeat,
            progress_ms,
            duration_ms: st.duration_ms,
            volume: st.volume,
            art_url: st.art_url.clone(),
            cover_path: None,
            is_local: false,
            radio_mode: false,
            lyrics: None,
            lyrics_scroll: 0,
            lyrics_loading: false,
            waveform: None,
            context_uri: st.context_uri,
            ..PlaybackState::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn state() -> SoloState {
        SoloState {
            status: "paused".into(),
            item_uri: "spotify:track:old".into(),
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            art_url: None,
            duration_ms: 0,
            progress_ms: 0,
            progress_at_ms: 0,
            volume: 50,
            shuffle: false,
            repeat: RepeatState::Off,
            logged_in: true,
            context_uri: None,
            queue_uris: vec![],
            current_index: None,
            upcoming_len: 0,
            is_active: true,
            volume_applied: true,
            boot_pause_pending: false,
            pending_target: None,
        }
    }

    #[test]
    fn stale_context_events_filtered_while_pending() {
        let mut st = state();
        st.pending_target = Some(("spotify:track:new".into(), Instant::now()));
        assert!(st.pending_filters("spotify:track:old"));
        assert!(st.pending_filters("spotify:track:other"));
    }

    #[test]
    fn matching_target_clears_pending_and_passes() {
        let mut st = state();
        st.pending_target = Some(("spotify:track:new".into(), Instant::now()));
        assert!(!st.pending_filters("spotify:track:new"));
        assert!(st.pending_target.is_none());
        assert!(!st.pending_filters("spotify:track:old"));
    }

    #[test]
    fn expired_pending_passes_and_clears() {
        let mut st = state();
        st.pending_target = Some((
            "spotify:track:new".into(),
            Instant::now() - Duration::from_secs(10),
        ));
        assert!(!st.pending_filters("spotify:track:old"));
        assert!(st.pending_target.is_none());
    }

    #[test]
    fn empty_uri_events_pass_through() {
        let mut st = state();
        st.pending_target = Some(("spotify:track:new".into(), Instant::now()));
        assert!(!st.pending_filters(""));
        assert!(st.pending_target.is_some());
    }

    #[test]
    fn position_blocked_until_target_confirmed() {
        let mut st = state();
        st.pending_target = Some(("spotify:track:new".into(), Instant::now()));
        assert!(st.pending_position_blocked());
        st.item_uri = "spotify:track:new".into();
        assert!(!st.pending_position_blocked());
        assert!(st.pending_target.is_none());
    }

    #[test]
    fn no_pending_no_filtering() {
        let mut st = state();
        assert!(!st.pending_filters("spotify:track:anything"));
        assert!(!st.pending_position_blocked());
    }

    #[tokio::test]
    async fn position_sync_emits_playing_and_paused() {
        let st = Arc::new(Mutex::new(state()));
        let (ws_tx, _ws_rx) = tokio::sync::mpsc::unbounded_channel();
        let (evt_tx, evt_rx) = tokio::sync::mpsc::unbounded_channel();
        let (notif_tx, mut notif_rx) = tokio::sync::mpsc::unbounded_channel();
        let st_task = Arc::clone(&st);
        let handle = tokio::spawn(async move {
            SoloistPlayer::event_loop(evt_rx, st_task, notif_tx, ws_tx).await;
        });

        let _ = evt_tx.send(serde_json::json!({
            "type": "position_sync",
            "position": { "position_ms": 1000, "speed": 1.0 }
        }));
        let first = tokio::time::timeout(Duration::from_secs(2), notif_rx.recv())
            .await
            .expect("timeout waiting for Playing")
            .expect("channel closed");
        assert!(matches!(first, PlayerNotification::Playing));

        let _ = evt_tx.send(serde_json::json!({
            "type": "position_sync",
            "position": { "position_ms": 2000, "speed": 0.0 }
        }));
        let second = tokio::time::timeout(Duration::from_secs(2), notif_rx.recv())
            .await
            .expect("timeout waiting for Paused")
            .expect("channel closed");
        assert!(matches!(second, PlayerNotification::Paused));

        drop(evt_tx);
        let _ = handle.await;
    }
}
