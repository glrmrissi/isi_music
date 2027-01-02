<p align="center">
  <img src="assets/icons/hicolor/256x256/apps/isi-music.png" alt="isi-music logo" width="180">
</p>

<h1 align="center">isi-music</h1>

<p align="center">Spotify and local music in the terminal.</p>

<p align="center">
  <a href="https://github.com/glrmrissi/isi_music/releases/latest"><img src="https://img.shields.io/github/v/release/glrmrissi/isi_music?style=flat-square&color=1DB954&label=version" alt="Release"></a>
  <a href="https://github.com/glrmrissi/isi_music/releases"><img src="https://img.shields.io/github/downloads/glrmrissi/isi_music/total?style=flat-square&color=1DB954&label=downloads" alt="Downloads"></a>
  <a href="https://github.com/glrmrissi/isi_music/stargazers"><img src="https://img.shields.io/github/stars/glrmrissi/isi_music?style=flat-square&color=1DB954&label=stars" alt="Stars"></a>
  <a href="https://github.com/glrmrissi/isi_music/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/glrmrissi/isi_music/ci.yml?style=flat-square&label=build" alt="Build"></a>
  <a href="https://github.com/glrmrissi/isi_music/blob/master/LICENSE"><img src="https://img.shields.io/github/license/glrmrissi/isi_music?style=flat-square" alt="License"></a>
  <a href="https://github.com/glrmrissi/isi_music#installation"><img src="https://img.shields.io/badge/rust-1.88%2B-orange?style=flat-square&logo=rust" alt="Rust 1.88+"></a>
  <a href="https://github.com/glrmrissi/isi_music#installation"><img src="https://img.shields.io/badge/platform-linux%20%7C%20windows-blue?style=flat-square" alt="Linux | Windows"></a>
</p>

isi-music is a terminal audio player for Spotify and local music, built in Rust with Ratatui. It combines Spotify streaming, local files, album art, a visualizer, lyrics, and desktop integrations in one TUI.

> Spotify Premium is required for streaming. Local playback does not require a Spotify account.

<table>
  <tr>
    <td align="center"><img src="assets/showcases/gifs/showcase-1.gif" alt="Showcase 1"></td>
    <td align="center"><img src="assets/showcases/gifs/showcase-2.gif" alt="Showcase 2"></td>
  </tr>
  <tr>
    <td align="center"><img src="assets/showcases/gifs/showcase-3.gif" alt="Showcase 3"></td>
    <td align="center"><img src="assets/showcases/gifs/showcase-4.gif" alt="Showcase 4"></td>
  </tr>
</table>

## Installation

### Quick install

The installers download the latest release, install Linux audio dependencies when needed, and start the setup wizard.

**Linux**

```bash
curl -fsSL https://raw.githubusercontent.com/glrmrissi/isi_music/master/scripts/install.sh | bash
```

**Windows PowerShell**

```powershell
irm https://raw.githubusercontent.com/glrmrissi/isi_music/master/scripts/install.ps1 | iex
```

On Windows, the installer adds the program to the user `PATH` and creates a Start Menu shortcut when Windows Terminal is available.

### Homebrew (Linux)

```bash
brew tap glrmrissi/isi-music
brew install isi-music
```

### AUR (Arch Linux)

AUR is not supported for now due to external reasons. Install with the script or the release binaries shown here.

### Manual download

**Linux**

```bash
curl -L https://github.com/glrmrissi/isi_music/releases/latest/download/isi-music-linux-x86_64 -o isi-music
chmod +x isi-music
sudo mv isi-music /usr/local/bin/
```

**Windows**

```powershell
Invoke-WebRequest -Uri https://github.com/glrmrissi/isi_music/releases/latest/download/isi-music-windows-x86_64.exe -OutFile isi-music.exe
mkdir "$env:LOCALAPPDATA\Programs\isi-music" -Force
move isi-music.exe "$env:LOCALAPPDATA\Programs\isi-music\"
```

### Linux dependencies

| Distribution | Command |
| --- | --- |
| Debian / Ubuntu | `sudo apt install libasound2t64 libpulse0` |
| Arch Linux | `sudo pacman -S alsa-lib libpulse` |
| Fedora | `sudo dnf install alsa-lib pulseaudio-libs` |

