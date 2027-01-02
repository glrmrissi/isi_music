use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct LocalTrack {
    pub path: PathBuf,
    pub uri: String,
    pub name: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    pub cover_path: Option<PathBuf>,
}

impl LocalTrack {
    pub fn uri_to_path(uri: &str) -> PathBuf {
        if let Some(s) = uri.strip_prefix("file://") {
            let normalized = if cfg!(windows)
                && s.len() >= 3
                && s.as_bytes()[0] == b'/'
                && s.as_bytes()[1].is_ascii_alphabetic()
                && s.as_bytes()[2] == b':'
            {
                &s[1..]
            } else {
                s
            };
            PathBuf::from(normalized)
        } else {
            PathBuf::from(uri)
        }
    }
}
