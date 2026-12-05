use anyhow::{Context, Result, bail};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::io::{IsTerminal as _, Write as _};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

use crate::config;

const SCOPES: &[&str] = &[
    "streaming",
    "user-read-private",
    "user-read-playback-state",
    "user-modify-playback-state",
    "user-read-currently-playing",
    "user-library-read",
    "user-library-modify",
    "user-follow-read",
    "playlist-read-private",
    "playlist-read-collaborative",
    "playlist-modify-private",
    "playlist-modify-public",
];

fn base64url_encode(data: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
}

fn generate_code_verifier() -> String {
    let bytes: Vec<u8> = (0..32).map(|_| rand::random::<u8>()).collect();
    base64url_encode(&bytes)
}

fn generate_code_challenge(verifier: &str) -> String {
    let hash = Sha256::digest(verifier.as_bytes());
    base64url_encode(&hash)
}

fn build_authorize_url(
    client_id: &str,
    challenge: &str,
    redirect_uri: &str,
    state: &str,
) -> String {
    let encoded_scopes = SCOPES.join("%20");
    let encoded_redirect = urlencoding::encode(redirect_uri);
    format!(
        "https://accounts.spotify.com/authorize?client_id={}&response_type=code&\
         redirect_uri={}&code_challenge_method=S256&code_challenge={}&scope={}&state={}",
        client_id, encoded_redirect, challenge, encoded_scopes, state
    )
}

async fn exchange_code(
    code: &str,
    verifier: &str,
    client_id: &str,
    redirect_uri: &str,
) -> Result<(String, String, u64)> {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .pool_max_idle_per_host(1)
        .pool_idle_timeout(Duration::from_secs(10))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());
    let resp = http
        .post("https://accounts.spotify.com/api/token")
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect_uri),
            ("client_id", client_id),
            ("code_verifier", verifier),
        ])
        .send()
        .await?;

    let status = resp.status();
    let json: serde_json::Value = resp.json().await?;

    if !status.is_success() {
        let body = serde_json::to_string(&json).unwrap_or_default();
        bail!("token endpoint {status}: {body}");
    }

    let access_token = json["access_token"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("no access_token in response"))?
        .to_string();
    let refresh_token = json["refresh_token"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("no refresh_token in response"))?
        .to_string();
    let expires_in = json["expires_in"].as_u64().unwrap_or(3600);

    Ok((access_token, refresh_token, expires_in))
}

fn open_browser(url: &str) -> bool {
    #[cfg(target_os = "linux")]
    {
        let is_wsl = std::fs::read_to_string("/proc/version")
            .map(|v| v.to_lowercase().contains("microsoft"))
            .unwrap_or(false);
        if is_wsl {
            let quoted_url = format!("\"{url}\"");
            return std::process::Command::new("cmd.exe")
                .args(["/c", "start", "", &quoted_url])
                .spawn()
                .is_ok();
        }
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .is_ok()
    }

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("powershell")
            .args(["-Command", &format!("Start-Process '{}'", url)])
            .spawn()
            .is_ok()
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = url;
        false
    }
}

fn extract_code_from_request(request: &str, expected_state: &str) -> Result<String> {
    let first_line = request.lines().next().unwrap_or("");
    let path = first_line
        .split_whitespace()
        .nth(1)
        .context("Invalid HTTP request")?;

    let fake_url = format!("http://127.0.0.1{path}");
    let parsed = url::Url::parse(&fake_url).context("Invalid callback URL")?;

    let mut code = None;
    let mut state = None;
    for (key, val) in parsed.query_pairs() {
        match key.as_ref() {
            "code" => code = Some(val.into_owned()),
            "state" => state = Some(val.into_owned()),
            _ => {}
        }
    }

    // Reject callbacks without the exact CSRF state from the authorize URL.
    match state {
        Some(s) if s == expected_state => {}
        _ => bail!("'state' mismatch in callback"),
    }

    code.context("'code' parameter not found in callback")
}

async fn bind_oauth_listener(callback_port: u16) -> Result<TcpListener> {
    #[cfg(target_os = "linux")]
    let bind_addr: &str = {
        let is_wsl = std::fs::read_to_string("/proc/version")
            .map(|v| v.to_lowercase().contains("microsoft"))
            .unwrap_or(false);
        if is_wsl { "0.0.0.0" } else { "127.0.0.1" }
    };
    #[cfg(not(target_os = "linux"))]
    let bind_addr: &str = "127.0.0.1";

    TcpListener::bind((bind_addr, callback_port))
        .await
        .map_err(|e| {
            let pid_info = find_port_owner(callback_port);
            let hint = if let Some((pid, name)) = pid_info {
                format!(
                    "Port {callback_port} is in use by PID {pid} ({name}). \
                     Close that process and retry."
                )
            } else {
                format!(
                    "Port {callback_port} is in use. \
                     Close the process using it and retry."
                )
            };
            anyhow::anyhow!("{hint} (bind error: {e})")
        })
}

const OAUTH_RESPONSE: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n\
    <html><body><h2>isi-music authorized!</h2>\
    <p>You can close this tab.</p>\
    <script>window.close();</script></body></html>";

