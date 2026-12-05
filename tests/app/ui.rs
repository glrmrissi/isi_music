#[cfg(feature = "album-art")]
#[allow(clippy::module_inception)]
mod tests {
    use super::super::App;

    #[tokio::test]
    async fn maybe_fetch_album_art_returns_early_when_disabled() {
        let mut app = App::new_for_test().await;
        app.state.show_album_art = false;
        app.integrations.discord = None;
        app.current_track_uri = "spotify:track:abc".into();

        app.maybe_fetch_album_art();

        assert!(app.fetcher.album_art_pending.is_none());
    }

    #[tokio::test]
    async fn maybe_fetch_album_art_returns_early_with_empty_uri() {
        let mut app = App::new_for_test().await;
        app.state.show_album_art = true;
        app.current_track_uri.clear();

        app.maybe_fetch_album_art();

        assert!(app.fetcher.album_art_pending.is_none());
    }

    #[tokio::test]
    async fn maybe_fetch_album_art_returns_early_when_already_fetched() {
        let mut app = App::new_for_test().await;
        app.state.show_album_art = true;
        app.current_track_uri = "spotify:track:abc".into();
        app.fetcher.last_art_uri = "spotify:track:abc".into();

        app.maybe_fetch_album_art();

        assert!(app.fetcher.album_art_pending.is_none());
    }

    #[tokio::test]
    async fn maybe_fetch_album_art_returns_early_when_pending() {
        let mut app = App::new_for_test().await;
        app.state.show_album_art = true;
        app.current_track_uri = "spotify:track:abc".into();
        let (_, rx) = tokio::sync::oneshot::channel::<(Option<String>, Vec<u8>)>();
        app.fetcher.album_art_pending = Some(rx);

        app.maybe_fetch_album_art();

        assert!(app.fetcher.album_art_pending.is_some());
    }

    #[tokio::test]
    async fn maybe_fetch_album_art_returns_early_for_file_uri_with_no_cover() {
        let mut app = App::new_for_test().await;
        app.state.show_album_art = true;
        app.current_track_uri = "file:///music/test.mp3".into();
        app.fetcher.last_art_uri.clear();
        app.state.playback.cover_path = None;

        app.maybe_fetch_album_art();

        assert!(app.fetcher.album_art_pending.is_none());
    }

    #[tokio::test]
    async fn maybe_fetch_album_art_does_not_fetch_when_unauthenticated() {
        let mut app = App::new_for_test().await;
        app.state.show_album_art = true;
        app.current_track_uri = "spotify:track:abc".into();
        app.fetcher.last_art_uri.clear();
        app.state.playback.cover_path = None;

        app.maybe_fetch_album_art();

        // With unauthenticated spotify, should return early after the authenticated check
        assert!(app.fetcher.album_art_pending.is_none());
    }

    #[tokio::test]
    async fn fetch_local_album_art_returns_early_when_already_fetched() {
        let mut app = App::new_for_test().await;
        app.current_track_uri = "file:///music/test.mp3".into();
        app.fetcher.last_art_uri = "file:///music/test.mp3".into();

        app.fetch_local_album_art();

        assert!(app.fetcher.album_art_pending.is_none());
    }

    #[tokio::test]
    async fn fetch_local_album_art_returns_early_when_pending() {
        let mut app = App::new_for_test().await;
        app.current_track_uri = "file:///music/test.mp3".into();
        let (_, rx) = tokio::sync::oneshot::channel::<(Option<String>, Vec<u8>)>();
        app.fetcher.album_art_pending = Some(rx);

        app.fetch_local_album_art();

        assert!(app.fetcher.album_art_pending.is_some());
    }

    #[tokio::test]
    async fn fetch_local_album_art_returns_early_when_cover_path_missing() {
        let mut app = App::new_for_test().await;
        app.current_track_uri = "file:///music/test.mp3".into();
        app.fetcher.last_art_uri.clear();
        app.state.playback.cover_path = None;

        app.fetch_local_album_art();

        assert!(app.fetcher.album_art_pending.is_none());
    }

    #[tokio::test]
    async fn album_art_decode_apply_skips_when_track_changed() {
        let mut app = App::new_for_test().await;
        app.current_track_uri = "spotify:track:new".into();
        app.state.playback.art_url = Some("https://img".into());

        let png_bytes: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, // signature
        ];

        let tx = app.app_event_tx.clone();
        let bytes = png_bytes.to_vec();
        let expected_uri = "spotify:track:old".to_string();
        let cover_path: Option<String> = None;
        let _ = tx.send(crate::app::deferred::AppEvent::apply(move |app| {
            if app.current_track_uri != expected_uri {
                return;
            }
            let decoded = image::load_from_memory(&bytes);
            assert!(decoded.is_err(), "truncated png must fail decode");
            let _ = cover_path;
        }));

        app.poll_app_events();
        assert!(app.state.album_art.is_none());
    }

    #[tokio::test]
    async fn album_art_apply_sets_state_and_skips_stale_uri() {
        let png = {
            let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([10, 200, 30, 255]));
            let mut buf = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgba8(img)
                .write_to(&mut buf, image::ImageFormat::Png)
                .unwrap();
            buf.into_inner()
        };

        let mut app = App::new_for_test().await;
        app.current_track_uri = "spotify:track:art".into();
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.fetcher.album_art_pending = Some(rx);
        tx.send((None, png.clone())).unwrap();

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            app.poll_album_art();
            app.poll_app_events();
            if app.state.album_art.is_some() {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "decode never landed");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        app.state.album_art = None;
        app.fetcher.last_art_uri = "spotify:track:art".into();
        let (tx2, rx2) = tokio::sync::oneshot::channel();
        app.fetcher.album_art_pending = Some(rx2);
        tx2.send((None, png)).unwrap();

        app.poll_album_art();
        app.current_track_uri = "spotify:track:other".into();
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        app.poll_app_events();
        app.poll_app_events();

        assert!(
            app.state.album_art.is_none(),
            "stale decode for an old uri must be dropped"
        );
    }

    #[tokio::test]
    async fn fetch_local_album_art_with_temp_file_sets_pending() {
        let dir = std::env::temp_dir().join("isi-music-test-art");
        let _ = std::fs::create_dir_all(&dir);
        let art_path = dir.join("cover.jpg");
        std::fs::write(&art_path, b"fake-image-bytes").unwrap();

        let mut app = App::new_for_test().await;
        app.current_track_uri = "file:///music/test.mp3".into();
        app.fetcher.last_art_uri.clear();
        app.state.playback.cover_path = Some(art_path.to_string_lossy().to_string());

        app.fetch_local_album_art();

        assert!(app.fetcher.album_art_pending.is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
