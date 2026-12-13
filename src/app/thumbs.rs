#![cfg(feature = "album-art")]

use std::path::PathBuf;

use image::DynamicImage;

use crate::App;

pub fn thumb_disk_path(url: &str) -> Option<PathBuf> {
    let dir = dirs::cache_dir()?.join("isi-music").join("thumbs");
    Some(dir.join(format!("{:x}", md5::compute(url.as_bytes()))))
}

pub async fn load_thumb(http: &reqwest::Client, url: &str) -> Option<DynamicImage> {
    let path = thumb_disk_path(url);
    let mut bytes = None;
    if let Some(p) = &path
        && let Ok(b) = tokio::fs::read(p).await
    {
        bytes = Some(b);
    }
    if bytes.is_none() {
        const MAX_THUMB_BYTES: u64 = 4 * 1024 * 1024;
        let resp = http.get(url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        if resp.content_length().is_some_and(|l| l > MAX_THUMB_BYTES) {
            return None;
        }
        let b = resp.bytes().await.ok()?.to_vec();
        if b.len() as u64 > MAX_THUMB_BYTES {
            return None;
        }
        if let Some(p) = &path {
            if let Some(parent) = p.parent() {
                let _ = tokio::fs::create_dir_all(parent).await;
            }
            let _ = tokio::fs::write(p, &b).await;
        }
        bytes = Some(b);
    }
    image::load_from_memory(&bytes?).ok()
}

impl App {
    pub(crate) fn maintain_track_thumbs(&mut self) {
        let mut arrived = false;
        while let Ok((url, result)) = self.thumb_rx.try_recv() {
            self.thumb_inflight.remove(&url);
            match result {
                Some(img) => {
                    const PROTO_CAP: usize = 600;
                    if self.state.thumb_protocols.len() >= PROTO_CAP {
                        self.state.thumb_protocols.clear();
                    }
                    let img = img.thumbnail(32, 32);
                    let proto = self.picker.new_resize_protocol(img);
                    self.state.thumb_protocols.insert(url, proto);
                    arrived = true;
                }
                None => {
                    const FAIL_CAP: usize = 1000;
                    if self.thumb_failed.len() >= FAIL_CAP {
                        self.thumb_failed.clear();
                    }
                    self.thumb_failed.insert(url);
                }
            }
        }
        if arrived {
            self.needs_redraw = true;
        }

        if !self.state.show_track_thumbs {
            return;
        }
        if self.state.active_content != crate::ui::ActiveContent::Tracks {
            return;
        }
        let total = self.state.sorted_track_indices.len();
        if total == 0 {
            return;
        }
        let offset = self.state.track_list.offset();
        let mut want: Vec<String> = Vec::new();
        for di in offset..(offset + 60).min(total) {
            let real = self.state.sorted_track_indices[di];
            let Some(t) = self.state.tracks.get(real) else {
                continue;
            };
            let Some(url) = &t.thumb_url else {
                continue;
            };
            if self.state.thumb_protocols.contains_key(url)
                || self.thumb_inflight.contains(url)
                || self.thumb_failed.contains(url)
                || want.iter().any(|u| u == url)
            {
                continue;
            }
            want.push(url.clone());
            if want.len() >= 12 {
                break;
            }
        }
        if want.is_empty() {
            return;
        }
        for url in &want {
            self.thumb_inflight.insert(url.clone());
        }
        let tx = self.thumb_tx.clone();
        let http = self.spotify.http.clone();
        tokio::spawn(async move {
            for url in want {
                let img = load_thumb(&http, &url).await;
                let _ = tx.send((url, img));
            }
        });
    }
}
