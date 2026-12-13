use anyhow::Result;
use tracing::{info, warn};

use super::super::types::{
    AlbumSummary, ArtistSummary, FullSearchResults, PlaylistSummary, ShowSummary, TrackSummary,
};
use super::SpotifyClient;

impl SpotifyClient {
    pub async fn search_all(&self, query: &str) -> Result<FullSearchResults> {
        if !self
            .authenticated
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return Ok(FullSearchResults::empty());
        }
        self.search_internal(query, "track,artist,album,playlist,show,episode", 0, 10)
            .await
    }

    pub async fn search_more(
        &self,
        query: &str,
        search_type: &str,
        offset: u32,
    ) -> Result<FullSearchResults> {
        if !self
            .authenticated
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return Ok(FullSearchResults::empty());
        }
        self.search_internal(query, search_type, offset, 10).await
    }

    async fn search_internal(
        &self,
        query: &str,
        search_type: &str,
        offset: u32,
        limit: u32,
    ) -> Result<FullSearchResults> {
        let cache_key = format!("{}:{}:{}:{}", query, search_type, offset, limit);

        if let Some(cached) = self.search_cache.get(&cache_key).await {
            info!("Search cache hit: {}", query);
            return Ok(cached);
        }

        let offset_str = offset.to_string();
        let limit_str = limit.to_string();
        super::spotify_rate_limit().await;
        let query_params: Vec<(&str, &str)> = vec![
            ("q", query),
            ("type", search_type),
            ("limit", limit_str.as_str()),
            ("offset", offset_str.as_str()),
            ("market", "from_token"),
        ];
        let response = self
            .send_with_retry(
                self.http
                    .get("https://api.spotify.com/v1/search")
                    .query(&query_params),
            )
            .await?;

        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();

            if status.as_u16() == 401 {
                warn!("Got 401 Unauthorized - token may have expired");
                return Err(anyhow::anyhow!("SPOTIFY_UNAUTHORIZED"));
            }

            if status.as_u16() == 429 {
                warn!("Rate limited on Spotify API");
                return Err(anyhow::anyhow!("SPOTIFY_RATE_LIMITED"));
            }

            if status.as_u16() == 403 {
                warn!("Got 403 Forbidden. Body: {body}");
                return Err(anyhow::anyhow!("SPOTIFY_FORBIDDEN: {body}"));
            }
            return Err(anyhow::anyhow!(
                "Spotify API error: status {} body: {}",
                status,
                body
            ));
        }

        let json: serde_json::Value = response.json().await?;

        let mut tracks = Vec::new();
        let mut tracks_total = 0u32;
        if let Some(obj) = json["tracks"].as_object() {
            tracks_total = obj.get("total").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            if let Some(items) = obj.get("items").and_then(|v| v.as_array()) {
                tracks.reserve(items.len());
                for item in items {
                    let name = item["name"].as_str().unwrap_or("Unknown").to_string();
                    let artist = item["artists"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x["name"].as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_default();
                    let album = item["album"]["name"].as_str().unwrap_or("").to_string();
                    let duration_ms = item["duration_ms"].as_u64().unwrap_or(0);
                    let uri = item["uri"].as_str().unwrap_or("").to_string();
                    let cover_path = None;
                    tracks.push(TrackSummary {
                        name,
                        artist,
                        album,
                        duration_ms,
                        uri,
                        cover_path,
                        thumb_url: crate::spotify::types::smallest_image_url(item),
                        added_at: None,
                    });
                }
            }
        }

        let mut artists = Vec::new();
        let mut artists_total = 0u32;
        if let Some(obj) = json["artists"].as_object() {
            artists_total = obj.get("total").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            if let Some(items) = obj.get("items").and_then(|v| v.as_array()) {
                artists.reserve(items.len());
                for item in items {
                    let id = item["id"].as_str().unwrap_or("").to_string();
                    let name = item["name"].as_str().unwrap_or("Unknown").to_string();
                    let uri = item["uri"].as_str().unwrap_or("").to_string();
                    let genres = item["genres"]
                        .as_array()
                        .map(|g| {
                            g.iter()
                                .filter_map(|x| x.as_str())
                                .take(2)
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_default();
                    artists.push(ArtistSummary {
                        id,
                        name,
                        uri,
                        genres,
                    });
                }
            }
        }

        let mut albums = Vec::new();
        let mut albums_total = 0u32;
        if let Some(obj) = json["albums"].as_object() {
            albums_total = obj.get("total").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            if let Some(items) = obj.get("items").and_then(|v| v.as_array()) {
                albums.reserve(items.len());
                for item in items {
                    let id = item["id"].as_str().unwrap_or("").to_string();
                    let name = item["name"].as_str().unwrap_or("Unknown").to_string();
                    let artist = item["artists"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x["name"].as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_default();
                    let uri = item["uri"].as_str().unwrap_or("").to_string();
                    let total_tracks = item["total_tracks"].as_u64().unwrap_or(0) as u32;
                    albums.push(AlbumSummary {
                        id,
                        name,
                        artist,
                        uri,
                        total_tracks,
                    });
                }
            }
        }

        let mut playlists = Vec::new();
        let mut playlists_total = 0u32;
        if let Some(obj) = json["playlists"].as_object() {
            playlists_total = obj.get("total").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            if let Some(items) = obj.get("items").and_then(|v| v.as_array()) {
                playlists.reserve(items.len());
                for item in items {
                    let id = item["id"].as_str().unwrap_or("").to_string();
                    let name = item["name"].as_str().unwrap_or("Unknown").to_string();
                    let uri = item["uri"].as_str().unwrap_or("").to_string();
                    let total_tracks = item["items"]["total"]
                        .as_u64()
                        .or_else(|| item["tracks"]["total"].as_u64())
                        .unwrap_or(0) as u32;
                    let art_url = item["images"]
                        .as_array()
                        .and_then(|imgs| imgs.first())
                        .and_then(|img| img["url"].as_str())
                        .map(|s| s.to_string());
                    playlists.push(PlaylistSummary {
                        id,
                        name,
                        uri,
                        total_tracks,
                        art_url,
                    });
                }
            }
        }

        let mut shows = Vec::new();
        let mut shows_total = 0u32;
        if let Some(obj) = json["shows"].as_object() {
            shows_total = obj.get("total").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            if let Some(items) = obj.get("items").and_then(|v| v.as_array()) {
                shows.reserve(items.len());
                for item in items {
                    shows.push(ShowSummary {
                        id: item["id"].as_str().unwrap_or("").to_string(),
                        name: item["name"].as_str().unwrap_or("Unknown").to_string(),
                        publisher: item["publisher"].as_str().unwrap_or("").to_string(),
                        total_episodes: item["total_episodes"].as_u64().unwrap_or(0) as u32,
                    });
                }
            }
        }

        let mut episodes = Vec::new();
        let mut episodes_total = 0u32;
        if let Some(obj) = json["episodes"].as_object() {
            episodes_total = obj.get("total").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            if let Some(items) = obj.get("items").and_then(|v| v.as_array()) {
                episodes.reserve(items.len());
                for item in items {
                    let show_name = item["show"]["name"].as_str().unwrap_or("").to_string();
                    episodes.push(TrackSummary {
                        name: item["name"].as_str().unwrap_or("Unknown").to_string(),
                        artist: show_name.clone(),
                        album: show_name,
                        duration_ms: item["duration_ms"].as_u64().unwrap_or(0),
                        uri: item["uri"].as_str().unwrap_or("").to_string(),
                        cover_path: None,
                        thumb_url: crate::spotify::types::smallest_image_url(item),
                        added_at: None,
                    });
                }
            }
        }

        let mut results = FullSearchResults {
            tracks,
            artists,
            albums,
            playlists,
            shows,
            episodes,
            tracks_total,
            artists_total,
            albums_total,
            playlists_total,
            shows_total,
            episodes_total,
        };
        crate::app::metadata::sanitize_search_results(&mut results);
        self.search_cache.insert(cache_key, results.clone()).await;
        Ok(results)
    }
}
