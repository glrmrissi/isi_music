use anyhow::Result;
use tracing::{info, warn};

use super::super::types::TrackSummary;
use super::SpotifyClient;

impl SpotifyClient {
    pub async fn fetch_recommendations(
        &self,
        seed_uris: &[String],
        limit: u8,
    ) -> Result<Vec<TrackSummary>> {
        if !self
            .authenticated
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return Ok(Vec::new());
        }

        // Try the official Spotify recommendations endpoint first
        match self.fetch_spotify_recommendations(seed_uris, limit).await {
            Ok(tracks) if tracks.len() >= (limit as usize / 2).max(3) => {
                info!(
                    "Spotify /v1/recommendations returned {} tracks",
                    tracks.len()
                );
                return Ok(tracks);
            }
            Ok(few) => {
                info!(
                    "Spotify /v1/recommendations returned only {} tracks, falling back to custom",
                    few.len()
                );
            }
            Err(e) => {
                warn!("Spotify /v1/recommendations failed ({e:#}), falling back to custom logic");
            }
        }

        // Fallback: custom heuristic
        self.fetch_recommendations_fallback(seed_uris, limit).await
    }

    /// Official Spotify `/v1/recommendations` endpoint.
    /// Accepts up to 5 seed URIs (tracks and/or artists).
    async fn fetch_spotify_recommendations(
        &self,
        seed_uris: &[String],
        limit: u8,
    ) -> Result<Vec<TrackSummary>> {
        // Split seeds into track IDs and artist IDs (max 5 total)
        let mut seed_track_ids: Vec<&str> = Vec::new();
        let mut seed_artist_ids: Vec<&str> = Vec::new();

        for uri in seed_uris.iter().take(5) {
            if let Some(id) = uri.strip_prefix("spotify:track:")
                && !id.is_empty()
                && id.chars().all(|c| c.is_ascii_alphanumeric())
            {
                seed_track_ids.push(id);
            } else if let Some(id) = uri.strip_prefix("spotify:artist:")
                && !id.is_empty()
                && id.chars().all(|c| c.is_ascii_alphanumeric())
            {
                seed_artist_ids.push(id);
            }
        }

        if seed_track_ids.is_empty() && seed_artist_ids.is_empty() {
            return Ok(Vec::new());
        }

        let limit_str = limit.to_string();
        let mut query: Vec<(&str, &str)> =
            vec![("limit", limit_str.as_str()), ("market", "from_token")];

        let seed_tracks_joined = seed_track_ids.join(",");
        let seed_artists_joined = seed_artist_ids.join(",");

        if !seed_track_ids.is_empty() {
            query.push(("seed_tracks", seed_tracks_joined.as_str()));
        }
        if !seed_artist_ids.is_empty() {
            query.push(("seed_artists", seed_artists_joined.as_str()));
        }

        super::spotify_rate_limit().await;
        let resp = self
            .send_with_retry(
                self.http
                    .get("https://api.spotify.com/v1/recommendations")
                    .query(&query),
            )
            .await?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            warn!(
                "Spotify /v1/recommendations returned {status}: {}",
                &body[..body.len().min(500)]
            );
            anyhow::bail!("Spotify /v1/recommendations returned {status}");
        }

        let json: serde_json::Value = resp.json().await?;
        let empty: Vec<serde_json::Value> = vec![];
        let tracks: Vec<TrackSummary> = json["tracks"]
            .as_array()
            .unwrap_or(&empty)
            .iter()
            .filter_map(|t| {
                let uri = t["uri"].as_str()?.to_string();
                if uri.is_empty() {
                    return None;
                }
                Some(TrackSummary {
                    name: t["name"].as_str().unwrap_or("Unknown").to_string(),
                    artist: t["artists"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x["name"].as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_default(),
                    album: t["album"]["name"].as_str().unwrap_or_default().to_string(),
                    duration_ms: t["duration_ms"].as_u64().unwrap_or(0),
                    uri,
                    cover_path: None,
                    thumb_url: crate::spotify::types::smallest_image_url(t),
                    added_at: None,
                })
            })
            .collect();

        info!(
            "Spotify /v1/recommendations: seed_tracks={}, seed_artists={}, got {} tracks",
            seed_track_ids.len(),
            seed_artist_ids.len(),
            tracks.len()
        );

        Ok(crate::app::metadata::sanitize_track_vec(tracks))
    }

    async fn get_json(&self, req: reqwest::RequestBuilder) -> Result<serde_json::Value> {
        let resp = self.send_with_retry(req).await?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("Spotify {status}: {body}");
        }
        Ok(resp.json().await?)
    }

    /// Custom heuristic recommendation logic (fallback).
    /// Discovers featured artists from seed artists' albums, then searches their tracks.
    async fn fetch_recommendations_fallback(
        &self,
        seed_uris: &[String],
        limit: u8,
    ) -> Result<Vec<TrackSummary>> {
        if !self
            .authenticated
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return Ok(Vec::new());
        }
        let mut seed_artists: Vec<(String, String)> = Vec::new();
        let mut any_ok = false;
        let mut last_error: Option<anyhow::Error> = None;

        for uri in seed_uris {
            if let Some(id) = uri.strip_prefix("spotify:artist:") {
                if !seed_artists.iter().any(|(i, _)| i == id) {
                    seed_artists.push((id.to_string(), String::new()));
                }
            } else if let Some(track_id) = uri.strip_prefix("spotify:track:") {
                match self
                    .get_json(
                        self.http
                            .get(format!("https://api.spotify.com/v1/tracks/{track_id}")),
                    )
                    .await
                {
                    Ok(json) => {
                        any_ok = true;
                        let first_artist = json["artists"].as_array().and_then(|a| a.first());
                        if let (Some(a_id), Some(a_name)) = (
                            first_artist.and_then(|a| a["id"].as_str()),
                            first_artist.and_then(|a| a["name"].as_str()),
                        ) && !seed_artists.iter().any(|(i, _)| i == a_id)
                        {
                            seed_artists.push((a_id.to_string(), a_name.to_string()));
                        }
                    }
                    Err(e) => last_error = Some(e),
                }
            }
        }

        if seed_artists.is_empty() {
            if !any_ok && let Some(e) = last_error {
                return Err(e.context("recommendation seed lookup failed"));
            }
            return Ok(vec![]);
        }

        let seed_artist_names: Vec<String> = seed_artists.iter().map(|(_, n)| n.clone()).collect();

        let mut featured_artists: Vec<String> = Vec::new();

        for (artist_id, _) in seed_artists.iter().take(2) {
            let album_query: Vec<(&str, &str)> = vec![
                ("limit", "5"),
                ("include_groups", "album,single"),
                ("market", "from_token"),
            ];
            match self
                .get_json(
                    self.http
                        .get(format!(
                            "https://api.spotify.com/v1/artists/{artist_id}/albums"
                        ))
                        .query(&album_query),
                )
                .await
            {
                Ok(json) => {
                    any_ok = true;
                    let album_ids: Vec<String> = json["items"]
                        .as_array()
                        .unwrap_or(&vec![])
                        .iter()
                        .filter_map(|a| a["id"].as_str())
                        .take(4)
                        .map(|s| s.to_string())
                        .collect();

                    for album_id in &album_ids {
                        let track_query: Vec<(&str, &str)> =
                            vec![("limit", "10"), ("market", "from_token")];
                        match self
                            .get_json(
                                self.http
                                    .get(format!(
                                        "https://api.spotify.com/v1/albums/{album_id}/tracks"
                                    ))
                                    .query(&track_query),
                            )
                            .await
                        {
                            Ok(json2) => {
                                any_ok = true;
                                if let Some(items) = json2["items"].as_array() {
                                    for track in items {
                                        if let Some(artists) = track["artists"].as_array() {
                                            for a in artists {
                                                if let Some(name) = a["name"].as_str() {
                                                    let is_seed = seed_artist_names
                                                        .iter()
                                                        .any(|n| n.eq_ignore_ascii_case(name));
                                                    if !is_seed
                                                        && !featured_artists
                                                            .iter()
                                                            .any(|n| n.eq_ignore_ascii_case(name))
                                                    {
                                                        featured_artists.push(name.to_string());
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            Err(e) => last_error = Some(e),
                        }
                        if featured_artists.len() >= 10 {
                            break;
                        }
                    }
                }
                Err(e) => last_error = Some(e),
            }
            if featured_artists.len() >= 10 {
                break;
            }
        }

        let mut pool: Vec<TrackSummary> = Vec::new();
        use rand::Rng;
        let offsets: Vec<u32> = {
            let mut rng = rand::thread_rng();
            featured_artists
                .iter()
                .take(8)
                .map(|_| rng.gen_range(0..20))
                .collect()
        };

        for (artist_name, offset) in featured_artists.iter().take(8).zip(offsets) {
            let query = format!("artist:\"{}\"", artist_name);
            let offset_str = offset.to_string();
            let search_query: Vec<(&str, &str)> = vec![
                ("q", query.as_str()),
                ("type", "track"),
                ("limit", "3"),
                ("offset", offset_str.as_str()),
                ("market", "from_token"),
            ];
            match self
                .get_json(
                    self.http
                        .get("https://api.spotify.com/v1/search")
                        .query(&search_query),
                )
                .await
            {
                Ok(json) => {
                    any_ok = true;
                    if let Some(tracks) = json["tracks"]["items"].as_array() {
                        for t in tracks {
                            let t_artist = t["artists"]
                                .as_array()
                                .and_then(|a| a.first())
                                .and_then(|a| a["name"].as_str())
                                .unwrap_or("")
                                .to_string();
                            if seed_artist_names
                                .iter()
                                .any(|n| n.eq_ignore_ascii_case(&t_artist))
                            {
                                continue;
                            }
                            let name = t["name"].as_str().unwrap_or("Unknown").to_string();
                            let artist = t["artists"]
                                .as_array()
                                .map(|a| {
                                    a.iter()
                                        .filter_map(|x| x["name"].as_str())
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                })
                                .unwrap_or_default();
                            let uri = t["uri"].as_str().unwrap_or_default().to_string();
                            if !uri.is_empty() {
                                pool.push(TrackSummary {
                                    name,
                                    artist,
                                    album: t["album"]["name"]
                                        .as_str()
                                        .unwrap_or_default()
                                        .to_string(),
                                    duration_ms: t["duration_ms"].as_u64().unwrap_or(0),
                                    uri,
                                    cover_path: None,
                                    thumb_url: crate::spotify::types::smallest_image_url(t),
                                    added_at: None,
                                });
                            }
                        }
                    }
                }
                Err(e) => last_error = Some(e),
            }
            if pool.len() >= (limit as usize * 2) {
                break;
            }
        }

        if !any_ok && let Some(e) = last_error {
            return Err(e.context("recommendation fallback: all Spotify requests failed"));
        }

        use rand::SeedableRng;
        use rand::rngs::StdRng;
        use rand::seq::SliceRandom;
        let mut shuffle_rng =
            StdRng::from_rng(rand::thread_rng()).unwrap_or_else(|_| StdRng::from_entropy());
        pool.shuffle(&mut shuffle_rng);
        pool.truncate(limit as usize);

        info!("Generated {} manual recommendations", pool.len());
        Ok(crate::app::metadata::sanitize_track_vec(pool))
    }
}
