use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::audio::audio_sink::AnalyzerHandle;

pub struct MonitorCapture {
    child: Child,
    shutdown: Arc<AtomicBool>,
}

fn default_monitor_source() -> Option<String> {
    let out = Command::new("pactl")
        .arg("get-default-sink")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let sink = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if sink.is_empty() {
        return None;
    }
    Some(format!("{sink}.monitor"))
}

impl MonitorCapture {
    pub fn spawn(analyzer: AnalyzerHandle) -> Option<Self> {
        let source = default_monitor_source()?;
        let mut child = Command::new("parec")
            .arg("--device")
            .arg(&source)
            .arg("--format=s16le")
            .arg("--rate=44100")
            .arg("--channels=1")
            .arg("--latency-msec=50")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;

        let Some(mut stdout) = child.stdout.take() else {
            let _ = child.kill();
            return None;
        };

        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_thread = Arc::clone(&shutdown);
        std::thread::Builder::new()
            .name("pw-monitor-capture".into())
            .spawn(move || {
                let mut buf = [0u8; 8192];
                loop {
                    if shutdown_thread.load(Ordering::Relaxed) {
                        break;
                    }
                    match stdout.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            for chunk in buf[..n].as_chunks::<2>().0 {
                                let sample = i16::from_le_bytes(*chunk);
                                analyzer.push_mono(sample as f32 / 32768.0);
                            }
                        }
                        Err(_) => break,
                    }
                }
            })
            .ok()?;

        Some(Self { child, shutdown })
    }
}

impl Drop for MonitorCapture {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