Windows uses WASAPI and does not need additional audio packages. Windows Terminal is recommended for true color and mouse support.

## First run

Start the wizard:

```bash
isi-music setup
```

For a specific setup step:

```bash
isi-music setup-spotify
isi-music setup-soloist
isi-music setup-lastfm
isi-music doctor
isi-music update
```

The Spotify setup first asks for a streaming backend. Soloist, the official headless Spotify client, is recommended and works on every account. librespot is legacy and only works on accounts that already used it in the last 12 months. The Web API Client ID is optional and independent of the streaming backend. Leave it blank for streaming-only mode.

## Spotify authentication

Streaming and the Web API are authenticated independently.

### Streaming backend (Soloist)

The interactive setup wizard recommends and defaults to Soloist, writing `backend = "soloist"` to `config.toml`. When `backend` is omitted in an existing `config.toml`, `isi-music` keeps `librespot` as the fallback for backward compatibility. Generate your personal API key at the Soloist page of the Spotify Developer dashboard (requires Spotify Premium; each user generates their own key) and store it with:

```bash
isi-music setup-soloist
```

The key is stored with `0600` permissions under `~/.local/share/soloist/credentials/` on Linux. On first run, a one-time pairing is required: open the Spotify app on the same network and select the `isi-music` device once. After pairing, playback starts directly.

The soloist daemon binary is downloaded automatically on first use and refreshed periodically. Downloads are verified against a pinned SHA-256 hash (trust on first use) and any hash change is logged.

The legacy librespot backend is still available in `isi-music setup-spotify` for accounts that already used it in the last 12 months. It authenticates through its own OAuth flow at `http://127.0.0.1:8898/login`.

### Web API

The Web API uses your own Spotify Developer Client ID. Run:

```bash
isi-music setup-spotify
```

Enter your Web API Client ID and add this redirect URI to your Spotify Developer app:

```text
http://127.0.0.1:8888/callback
```

No `client_secret` is required because the flow uses PKCE. Leave the Web API Client ID blank to use streaming-only mode.

Refresh tokens are stored with `0600` permissions under the platform data directory (`~/.local/share/isi-music/` on Linux). Tokens stored by older versions under `~/.cache/isi-music/` are migrated automatically on first read.

## Usage

### TUI controls

