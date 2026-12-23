use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const TARGET_RATE: usize = 16_000;
const SPEECH_RMS_THRESHOLD: f32 = 0.008;
const VOICED_PACKETS_TO_TRIGGER: u32 = 2;
const SOFT_PAUSE_MS: u64 = 240;
const SILENCE_CUT_MS: u64 = 380;
const PRE_ROLL_SAMPLES: usize = TARGET_RATE / 5; // 200ms pre-roll
const OVERLAP_TAIL_SAMPLES: usize = (TARGET_RATE * 15) / 100; // 150ms overlap on forced split
const SOFT_MIN_SAMPLES: usize = (TARGET_RATE * 12) / 10; // 1.2s before soft breath-cut
const MAX_UTTERANCE_SAMPLES: usize = (TARGET_RATE * 35) / 10; // 3.5s hard cap
const MIN_UTTERANCE_SAMPLES: usize = (TARGET_RATE * 55) / 100; // 0.55s

struct SpeechVad {
    speech_buf: Vec<i16>,
    pre_roll: VecDeque<i16>,
    in_speech: bool,
    voiced_streak: u32,
    last_voice_at: Instant,
    last_level_sent: Instant,
    resample_pos: f64,
}

impl SpeechVad {
    fn new() -> Self {
        Self {
            speech_buf: Vec::with_capacity(MAX_UTTERANCE_SAMPLES),
            pre_roll: VecDeque::with_capacity(PRE_ROLL_SAMPLES + 512),
            in_speech: false,
            voiced_streak: 0,
            last_voice_at: Instant::now(),
            last_level_sent: Instant::now(),
            resample_pos: 0.0,
        }
    }

    fn tick_idle(&mut self, tx: &mpsc::UnboundedSender<AudioCaptureEvent>) {
        if self.in_speech && self.last_voice_at.elapsed() >= Duration::from_millis(SILENCE_CUT_MS) {
            self.flush(false, tx);
            self.in_speech = false;
        }
        if self.last_level_sent.elapsed() >= Duration::from_millis(120) {
            let _ = tx.send(AudioCaptureEvent::Level(0.0));
            self.last_level_sent = Instant::now();
        }
    }

    fn push_mono_f32(
        &mut self,
        mono: &[f32],
        src_rate: usize,
        tx: &mpsc::UnboundedSender<AudioCaptureEvent>,
    ) {
        let rms = compute_rms(mono);
        if self.last_level_sent.elapsed() >= Duration::from_millis(80) {
            let _ = tx.send(AudioCaptureEvent::Level((rms * 10.0).min(1.0)));
            self.last_level_sent = Instant::now();
        }

        if rms >= SPEECH_RMS_THRESHOLD {
            self.voiced_streak = self.voiced_streak.saturating_add(1);
            self.last_voice_at = Instant::now();
            if !self.in_speech && self.voiced_streak >= VOICED_PACKETS_TO_TRIGGER {
                self.in_speech = true;
                self.speech_buf.extend(self.pre_roll.iter().copied());
                self.pre_roll.clear();
            }
        } else {
            self.voiced_streak = 0;
        }

        if mono.is_empty() || src_rate == 0 {
            return;
        }

        let step = src_rate as f64 / TARGET_RATE as f64;
        let mut idx = self.resample_pos;
        while (idx as usize) < mono.len() {
            let s = mono[idx as usize].clamp(-1.0, 1.0);
            let sample = (s * i16::MAX as f32) as i16;
            if self.in_speech {
                self.speech_buf.push(sample);
            } else {
                if self.pre_roll.len() >= PRE_ROLL_SAMPLES {
                    self.pre_roll.pop_front();
                }
                self.pre_roll.push_back(sample);
            }
            idx += step;
        }
        self.resample_pos = idx - mono.len() as f64;

        if self.in_speech {
            let silence_ms = self.last_voice_at.elapsed().as_millis() as u64;
            let soft_cut = self.speech_buf.len() >= SOFT_MIN_SAMPLES && silence_ms >= SOFT_PAUSE_MS;
            let silence_end = silence_ms >= SILENCE_CUT_MS;
            let hard_cut = self.speech_buf.len() >= MAX_UTTERANCE_SAMPLES;

            if silence_end || soft_cut {
                self.flush(false, tx);
                self.in_speech = false;
            } else if hard_cut {
                // Keep a 150ms overlap tail so words straddling a hard cut are never sliced.
                self.flush(true, tx);
            }
        }
    }

