use anyhow::Result;
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use tokio::time::sleep;

use super::library_cache::LibraryCache;
use super::search_cache::SearchCache;
use super::token::TokenManager;
use super::types::TrackSummary;

mod auth;
mod library;
mod liked;
mod playback;
mod playlists;
mod recommendations;
mod search;

#[cfg(test)]
pub(crate) use playlists::playlist_item_to_track;

/// Build a reqwest client with a sane timeout so network drops don't hang the TUI.
pub(super) fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .pool_max_idle_per_host(4)
        .pool_idle_timeout(Duration::from_secs(30))
        .tcp_keepalive(Duration::from_secs(30))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

static SPOTIFY_RATE_LIMITER: LazyLock<Mutex<Instant>> =
    LazyLock::new(|| Mutex::new(Instant::now()));

pub(super) async fn spotify_rate_limit() {
    let min_interval = Duration::from_millis(250);
    let sleep_time = {
        let last_request = SPOTIFY_RATE_LIMITER.lock().await;
        let elapsed = last_request.elapsed();
        if elapsed < min_interval {
            min_interval - elapsed
        } else {
            Duration::ZERO
        }
    };
    if sleep_time > Duration::ZERO {
        sleep(sleep_time).await;
    }
    let mut last_request = SPOTIFY_RATE_LIMITER.lock().await;
    *last_request = Instant::now();
}

const MAX_429_RETRIES: u32 = 3;
const MAX_TRANSPORT_RETRIES: u32 = 2;
const MAX_5XX_RETRIES: u32 = 2;

async fn send_with_retry_inner(
    token: &str,
    req_builder: &reqwest::RequestBuilder,
) -> Result<reqwest::Response> {
    let mut transport_attempts = 0u32;
    let mut server_attempts = 0u32;
    let mut rate_limit_attempts = 0u32;
    loop {
        let req = req_builder
            .try_clone()
            .ok_or_else(|| anyhow::anyhow!("Request cannot be retried"))?
            .bearer_auth(token);
        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                transport_attempts += 1;
                if transport_attempts > MAX_TRANSPORT_RETRIES {
                    return Err(e.into());
                }
                tracing::warn!(
                    "Spotify request transport error: {e}; retrying ({transport_attempts}/{MAX_TRANSPORT_RETRIES})"
                );
                sleep(Duration::from_millis(250 * transport_attempts as u64)).await;
                continue;
            }
        };
        let status = resp.status();
        if status.as_u16() == 429 {
            rate_limit_attempts += 1;
            if rate_limit_attempts >= MAX_429_RETRIES {
                return Ok(resp);
            }
            let retry_after = resp
                .headers()
                .get("Retry-After")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(2);
            tracing::warn!(
                "Spotify 429 rate limited, retrying after {}s (attempt {}/{})",
                retry_after,
                rate_limit_attempts,
                MAX_429_RETRIES
            );
            sleep(Duration::from_secs(retry_after.min(30))).await;
            continue;
        }
        if status.is_server_error() {
            server_attempts += 1;
            if server_attempts > MAX_5XX_RETRIES {
                return Ok(resp);
            }
            tracing::warn!(
                "Spotify {status} server error, retrying ({server_attempts}/{MAX_5XX_RETRIES})"
            );
            sleep(Duration::from_millis(300 * server_attempts as u64)).await;
            continue;
        }
        return Ok(resp);
    }
}

/// Free-function variant for callers holding a bare token (like/unlike flows).
pub(super) async fn send_with_retry_token(
    token: &str,
    req_builder: reqwest::RequestBuilder,
) -> Result<reqwest::Response> {
    send_with_retry_inner(token, &req_builder).await
}

pub struct SpotifyClient {
    pub(super) token_manager: TokenManager,
    pub http: reqwest::Client,
    pub(super) shuffle_state: std::sync::atomic::AtomicBool,
    pub(super) is_playing: std::sync::atomic::AtomicBool,
    pub(super) repeat_state: std::sync::RwLock<super::RepeatState>,
    pub authenticated: std::sync::atomic::AtomicBool,
    pub(super) search_cache: SearchCache,
    pub library_cache: LibraryCache,
}

impl SpotifyClient {
    pub fn http_client(&self) -> reqwest::Client {
        self.http.clone()
    }

    /// Resolves the access token internally, applies transport/5xx/429
    /// retries, and on a 401 forces one token refresh plus a single retry.
    /// Refresh failures propagate as `Err` so a transient outage is never
    /// reported as "not authenticated" or an empty result.
    pub(super) async fn send_with_retry(
        &self,
        req_builder: reqwest::RequestBuilder,
    ) -> Result<reqwest::Response> {
        let token = self
            .get_access_token()
            .await?
            .ok_or_else(|| anyhow::anyhow!("Not authenticated"))?;
        let resp = send_with_retry_inner(&token, &req_builder).await?;
        if resp.status().as_u16() != 401 {
            return Ok(resp);
        }
        match self.token_manager.refresh_access_token().await {
            Ok(new_token) => {
                tracing::warn!("Spotify 401; retried once after token refresh");
                send_with_retry_inner(&new_token, &req_builder).await
            }
            Err(e) => Err(anyhow::anyhow!(
                "token refresh failed after Spotify 401: {e:#}"
            )),
        }
    }