/// Console-free OAuth wait for the TUI: no prints, no stdin, no ctrl_c hook.
/// Times out after 5 minutes waiting for the browser callback.
/// When the browser cannot be opened the authorize URL is forwarded on
/// `manual_url_tx` so the UI can show it as the user's only path to auth.
async fn run_oauth_flow_tui(
    authorize_url: &str,
    expected_state: &str,
    callback_port: u16,
    manual_url_tx: Option<&tokio::sync::mpsc::UnboundedSender<String>>,
) -> Result<String> {
    let listener = bind_oauth_listener(callback_port).await?;

    if open_browser(authorize_url) {
        tracing::info!("Spotify OAuth: opened authorization page in the browser");
    } else {
        // The URL embeds the CSRF `state`, so it is only surfaced when it is
        // the user's sole path to authorize.
        if let Some(tx) = manual_url_tx {
            let _ = tx.send(authorize_url.to_string());
        } else {
            tracing::warn!(
                "Spotify OAuth: could not open the browser; authorize manually: {authorize_url}"
            );
        }
    }

    let accept = async {
        loop {
            let (mut stream, _) = listener.accept().await?;
            let mut buf = vec![0u8; 4096];
            let n = stream.read(&mut buf).await?;
            let request = String::from_utf8_lossy(&buf[..n]);
            stream.write_all(OAUTH_RESPONSE.as_bytes()).await?;

            match extract_code_from_request(&request, expected_state) {
                Ok(code) => return Ok(code),
                Err(_) => continue,
            }
        }
    };

    tokio::time::timeout(Duration::from_secs(300), accept)
        .await
        .map_err(|_| anyhow::anyhow!("timed out waiting for Spotify authorization"))?
}

async fn run_oauth_flow(
    authorize_url: &str,
    expected_state: &str,
    callback_port: u16,
) -> Result<String> {
    if !std::io::stdout().is_terminal() {
        bail!("Console OAuth requires an interactive terminal");
    }
    let listener = bind_oauth_listener(callback_port).await?;

    let _ = open_browser(authorize_url);

    println!("Waiting for authorization in browser... (port {callback_port})");
    println!("If the browser doesn't open, visit:");
    println!("  {authorize_url}");

    let ctrl_c = tokio::signal::ctrl_c();
    tokio::pin!(ctrl_c);

    let accept = async {
        loop {
            let (mut stream, _) = tokio::select! {
                _ = &mut ctrl_c => bail!("Authentication cancelled by user"),
                result = listener.accept() => result?,
            };

            let mut buf = vec![0u8; 4096];
            let n = tokio::select! {
                _ = &mut ctrl_c => bail!("Authentication cancelled by user"),
                result = stream.read(&mut buf) => result?,
            };
            let request = String::from_utf8_lossy(&buf[..n]);

            tokio::select! {
                _ = &mut ctrl_c => bail!("Authentication cancelled by user"),
                result = stream.write_all(OAUTH_RESPONSE.as_bytes()) => result?,
            }

            match extract_code_from_request(&request, expected_state) {
                Ok(code) => return Ok(code),
                Err(_) => continue,
            }
        }
    };

    tokio::time::timeout(Duration::from_secs(300), accept)
        .await
        .map_err(|_| anyhow::anyhow!("timed out waiting for Spotify authorization"))?
}

/// Try to find which process owns a given TCP port.
/// Returns (pid, process_name) if found.
fn find_port_owner(port: u16) -> Option<(String, String)> {
    #[cfg(target_os = "linux")]
    {
        // Try ss first (faster), fall back to lsof
        if let Ok(out) = std::process::Command::new("ss")
            .args(["-tlnp", "-H", &format!("sport = :{port}")])
            .output()
        {
            let stdout = String::from_utf8_lossy(&out.stdout);
            for line in stdout.lines() {
                // ss output: "LISTEN 0 4096 0.0.0.0:8888 0.0.0.0:* users:(("process",pid=123,fd=4))"
                if let Some(pid_start) = line.find("pid=") {
                    let rest = &line[pid_start + 4..];
                    let pid_end = rest
                        .find(|c: char| !c.is_ascii_digit())
                        .unwrap_or(rest.len());
                    let pid = &rest[..pid_end];
                    let name = line
                        .find("users:((\"")
                        .and_then(|i| {
                            let after = &line[i + 9..];
                            after.find('"').map(|e| &after[..e])
                        })
                        .unwrap_or("unknown");
                    return Some((pid.to_string(), name.to_string()));
                }
            }
        }
        if let Ok(out) = std::process::Command::new("lsof")
            .args(["-i", &format!(":{port}"), "-t"])
            .output()
        {
            let pid = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !pid.is_empty() {
                return Some((pid, "unknown".to_string()));
            }
        }
        None
    }

    #[cfg(windows)]
    {
        if let Ok(out) = std::process::Command::new("netstat")
            .args(["-ano"])
            .output()
        {
            let stdout = String::from_utf8_lossy(&out.stdout);
            for line in stdout.lines() {
                if line.contains(&format!(":{port}")) && line.contains("LISTENING") {
                    let pid = line.split_whitespace().last().unwrap_or("?");
                    return Some((pid.to_string(), "unknown".to_string()));
                }
            }
        }
        None
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = port;
        None
    }
}