    fn finish(&mut self, tx: &mpsc::UnboundedSender<AudioCaptureEvent>) {
        if self.in_speech {
            self.flush(false, tx);
            self.in_speech = false;
        }
    }

    fn flush(&mut self, keep_overlap: bool, tx: &mpsc::UnboundedSender<AudioCaptureEvent>) {
        if self.speech_buf.len() >= MIN_UTTERANCE_SAMPLES {
            let _ = tx.send(AudioCaptureEvent::SpeechPcm(self.speech_buf.clone()));
        }
        if keep_overlap && self.speech_buf.len() > OVERLAP_TAIL_SAMPLES {
            let start = self.speech_buf.len() - OVERLAP_TAIL_SAMPLES;
            let tail = self.speech_buf[start..].to_vec();
            self.speech_buf.clear();
            self.speech_buf.extend_from_slice(&tail);
        } else {
            self.speech_buf.clear();
        }
    }
}

fn compute_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f32 = samples.iter().map(|&x| x * x).sum();
    (sum_sq / samples.len() as f32).sqrt()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioSource {
    Loopback,
    Mic,
}

impl AudioSource {
    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "mic" | "microphone" => Self::Mic,
            _ => Self::Loopback,
        }
    }
}

#[derive(Debug, Clone)]
pub enum AudioCaptureEvent {
    Level(f32),
    /// Raw 16 kHz mono i16 PCM speech segment (can be concatenated/coalesced losslessly).
    SpeechPcm(Vec<i16>),
    Error(String),
}