| Key | Action |
| --- | --- |
| `Tab` / `Shift+Tab` | Move between panels |
| `↑` / `↓` or `j` / `k` | Navigate |
| `Ctrl+↑` / `Ctrl+↓` | Jump to first or last item |
| `M` | Jump to middle of list |
| `PageUp` / `PageDown` | Scroll up or down |
| `1` / `2` / `3` / `4` | Focus Library, Playlists, Tracks, or Queue |
| `Enter` | Play, open an album, or open an artist |
| `Esc` | Go back |
| `Space` | Play or pause |
| `n` / `p` | Next or previous track |
| `s` | Toggle shuffle |
| `r` | Cycle repeat mode |
| `=` / `-` | Change volume |
| `←` / `→` | Seek five seconds |
| `5` | Seek to middle of track |
| `/` | Search |
| `Ctrl+F` | Quick search |
| `c` | Jump to the playing track |
| `a` | Add the selected track to the queue |
| `Delete` | Remove from queue |
| `K` / `J` | Move selected queue item up or down |
| `X` | Clear queue (with confirmation) |
| `S` | Save queue as Spotify playlist and/or local `.m3u` |
| `[` / `]` / `\` | Set A, set B, or clear A-B loop |
| `Alt+-` / `Alt+=` / `Alt+0` | Adjust or reset local playback speed (`0.5x` to `2.0x`) |
| `l` | Like the current track (Spotify tracks only) |
| `o` | Sort tracks |
| `A` | Add to playlist |
| `D` | Remove from playlist |
| `Alt+D` | Delete playlist |
| `z` | Toggle fullscreen |
| `m` | Toggle compact mode |
| `v` | Toggle visualizer |
| `y` | Toggle lyrics |
| `t` | Open options |
| `:` | Command prompt |
| `Ctrl+Y` | Copy track link |
| `Shift+B` | Toggle breadcrumb |
| `d` | Toggle debug overlay |
| `?` | Open help |
| `q` or `Ctrl+C` | Quit |

All keybindings can be overridden in `keybinds.toml`.

### CLI commands

Both TUI mode and daemon mode listen on the local IPC socket or named pipe, so status and playback commands work whichever mode is active.

```bash
isi-music --status [--json]
isi-music --now-playing [--json]
isi-music --play-pause
isi-music --pause
isi-music --play [<ID|name>]
isi-music --next
isi-music --prev
isi-music --toggle
isi-music --seek <ms|+ms|-ms>
isi-music --volume <0-100|+n|-n>
isi-music --vol+
isi-music --vol-
isi-music --queue-clear
isi-music --queue-save
isi-music --loop-a
isi-music --loop-b
isi-music --loop-clear
isi-music --speed <0.5-2.0>
isi-music --speed-up
isi-music --speed-down
isi-music --speed-reset
isi-music --devices
isi-music --device <name>
isi-music --playlists
isi-music --liked [--limit N]
isi-music --search <query>
isi-music --search-global <query>
isi-music --ls [--limit N]
isi-music --play-id <N>
isi-music --clear-logs
isi-music doctor
isi-music update
```

`--loop-*`, `--speed*`, and `--queue-save` are available in TUI mode only. `--playlists`, `--liked`, `--search`, `--search-global`, `--ls`, `--play-id`, `--devices`, and `--device` are available in daemon mode only. When `[spotify] backend = "soloist"` and Spotify is enabled, `isi-music doctor` also checks the Soloist binary expiry, pinned SHA-256 hash, API key, pairing state, lock state, and Linux `pactl`/`parec` tools for the visualizer.

### Daemon mode

Keep Spotify playback running in the background:

```bash
isi-music --daemon
isi-music --play spotify:playlist:37i9dQZF1DXcBWIGoYBM5M
isi-music --liked
isi-music --ls
isi-music --play-id 2
isi-music --status
isi-music --quit-daemon
```

Daemon logs are stored at `~/.cache/isi-music/isi-music.log` on Linux and in the platform cache directory on Windows. Local file playback is available in TUI mode.

## Local files

Set a music directory in `config.toml`:

```toml
[local]
music_dir = "~/Music"
```

On Windows, use forward slashes:

```toml
music_dir = "C:/Users/you/Music"
```

Supported formats are MP3, FLAC, Opus, Ogg Vorbis, and WAV. Select **Local Files** in the Library and press Enter to scan. Metadata and embedded cover art are cached in SQLite.

Spotify and local tracks can be mixed in the same queue.

## Configuration

Configuration files live in:

| Platform | Location |
| --- | --- |
| Linux | `~/.config/isi-music/` |
| Windows | `%APPDATA%\isi-music\` |

A minimal configuration looks like this:

```toml
[spotify]
# Client ID for the Web API. Omit for streaming-only mode.
# client_id = "your_client_id_here"

[local]
music_dir = "~/Music"

[discord]
enabled = false
```

### Local-only mode (disable Spotify)

If you only play local files, set `enabled = false` in the `[spotify]` section:

```toml
[spotify]
enabled = false
```

This completely removes Spotify from the app: no authentication prompt at startup, no Spotify sections (Liked Songs, Albums, Artists, Podcasts) in the Library panel, no search/autoplay, and the streaming backend is never started. In this mode, the subfolders of your `music_dir` are scanned at startup and shown as playlists in the Playlists pane, so you can browse and play each folder exactly like a Spotify playlist. Last.fm scrobbling still works for local tracks; it stays off until you run `isi-music setup-lastfm`. Daemon mode requires Spotify and will refuse to start while it is disabled.

The application also stores its SQLite database and caches under the platform data and cache directories.

### Themes

The setup wizard creates `theme.toml`. It supports colors, layouts, widget styles, ASCII art, and per-widget borders. Common options include:

```toml
background = "#141414"
background_panel = "#1e1e1e"
text_primary = "#ffffff"
text_secondary = "#888888"
accent_color = "#00d4ff"
highlight_bg = "#004b7a"
highlight_symbol = "> "
options_panel_symbol = "▶ "
reactive_theme = true
reactive_cross_fade_ms = 800