pub struct SpotifyAuth;

impl SpotifyAuth {
    pub async fn authenticate() -> Result<(String, String, u64)> {
        let cfg = config::AppConfig::load()?;
        let client_id = cfg.get_client_id().ok_or_else(|| {
            anyhow::anyhow!("Spotify Web API Client ID is not configured; run setup-spotify first")
        })?;
        Self::authenticate_with_client_id(&client_id).await
    }

    /// Console-free OAuth for the TUI: no prints, no stdin retry, no ctrl_c
    /// cancellation. Errors (including port-in-use) are returned to the caller.
    pub async fn authenticate_with_client_id_tui(
        client_id: &str,
        manual_url_tx: Option<tokio::sync::mpsc::UnboundedSender<String>>,
    ) -> Result<(String, String, u64)> {
        let (redirect_uri, callback_port) = if client_id == config::OFFICIAL_CLIENT_ID {
            (config::OFFICIAL_REDIRECT_URI, 8898)
        } else {
            (config::CUSTOM_REDIRECT_URI, 8888)
        };

        let verifier = generate_code_verifier();
        let challenge = generate_code_challenge(&verifier);
        let state = generate_code_verifier();

        let url = build_authorize_url(client_id, &challenge, redirect_uri, &state);
        let code = run_oauth_flow_tui(&url, &state, callback_port, manual_url_tx.as_ref()).await?;
        exchange_code(&code, &verifier, client_id, redirect_uri).await
    }

    pub async fn authenticate_with_client_id(client_id: &str) -> Result<(String, String, u64)> {
        let (redirect_uri, callback_port) = if client_id == config::OFFICIAL_CLIENT_ID {
            (config::OFFICIAL_REDIRECT_URI, 8898)
        } else {
            (config::CUSTOM_REDIRECT_URI, 8888)
        };

        loop {
            let verifier = generate_code_verifier();
            let challenge = generate_code_challenge(&verifier);
            let state = generate_code_verifier();

            let url = build_authorize_url(client_id, &challenge, redirect_uri, &state);
            match run_oauth_flow(&url, &state, callback_port).await {
                Ok(code) => {
                    return exchange_code(&code, &verifier, client_id, redirect_uri).await;
                }
                Err(e) => {
                    let msg = format!("{e:#}");
                    if msg.contains("Port") && msg.contains("in use") {
                        println!();
                        println!("  Error: {msg}");
                        print!("  Retry? (Y/n): ");
                        std::io::stdout().flush().ok();
                        let mut input = String::new();
                        std::io::stdin().read_line(&mut input).ok();
                        if input.trim().eq_ignore_ascii_case("n") {
                            return Err(anyhow::anyhow!("Authentication cancelled by user"));
                        }
                        println!("  Retrying...");
                        continue;
                    }
                    return Err(e);
                }
            }
        }
    }

    /// Authenticates both Web API (custom client_id) and streaming (official client_id)
    /// in a single chained flow. The second browser window opens automatically after
    /// the first authorization completes.
    ///
    /// The Web API refresh token is persisted immediately after Step 1 so that a
    /// failure or cancellation in Step 2 does not lose the Web API credential.
    ///
    /// Returns (web_api_refresh_token, streaming_refresh_token).
    pub async fn authenticate_both(custom_client_id: &str) -> Result<(String, String)> {
        println!();
        println!("  Step 1/2: Web API authorization (playlists, library, search)");
        let (_, web_api_refresh, _) = Self::authenticate_with_client_id(custom_client_id).await?;
        config::save_refresh_token(&web_api_refresh);

        println!();
        println!("  Step 2/2: Streaming authorization (audio playback)");
        println!("  Opening browser for streaming authorization...");
        let (_, streaming_refresh, _) =
            Self::authenticate_with_client_id(config::OFFICIAL_CLIENT_ID).await?;

        Ok((web_api_refresh, streaming_refresh))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn callback(query: &str) -> String {
        format!("GET /callback{query} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
    }

    #[test]
    fn extract_code_accepts_matching_state() {
        let req = callback("?code=abc123&state=tok42");
        assert_eq!(extract_code_from_request(&req, "tok42").unwrap(), "abc123");
    }

    #[test]
    fn extract_code_rejects_wrong_state() {
        let req = callback("?code=attacker&state=other");
        assert!(extract_code_from_request(&req, "tok42").is_err());
    }

    #[test]
    fn extract_code_rejects_missing_state() {
        let req = callback("?code=abc123");
        assert!(extract_code_from_request(&req, "tok42").is_err());
    }

    #[test]
    fn extract_code_rejects_state_without_code() {
        let req = callback("?state=tok42");
        assert!(extract_code_from_request(&req, "tok42").is_err());
    }

    #[test]
    fn extract_code_ignores_extra_params() {
        let req = callback("?foo=bar&code=c&state=tok42&baz=1");
        assert_eq!(extract_code_from_request(&req, "tok42").unwrap(), "c");
    }
}
