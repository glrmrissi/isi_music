use std::time::SystemTime;

#[test]
fn unix_now_returns_recent_timestamp() {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_secs();

    let result = crate::app::metadata::unix_now();

    // Should be within 2 seconds of our reference
    let diff = result.abs_diff(now);
    assert!(diff < 2, "unix_now() off by {diff}s");
}

#[test]
fn unix_now_is_monotonic() {
    let a = crate::app::metadata::unix_now();
    let b = crate::app::metadata::unix_now();
    assert!(b >= a);
}

// ---------------------------------------------------------------------------
// Opus (Ogg) metadata
// ---------------------------------------------------------------------------

fn opus_head_packet(channels: u8, preskip: u16) -> Vec<u8> {
    let mut p = b"OpusHead".to_vec();
    p.push(1); // version
    p.push(channels);
    p.extend_from_slice(&preskip.to_le_bytes());
    p.extend_from_slice(&48_000u32.to_le_bytes()); // input sample rate
    p.extend_from_slice(&0i16.to_le_bytes()); // output gain
    p.push(0); // channel mapping family 0
    p
}

fn opus_tags_packet(comments: &[&str]) -> Vec<u8> {
    let mut p = b"OpusTags".to_vec();
    let vendor = b"isi-music-test";
    p.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    p.extend_from_slice(vendor);
    p.extend_from_slice(&(comments.len() as u32).to_le_bytes());
    for c in comments {
        p.extend_from_slice(&(c.len() as u32).to_le_bytes());
        p.extend_from_slice(c.as_bytes());
    }
    p
}

/// FLAC METADATA_BLOCK_PICTURE structure (big-endian fields).
fn flac_picture_block(data: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&3u32.to_be_bytes()); // type: front cover
    let mime = b"image/png";
    b.extend_from_slice(&(mime.len() as u32).to_be_bytes());
    b.extend_from_slice(mime);
    b.extend_from_slice(&0u32.to_be_bytes()); // description length
    for v in [1u32, 1, 24, 0] {
        b.extend_from_slice(&v.to_be_bytes()); // width, height, depth, colors
    }
    b.extend_from_slice(&(data.len() as u32).to_be_bytes());
    b.extend_from_slice(data);
    b
}

fn write_test_opus(path: &std::path::Path, comments: &[String], last_granulepos: u64) {
    let file = std::fs::File::create(path).unwrap();
    let mut writer = ogg::writing::PacketWriter::new(file);
    let serial = 0x6973_6d75;
    let refs: Vec<&str> = comments.iter().map(|s| s.as_str()).collect();

    writer
        .write_packet(
            opus_head_packet(2, 312),
            serial,
            ogg::writing::PacketWriteEndInfo::EndPage,
            0,
        )
        .unwrap();
    writer
        .write_packet(
            opus_tags_packet(&refs),
            serial,
            ogg::writing::PacketWriteEndInfo::EndPage,
            0,
        )
        .unwrap();
    // One packet is enough to give the stream a final granule position
    writer
        .write_packet(
            vec![0u8; 4],
            serial,
            ogg::writing::PacketWriteEndInfo::EndStream,
            last_granulepos,
        )
        .unwrap();
}

#[test]
fn opus_metadata_reads_tags_cover_and_duration() {
    use base64::Engine;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.opus");

    let cover_bytes: Vec<u8> = vec![0x89, 0x50, 0x4E, 0x47, 1, 2, 3, 4]; // fake PNG
    let picture_b64 =
        base64::engine::general_purpose::STANDARD.encode(flac_picture_block(&cover_bytes));
    let comments = vec![
        "TITLE=Opus Song".to_string(),
        "ARTIST=Opus Artist".to_string(),
        "ALBUM=Opus Album".to_string(),
        format!("METADATA_BLOCK_PICTURE={picture_b64}"),
    ];
    // 3 seconds at 48 kHz
    write_test_opus(&path, &comments, 48_000 * 3);

    let (title, artist, album, duration_ms, cover) =
        crate::app::metadata::read_audio_metadata(&path);

    assert_eq!(title, "Opus Song");
    assert_eq!(artist, "Opus Artist");
    assert_eq!(album, "Opus Album");
    assert_eq!(cover.as_deref(), Some(cover_bytes.as_slice()));
    assert!(
        (2500..=3500).contains(&duration_ms),
        "duration should be ~3000ms, got {duration_ms}ms"
    );
}

#[test]
fn sanitize_inline_strips_ansi_and_osc() {
    use crate::app::metadata::sanitize_inline;
    let evil = "Cafe\u{1b}[2J\u{1b}]52;c;aGVsbG8=\u{7}\u{1b}[0m Name";
    let out = sanitize_inline(evil);
    assert_eq!(out.as_ref(), "Cafe[2J]52;c;aGVsbG8=[0m Name");
    assert!(!out.contains('\u{1b}'));
    assert!(!out.contains('\u{7}'));
}

#[test]
fn sanitize_inline_strips_all_c0_del_c1() {
    use crate::app::metadata::sanitize_inline;
    let mut evil = String::from("A");
    for c in 0u32..0x20 {
        evil.push(char::from_u32(c).unwrap());
    }
    evil.push('\u{7f}');
    for c in 0x80u32..0xa0 {
        evil.push(char::from_u32(c).unwrap());
    }
    evil.push('B');
    let out = sanitize_inline(&evil);
    assert_eq!(out.as_ref(), "AB");
}

#[test]
fn sanitize_inline_preserves_unicode() {
    use crate::app::metadata::sanitize_inline;
    let s = "Café —  ♪ 🎵 artist";
    assert_eq!(sanitize_inline(s).as_ref(), s);
}

#[test]
fn sanitize_track_strips_name_artist_album() {
    use crate::app::metadata::sanitize_track;
    use crate::spotify::TrackSummary;
    let mut t = TrackSummary {
        name: "song\u{1b}[1m".to_string(),
        artist: "band\u{9b}evil".to_string(),
        album: "alb\u{b}um".to_string(),
        duration_ms: 1000,
        uri: "u".to_string(),
        cover_path: None,
        thumb_url: None,
        added_at: None,
    };
    sanitize_track(&mut t);
    assert_eq!(t.name, "song[1m");
    assert_eq!(t.artist, "bandevil");
    assert_eq!(t.album, "album");
}

#[test]
fn sanitize_search_results_cleans_all_lists() {
    use crate::app::metadata::sanitize_search_results;
    use crate::spotify::*;
    let mut r = FullSearchResults::empty();
    r.tracks.push(TrackSummary {
        name: "t\u{1b}".into(),
        artist: "a".into(),
        album: "b".into(),
        duration_ms: 0,
        uri: "u".into(),
        cover_path: None,
        thumb_url: None,
        added_at: None,
    });
    r.playlists.push(PlaylistSummary {
        id: "i".into(),
        name: "p\u{85}".into(),
        uri: "u".into(),
        total_tracks: 1,
        art_url: None,
    });
    r.shows.push(ShowSummary {
        id: "i".into(),
        name: "s\nname".into(),
        publisher: "pub\u{7}".into(),
        total_episodes: 1,
    });
    sanitize_search_results(&mut r);
    assert_eq!(r.tracks[0].name, "t");
    assert_eq!(r.playlists[0].name, "p");
    assert_eq!(r.shows[0].name, "sname");
    assert_eq!(r.shows[0].publisher, "pub");
}