/// Encode 16 kHz mono i16 PCM samples into a standard RIFF WAV byte buffer.
pub fn encode_wav_16k_mono(samples: &[i16]) -> Vec<u8> {
    let sample_rate: u32 = 16_000;
    let channels: u16 = 1;
    let bits_per_sample: u16 = 16;
    let byte_rate = sample_rate * u32::from(channels) * u32::from(bits_per_sample / 8);
    let block_align = channels * (bits_per_sample / 8);
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36 + data_bytes;

    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits_per_sample.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Spawn a background audio capture thread that emits live RMS levels and VAD-segmented 16 kHz WAV clips.
pub fn spawn_capture(
    source: AudioSource,
    stop: Arc<AtomicBool>,
    tx: mpsc::UnboundedSender<AudioCaptureEvent>,
) {
    std::thread::spawn(move || {
        #[cfg(target_os = "windows")]
        {
            if let Err(err) = imp::run_wasapi_capture(source, stop, &tx) {
                let _ = tx.send(AudioCaptureEvent::Error(err));
            }
        }
        #[cfg(target_os = "macos")]
        {
            if let Err(err) = macos_imp::run_macos_capture(source, stop, &tx) {
                let _ = tx.send(AudioCaptureEvent::Error(err));
            }
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let _ = (source, stop);
            let _ = tx.send(AudioCaptureEvent::Error(
                "当前平台暂不支持原生实时音频采集".to_string(),
            ));
        }
    });
}

#[cfg(target_os = "macos")]
mod macos_imp {
    use super::{AudioCaptureEvent, AudioSource, SpeechVad};
    use std::ffi::{c_char, c_int, c_void, CStr};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::sync::mpsc;

    type PcmCb = extern "C" fn(*const f32, usize, u32, *mut c_void);
    type ErrCb = extern "C" fn(*const c_char, *mut c_void);

    extern "C" {
        fn can_macos_audio_start(
            is_mic: c_int,
            on_pcm: PcmCb,
            on_err: ErrCb,
            ctx: *mut c_void,
        ) -> *mut c_void;
        fn can_macos_audio_stop(handle: *mut c_void);
    }

    struct CallbackCtx {
        vad: Mutex<SpeechVad>,
        tx: mpsc::UnboundedSender<AudioCaptureEvent>,
        stop: Arc<AtomicBool>,
    }

    extern "C" fn on_pcm_cb(
        samples: *const f32,
        frame_count: usize,
        sample_rate: u32,
        ctx_ptr: *mut c_void,
    ) {
        if samples.is_null() || frame_count == 0 || ctx_ptr.is_null() {
            return;
        }
        let ctx = unsafe { &*(ctx_ptr as *const CallbackCtx) };
        if ctx.stop.load(Ordering::Relaxed) {
            return;
        }
        let slice = unsafe { std::slice::from_raw_parts(samples, frame_count) };
        if let Ok(mut vad) = ctx.vad.lock() {
            vad.push_mono_f32(slice, sample_rate as usize, &ctx.tx);
        }
    }

    extern "C" fn on_err_cb(err_utf8: *const c_char, ctx_ptr: *mut c_void) {
        if ctx_ptr.is_null() {
            return;
        }
        let ctx = unsafe { &*(ctx_ptr as *const CallbackCtx) };
        let msg = if err_utf8.is_null() {
            "macOS 音频采集异常".to_string()
        } else {
            unsafe { CStr::from_ptr(err_utf8) }
                .to_string_lossy()
                .into_owned()
        };
        let _ = ctx.tx.send(AudioCaptureEvent::Error(msg));
        ctx.stop.store(true, Ordering::Relaxed);
    }

    pub fn run_macos_capture(
        source: AudioSource,
        stop: Arc<AtomicBool>,
        tx: &mpsc::UnboundedSender<AudioCaptureEvent>,
    ) -> Result<(), String> {
        let is_mic = match source {
            AudioSource::Mic => 1,
            AudioSource::Loopback => 0,
        };
        let ctx_box = Box::new(CallbackCtx {
            vad: Mutex::new(SpeechVad::new()),
            tx: tx.clone(),
            stop: Arc::clone(&stop),
        });
        let ctx_ptr = Box::into_raw(ctx_box);
        let handle =
            unsafe { can_macos_audio_start(is_mic, on_pcm_cb, on_err_cb, ctx_ptr as *mut c_void) };
        if handle.is_null() {
            unsafe { drop(Box::from_raw(ctx_ptr)) };
            return Err("无法启动 macOS 音频采集会话".to_string());
        }

        while !stop.load(Ordering::Relaxed) {
            if let Ok(mut vad) = unsafe { &*ctx_ptr }.vad.lock() {
                vad.tick_idle(tx);
            }
            std::thread::sleep(Duration::from_millis(40));
        }

        unsafe {
            can_macos_audio_stop(handle);
            // Allow any in-flight GCD callback that already entered to observe stop=true.
            std::thread::sleep(Duration::from_millis(60));
            let ctx = Box::from_raw(ctx_ptr);
            if let Ok(mut vad) = ctx.vad.lock() {
                vad.finish(tx);
            };
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::{AudioCaptureEvent, AudioSource, SpeechVad};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::mpsc;
    use windows::Win32::Media::Audio::{
        eCapture, eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
        MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED,
    };

    pub fn run_wasapi_capture(
        source: AudioSource,
        stop: Arc<AtomicBool>,
        tx: &mpsc::UnboundedSender<AudioCaptureEvent>,
    ) -> Result<(), String> {
        unsafe {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            let should_uninit = hr.is_ok();
            let result = run_wasapi_inner(source, stop, tx);
            if should_uninit {
                CoUninitialize();
            }
            result
        }
    }

    unsafe fn run_wasapi_inner(
        source: AudioSource,
        stop: Arc<AtomicBool>,
        tx: &mpsc::UnboundedSender<AudioCaptureEvent>,
    ) -> Result<(), String> {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("初始化 WASAPI 设备枚举器失败：{e}"))?;

        let data_flow = match source {
            AudioSource::Loopback => eRender,
            AudioSource::Mic => eCapture,
        };
        let device = enumerator
            .GetDefaultAudioEndpoint(data_flow, eConsole)
            .map_err(|e| format!("未找到默认音频设备：{e}"))?;

        let audio_client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| format!("激活音频客户端失败：{e}"))?;

        let mix_fmt_ptr: *mut WAVEFORMATEX = audio_client
            .GetMixFormat()
            .map_err(|e| format!("获取设备音频格式失败：{e}"))?;

        let mix_fmt = *mix_fmt_ptr;
        let src_rate = mix_fmt.nSamplesPerSec as usize;
        let channels = mix_fmt.nChannels.max(1) as usize;
        let bits = mix_fmt.wBitsPerSample;
        let is_float = detect_is_float(mix_fmt_ptr, mix_fmt);

        let stream_flags = match source {
            AudioSource::Loopback => AUDCLNT_STREAMFLAGS_LOOPBACK,
            AudioSource::Mic => 0,
        };

        // 100ms buffer duration in 100-nanosecond units
        let buffer_duration_hns: i64 = 1_000_000;
        let init_res = audio_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            stream_flags,
            buffer_duration_hns,
            0,
            mix_fmt_ptr,
            None,
        );
        CoTaskMemFree(Some(mix_fmt_ptr as *const _));
        init_res.map_err(|e| format!("初始化 WASAPI 流失败：{e}"))?;

        let capture_client: IAudioCaptureClient = audio_client
            .GetService()
            .map_err(|e| format!("获取 WASAPI 采集接口失败：{e}"))?;

        audio_client
            .Start()
            .map_err(|e| format!("启动音频采集失败：{e}"))?;

        let mut vad = SpeechVad::new();

        while !stop.load(Ordering::Relaxed) {
            let mut packet_len = capture_client.GetNextPacketSize().unwrap_or(0);
            if packet_len == 0 {
                // Check silence timeout even when no new loopback packets arrive (e.g. speaker paused).
                vad.tick_idle(tx);
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }

            while packet_len > 0 && !stop.load(Ordering::Relaxed) {
                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let mut num_frames: u32 = 0;
                let mut flags: u32 = 0;

                if capture_client
                    .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                    .is_err()
                {
                    break;
                }

                let frames = num_frames as usize;
                let silent =
                    (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0 || data_ptr.is_null();

                let mono = if silent || frames == 0 {
                    vec![0.0f32; frames]
                } else {
                    decode_to_mono_f32(data_ptr, frames, channels, bits, is_float)
                };

                let _ = capture_client.ReleaseBuffer(num_frames);
                vad.push_mono_f32(&mono, src_rate, tx);

                packet_len = capture_client.GetNextPacketSize().unwrap_or(0);
            }
        }

        vad.finish(tx);
        let _ = audio_client.Stop();
        Ok(())
    }

    unsafe fn detect_is_float(ptr: *const WAVEFORMATEX, fmt: WAVEFORMATEX) -> bool {
        const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
        const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
        if fmt.wFormatTag == WAVE_FORMAT_IEEE_FLOAT {
            return true;
        }
        if fmt.wFormatTag == WAVE_FORMAT_EXTENSIBLE && fmt.cbSize >= 22 {
            let ext = *(ptr as *const WAVEFORMATEXTENSIBLE);
            // KSDATAFORMAT_SUBTYPE_IEEE_FLOAT = {00000003-0000-0010-8000-00aa00389b71}
            let sub = ext.SubFormat;
            return sub.data1 == 3 && sub.data2 == 0 && sub.data3 == 0x10;
        }
        false
    }

    unsafe fn decode_to_mono_f32(
        data: *const u8,
        frames: usize,
        channels: usize,
        bits: u16,
        is_float: bool,
    ) -> Vec<f32> {
        let mut mono = Vec::with_capacity(frames);
        if is_float && bits == 32 {
            let slice = std::slice::from_raw_parts(data as *const f32, frames * channels);
            for f in 0..frames {
                let mut sum = 0.0f32;
                for c in 0..channels {
                    sum += slice[f * channels + c];
                }
                mono.push(sum / channels as f32);
            }
        } else if bits == 16 {
            let slice = std::slice::from_raw_parts(data as *const i16, frames * channels);
            for f in 0..frames {
                let mut sum = 0.0f32;
                for c in 0..channels {
                    sum += slice[f * channels + c] as f32 / 32768.0;
                }
                mono.push(sum / channels as f32);
            }
        } else {
            mono.resize(frames, 0.0);
        }
        mono
    }
}