[visualizer]
style = "braille_bars"
height = 8
```

Available visualizer styles are `braille_bars`, `block_bars`, `plasma`, and `anime_art`. Colors accept hex, named colors, or `rgb(r,g,b)` values.

When `reactive_theme` is enabled, the interface colors shift to match the album art of the currently playing track, with a smooth cross-fade controlled by `reactive_cross_fade_ms`.

The wizard offers 9 color palettes: Neutral Dark, Catppuccin Mocha, Gruvbox Dark, Nord, Rose Pine, Tokyo Night, Dracula, Monochrome, and Clean.

It also offers 6 layouts:

| Layout | Description |
| --- | --- |
| Default | Standard three-column layout |
| Clean | Minimal borders, focused on content |
| Focus | Centered track list with sidebar navigation |
| Sidebar Right | Navigation on the right side |
| Full Player | Album art, lyrics, and visualizer with library and playlists |
| Showcase | Central album art with track info, lyrics, and visualizer |

### Custom keybindings

Create `keybinds.toml` to override actions:

```toml
[navigation]
focus_library = ["1"]
focus_playlists = ["2"]
focus_tracks = ["3"]
focus_queue = ["4"]
jump_to_playing = ["c"]

[modes]
quick_search = ["ctrl+f"]
toggle_compact = ["m"]
toggle_fullscreen = ["z"]
```

## Integrations

### MPRIS2 on Linux

MPRIS registers as `org.mpris.MediaPlayer2.isi_music`, enabling media keys, Waybar, and `playerctl`. It requires a running D-Bus session. Prebuilt release binaries include MPRIS; when building from source, enable it with `cargo build --release -F mpris` since it is an optional feature.

```bash
playerctl --player=isi_music play-pause
playerctl --player=isi_music next
```

### Last.fm

Run `isi-music setup-lastfm` to authorize Last.fm. Scrobbling starts after 50% of a track or four minutes, whichever comes first.

### Discord Rich Presence

Enable it in `config.toml`:

```toml
[discord]
enabled = true
```

### Desktop integration

The repository includes the application logo, Windows icon, and Linux `.desktop` launcher under `assets/`. Installers configure the platform integration automatically where supported.

### IPC

The daemon communicates with CLI commands via a Unix socket on Linux (`$XDG_RUNTIME_DIR/isi-music.sock`) and a named pipe on Windows (`\\.\pipe\isi-music`). This allows `isi-music --status`, `--next`, `--play`, and other commands to control a running daemon.

## Development

Want to build from source, run tests, or cross-compile for ARM64?
See [DEVELOPING.md](DEVELOPING.md).

## Troubleshooting

### Spotify authentication

Run `isi-music setup-spotify` again for the Web API, or `isi-music setup-soloist` if streaming fails to start. Leave the Client ID blank only for streaming-only mode.

When pasting your Soloist API key into `isi-music setup-soloist`, input is hidden for security. After pressing Enter, the command prints the number of characters stored so you can confirm the paste worked.

On WSL, run the Linux binary from inside WSL. The browser opens in Windows and the callback is forwarded to the WSL process.

### Soloist pairing times out on Windows

On Windows, Soloist stores its data under `%LOCALAPPDATA%\soloist\data`. If `isi-music` shows up in Spotify Connect but pairing stays stuck on connecting and fails with `session_http_transport_error` or `session_auth_code_grant_failure`, the IPv6 route to `accounts.spotify.com` on your network may be timing out while IPv4 works.

In an elevated PowerShell window, temporarily prefer IPv4 during the one-time pairing:

```powershell
netsh interface ipv6 set prefixpolicy ::ffff:0:0/96 46 4
```

Run `isi-music setup-soloist`, select `isi-music` in Spotify Connect, and once pairing succeeds restore the default prefix policy:

```powershell
netsh interface ipv6 set prefixpolicy ::ffff:0:0/96 35 4
```

### Local files show unknown metadata

Remove the library cache and scan again:

```bash
rm ~/.local/share/isi-music/library.db
rm -rf ~/.cache/isi-music/covers/
```

### Album art is missing

Check that the terminal supports true color and that the local audio file contains embedded artwork.

### MPRIS is not working

Check that D-Bus is running:

```bash
systemctl --user status dbus
printf '%s\n' "$DBUS_SESSION_BUS_ADDRESS"
```

## License

MIT
