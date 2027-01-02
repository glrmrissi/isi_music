#[cfg(not(windows))]
mod imp {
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
}

#[cfg(windows)]
mod imp {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use windows::Win32::Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
        AUDCLNT_STREAMFLAGS_LOOPBACK, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
        MMDeviceEnumerator, WAVE_FORMAT_PCM, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, eConsole, eRender,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize,
    };
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

    use crate::audio::audio_sink::AnalyzerHandle;

    const TARGET_RATE: u32 = 44100;
    const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
    const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: windows::core::GUID =
        windows::core::GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
    const KSDATAFORMAT_SUBTYPE_PCM: windows::core::GUID =
        windows::core::GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);

    enum SampleFormat {
        F32,
        I16,
        I32,
    }

    struct ComGuard;
    impl Drop for ComGuard {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }

    struct CoTaskMemGuard(*const core::ffi::c_void);
    impl Drop for CoTaskMemGuard {
        fn drop(&mut self) {
            unsafe {
                CoTaskMemFree(Some(self.0));
            }
        }
    }

    struct EventGuard(windows::Win32::Foundation::HANDLE);
    impl Drop for EventGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = windows_sys::Win32::Foundation::CloseHandle(self.0.0);
            }
        }
    }

    struct StopGuard<'a>(&'a IAudioClient);
    impl Drop for StopGuard<'_> {
        fn drop(&mut self) {
            unsafe {
                let _ = self.0.Stop();
            }
        }
    }

    unsafe fn detect_sample_format(
        format_ptr: *const WAVEFORMATEX,
    ) -> Option<(SampleFormat, usize, u32, usize)> {
        let format = unsafe { format_ptr.read_unaligned() };
        let channels = format.nChannels as usize;
        let input_rate = format.nSamplesPerSec;
        let block_align = format.nBlockAlign as usize;
        if channels == 0 || input_rate == 0 || block_align == 0 {
            return None;
        }
        let bits = format.wBitsPerSample;
        let tag = format.wFormatTag;
        let min_i16 = channels.checked_mul(2)?;
        let min_f32 = channels.checked_mul(4)?;
        let sample_fmt = if tag == WAVE_FORMAT_IEEE_FLOAT {
            (bits == 32 && block_align >= min_f32).then_some(SampleFormat::F32)
        } else if tag == WAVE_FORMAT_PCM as u16 {
            match bits {
                16 if block_align >= min_i16 => Some(SampleFormat::I16),
                32 if block_align >= min_f32 => Some(SampleFormat::I32),
                _ => None,
            }
        } else if tag == WAVE_FORMAT_EXTENSIBLE && format.cbSize >= 22 {
            let ext = unsafe { format_ptr.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned() };
            let sub = ext.SubFormat;
            if sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT && bits == 32 && block_align >= min_f32 {
                Some(SampleFormat::F32)
            } else if sub == KSDATAFORMAT_SUBTYPE_PCM {
                match bits {
                    16 if block_align >= min_i16 => Some(SampleFormat::I16),
                    32 if block_align >= min_f32 => Some(SampleFormat::I32),
                    _ => None,
                }
            } else {
                None
            }
        } else {
            None
        }?;
        Some((sample_fmt, channels, input_rate, block_align))
    }

    pub struct MonitorCapture {
        shutdown: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    struct LinearResampler {
        ratio: f64,
        next_out_pos: f64,
        index: u64,
        prev: f32,
    }

    impl LinearResampler {
        fn new(input_rate: u32) -> Self {
            Self {
                ratio: input_rate as f64 / TARGET_RATE as f64,
                next_out_pos: 0.0,
                index: 0,
                prev: 0.0,
            }
        }

        fn push(&mut self, sample: f32, emit: &mut dyn FnMut(f32)) {
            if self.index == 0 {
                self.prev = sample;
                self.next_out_pos = 1.0;
                self.index = 1;
                return;
            }
            self.index += 1;
            let n = self.index as f64;
            while self.next_out_pos <= n {
                let frac = (self.next_out_pos - (n - 1.0)).clamp(0.0, 1.0) as f32;
                emit(self.prev + (sample - self.prev) * frac);
                self.next_out_pos += self.ratio;
            }
            self.prev = sample;
        }
    }

    unsafe fn capture_loop(analyzer: AnalyzerHandle, shutdown: Arc<AtomicBool>) {
        unsafe {
            if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                return;
            }
            let _com = ComGuard;
            let enumerator: IMMDeviceEnumerator =
                match CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) {
                    Ok(e) => e,
                    Err(_) => return,
                };
            let device = match enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
                Ok(d) => d,
                Err(_) => return,
            };
            let client: IAudioClient = match device.Activate(CLSCTX_ALL, None) {
                Ok(c) => c,
                Err(_) => return,
            };
            let format_ptr = match client.GetMixFormat() {
                Ok(f) => f,
                Err(_) => return,
            };
            let _format = CoTaskMemGuard(format_ptr.cast());
            let Some((sample_fmt, channels, input_rate, block_align)) =
                detect_sample_format(format_ptr)
            else {
                return;
            };
            let event = match CreateEventW(None, false, false, None) {
                Ok(e) => e,
                Err(_) => return,
            };
            let _event = EventGuard(event);
            let flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
            if client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    flags,
                    200_000,
                    0,
                    format_ptr,
                    None,
                )
                .is_err()
            {
                return;
            }
            if client.SetEventHandle(event).is_err() {
                return;
            }
            let capture: IAudioCaptureClient = match client.GetService() {
                Ok(c) => c,
                Err(_) => return,
            };
            if client.Start().is_err() {
                return;
            }
            let _stop = StopGuard(&client);

            let mut resampler = LinearResampler::new(input_rate);
            while !shutdown.load(Ordering::Relaxed) {
                if WaitForSingleObject(event, 200).0 == u32::MAX {
                    break;
                }
                loop {
                    let packet = match capture.GetNextPacketSize() {
                        Ok(p) => p,
                        Err(_) => break,
                    };
                    if packet == 0 {
                        break;
                    }
                    let mut data = std::ptr::null_mut();
                    let mut frames = 0u32;
                    let mut buf_flags = 0u32;
                    if capture
                        .GetBuffer(&mut data, &mut frames, &mut buf_flags, None, None)
                        .is_err()
                    {
                        break;
                    }
                    let silent =
                        buf_flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null();
                    let mut emit = |s: f32| analyzer.push_mono(s);
                    for frame in 0..frames as usize {
                        let mono = if silent {
                            0.0
                        } else {
                            let base = data.add(frame * block_align);
                            let mut sum = 0.0f32;
                            for ch in 0..channels {
                                let sample = match sample_fmt {
                                    SampleFormat::F32 => {
                                        std::ptr::read_unaligned(base.add(ch * 4) as *const f32)
                                    }
                                    SampleFormat::I16 => {
                                        std::ptr::read_unaligned(base.add(ch * 2) as *const i16)
                                            as f32
                                            / 32768.0
                                    }
                                    SampleFormat::I32 => {
                                        std::ptr::read_unaligned(base.add(ch * 4) as *const i32)
                                            as f32
                                            / 2_147_483_648.0
                                    }
                                };
                                sum += sample;
                            }
                            sum / channels as f32
                        };
                        resampler.push(mono, &mut emit);
                    }
                    let _ = capture.ReleaseBuffer(frames);
                }
            }
        }
    }

    impl MonitorCapture {
        pub fn spawn(analyzer: AnalyzerHandle) -> Option<Self> {
            let shutdown = Arc::new(AtomicBool::new(false));
            let shutdown_thread = Arc::clone(&shutdown);
            let thread = std::thread::Builder::new()
                .name("wasapi-loopback-capture".into())
                .spawn(move || unsafe { capture_loop(analyzer, shutdown_thread) })
                .ok()?;
            Some(Self {
                shutdown,
                thread: Some(thread),
            })
        }
    }

    impl Drop for MonitorCapture {
        fn drop(&mut self) {
            self.shutdown.store(true, Ordering::Relaxed);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
}

pub use imp::MonitorCapture;