    pub async fn fetch_track_art_url(&self, track_uri: &str) -> Option<String> {
        if !self
            .authenticated
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return None;
        }
        let track_id = track_uri.strip_prefix("spotify:track:")?;
        let Ok(Some(token)) = self.get_access_token().await else {
            return None;
        };
        let json: serde_json::Value = self
            .http
            .get(format!("https://api.spotify.com/v1/tracks/{track_id}"))
            .bearer_auth(&token)
            .send()
            .await
            .ok()?
            .json()
            .await
            .ok()?;
        json["album"]["images"]
            .as_array()?
            .first()
            .and_then(|img| img["url"].as_str())
            .map(|s| s.to_string())
    }

    pub async fn fetch_track_summary(&self, track_id: &str) -> Result<TrackSummary> {
        if !self
            .authenticated
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            anyhow::bail!("Not authenticated");
        }
        spotify_rate_limit().await;
        let resp = self
            .send_with_retry(
                self.http
                    .get(format!("https://api.spotify.com/v1/tracks/{track_id}")),
            )
            .await?;
        if !resp.status().is_success() {
            anyhow::bail!("Spotify track fetch failed: {}", resp.status());
        }
        let json: serde_json::Value = resp.json().await?;
        let name = json["name"].as_str().unwrap_or("Unknown").to_string();
        let artist = json["artists"]
            .as_array()
            .and_then(|a| a.first())
            .and_then(|a| a["name"].as_str())
            .unwrap_or("Unknown")
            .to_string();
        let album = json["album"]["name"]
            .as_str()
            .unwrap_or("Unknown")
            .to_string();
        let duration_ms = json["duration_ms"].as_u64().unwrap_or(0);
        let uri = json["uri"]
            .as_str()
            .unwrap_or(&format!("spotify:track:{track_id}"))
            .to_string();
        let cover_path = json["album"]["images"]
            .as_array()
            .and_then(|a| a.first())
            .and_then(|img| img["url"].as_str())
            .map(|s| s.to_string());

        Ok(TrackSummary {
            name,
            artist,
            album,
            duration_ms,
            uri,
            cover_path,
            thumb_url: None,
            added_at: None,
        })
    }

    pub async fn fetch_track_context(
        &self,
        track_id: &str,
    ) -> Result<crate::spotify::types::TrackContext> {
        if !self
            .authenticated
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            anyhow::bail!("Not authenticated");
        }
        spotify_rate_limit().await;
        let resp = self
            .send_with_retry(
                self.http
                    .get(format!("https://api.spotify.com/v1/tracks/{track_id}")),
            )
            .await?;
        if !resp.status().is_success() {
            anyhow::bail!("Spotify track fetch failed: {}", resp.status());
        }
        let json: serde_json::Value = resp.json().await?;
        let artist = json["artists"]
            .as_array()
            .and_then(|a| a.first())
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        let artist_id = artist["id"].as_str().unwrap_or_default().to_string();
        let artist_name = artist["name"].as_str().unwrap_or("Unknown").to_string();
        let album_id = json["album"]["id"].as_str().unwrap_or_default().to_string();
        if artist_id.is_empty() || album_id.is_empty() {
            anyhow::bail!("Track is missing artist or album metadata");
        }
        Ok(crate::spotify::types::TrackContext {
            artist_id,
            artist_name,
            album_id,
        })
    }

    pub async fn check_uri_saved(&self, uri: &str) -> Result<bool> {
        spotify_rate_limit().await;
        let resp = self
            .send_with_retry(
                self.http
                    .get("https://api.spotify.com/v1/me/library/contains")
                    .query(&[("uris", uri)]),
            )
            .await?;
        let status = resp.status();
        let text = resp.text().await?;
        if status.is_success() {
            let arr: Vec<bool> = serde_json::from_str(&text)?;
            Ok(arr.first().copied().unwrap_or(false))
        } else {
            anyhow::bail!("Check track saved failed ({}): {}", status.as_u16(), text);
        }
    }

    pub async fn get_product(&self) -> Result<String> {
        let resp = self
            .send_with_retry(self.http.get("https://api.spotify.com/v1/me"))
            .await?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            anyhow::bail!("get_product failed ({}): {}", status.as_u16(), text);
        }
        let json: serde_json::Value = serde_json::from_str(&text)?;
        json["product"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| anyhow::anyhow!("no product field in /me response"))
    }
}

pub async fn remove_uri_http(http: &reqwest::Client, token: &str, uri: &str) -> Result<()> {
    spotify_rate_limit().await;

    let resp = send_with_retry_token(
        token,
        http.delete("https://api.spotify.com/v1/me/library")
            .query(&[("uris", &uri)])
            .header("Content-Length", "0"),
    )
    .await?;

    let status = resp.status();
    if status.is_success() {
        tracing::info!("Unlike track: OK ({})", status.as_u16());
        Ok(())
    } else {
        let text = resp.text().await.unwrap_or_default();
        anyhow::bail!("Unlike failed ({}): {}", status.as_u16(), text);
    }
}

pub async fn save_uri_http(http: &reqwest::Client, token: &str, uri: &str) -> Result<()> {
    spotify_rate_limit().await;

    let resp = send_with_retry_token(
        token,
        http.put("https://api.spotify.com/v1/me/library")
            .query(&[("uris", &uri)])
            .header("Content-Length", "0"),
    )
    .await?;

    let status = resp.status();
    if status.is_success() {
        tracing::info!("Like track: OK ({})", status.as_u16());
        Ok(())
    } else {
        let text = resp.text().await.unwrap_or_default();
        anyhow::bail!("Like failed ({}): {}", status.as_u16(), text);
    }
}
