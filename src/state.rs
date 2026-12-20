use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use crate::capture::{
    is_capture_flag_active, load_profile_from_disk, now_epoch_ms, profile_mtime,
    save_profile_atomic,
};
use crate::dsp::{
    default_params, LatencyMode, StateChunk, MIN_PROFILE_DB, NUM_PARAMS, PARAM_LATENCY,
    PROFILE_BINS, SPECTRUM_BARS,
};
use crate::i18n::{load_ui_lang, save_ui_lang, StatusKind, UiLang};

pub type HostCallback = unsafe extern "C" fn(
    effect: *mut c_void,
    opcode: i32,
    index: i32,
    value: isize,
    ptr: *mut c_void,
    opt: f32,
) -> isize;

pub const AUDIO_MASTER_AUTOMATE: i32 = 0;
pub const AUDIO_MASTER_VERSION: i32 = 1;
pub const AUDIO_MASTER_IO_CHANGED: i32 = 13;
pub const AUDIO_MASTER_UPDATE_DISPLAY: i32 = 42;

pub struct ProfileSnapshot {
    pub valid: bool,
    pub timestamp_ms: u64,
    pub sample_rate: f32,
    pub bins_db: Box<[f32; PROFILE_BINS]>,
}

impl Default for ProfileSnapshot {
    fn default() -> Self {
        Self {
            valid: false,
            timestamp_ms: 0,
            sample_rate: 48000.0,
            bins_db: Box::new([MIN_PROFILE_DB; PROFILE_BINS]),
        }
    }
}

pub struct SharedState {
    pub params: [AtomicU32; NUM_PARAMS],
    pub sample_rate_bits: AtomicU32,
    pub profile_gen: AtomicU64,
    pub profile_valid: AtomicBool,
    pub profile_timestamp_ms: AtomicU64,
    pub profile_sample_rate_bits: AtomicU32,
    pub profile_data: Mutex<ProfileSnapshot>,

    pub capture_bypass: AtomicBool,
    pub capturing: AtomicBool,
    pub capture_stop_requested: AtomicBool,
    pub capture_duration_secs: AtomicU32,
    pub capture_elapsed_bits: AtomicU32,
    pub capture_progress_bits: AtomicU32,
    pub ui_lang: AtomicU32,
    pub status: Mutex<StatusKind>,

    pub spectrum_bars_bits: [AtomicU32; SPECTRUM_BARS],
    pub last_audio_ms: AtomicU64,

    // Cached chunk bytes for effGetChunk pointer lifetime
    pub chunk_cache: Mutex<Vec<u8>>,

    // Watcher control
    pub stop_watcher: AtomicBool,
    pub last_disk_mtime: Mutex<Option<SystemTime>>,

    // Host callback registration for GUI notifications
    pub host_cb: Mutex<Option<(HostCallback, usize)>>,
}

impl SharedState {
    pub fn new() -> Arc<Self> {
        let defaults = default_params();
        let params: [AtomicU32; NUM_PARAMS] = std::array::from_fn(|i| AtomicU32::new(defaults[i].to_bits()));
        let spectrum_bars_bits: [AtomicU32; SPECTRUM_BARS] =
            std::array::from_fn(|_| AtomicU32::new((-100.0f32).to_bits()));

        Arc::new(Self {
            params,
            sample_rate_bits: AtomicU32::new(48000.0f32.to_bits()),
            profile_gen: AtomicU64::new(0),
            profile_valid: AtomicBool::new(false),
            profile_timestamp_ms: AtomicU64::new(0),
            profile_sample_rate_bits: AtomicU32::new(48000.0f32.to_bits()),
            profile_data: Mutex::new(ProfileSnapshot::default()),
            capture_bypass: AtomicBool::new(false),
            capturing: AtomicBool::new(false),
            capture_stop_requested: AtomicBool::new(false),
            capture_duration_secs: AtomicU32::new(5),
            capture_elapsed_bits: AtomicU32::new(0.0f32.to_bits()),
            capture_progress_bits: AtomicU32::new(0.0f32.to_bits()),
            ui_lang: AtomicU32::new(load_ui_lang() as u32),
            status: Mutex::new(StatusKind::NoProfile),
            spectrum_bars_bits,
            last_audio_ms: AtomicU64::new(0),
            chunk_cache: Mutex::new(Vec::new()),
            stop_watcher: AtomicBool::new(false),
            last_disk_mtime: Mutex::new(None),
            host_cb: Mutex::new(None),
        })
    }

    #[inline]
    pub fn get_param(&self, idx: usize) -> f32 {
        if idx < NUM_PARAMS {
            f32::from_bits(self.params[idx].load(Ordering::Relaxed))
        } else {
            0.0
        }
    }

    #[inline]
    pub fn get_all_params(&self) -> [f32; NUM_PARAMS] {
        std::array::from_fn(|i| f32::from_bits(self.params[i].load(Ordering::Relaxed)))
    }

    pub fn set_param(&self, idx: usize, value: f32) -> bool {
        if idx >= NUM_PARAMS {
            return false;
        }
        let v = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
        let old = f32::from_bits(self.params[idx].swap(v.to_bits(), Ordering::Relaxed));
        if idx == PARAM_LATENCY {
            return LatencyMode::from_param(old) != LatencyMode::from_param(v);
        }
        false
    }

    #[inline]
    pub fn sample_rate(&self) -> f32 {
        f32::from_bits(self.sample_rate_bits.load(Ordering::Relaxed)).max(8000.0)
    }

    #[inline]
    pub fn set_sample_rate(&self, sr: f32) {
        if sr.is_finite() && sr >= 8000.0 && sr <= 384000.0 {
            self.sample_rate_bits.store(sr.to_bits(), Ordering::Relaxed);
        }
    }

    pub fn update_spectrum(&self, bars: &[f32; SPECTRUM_BARS]) {
        for (i, &db) in bars.iter().enumerate() {
            self.spectrum_bars_bits[i].store(db.clamp(-100.0, 0.0).to_bits(), Ordering::Relaxed);
        }
        self.last_audio_ms.store(now_epoch_ms(), Ordering::Relaxed);
    }

    pub fn read_spectrum(&self) -> ([f32; SPECTRUM_BARS], bool) {
        let last = self.last_audio_ms.load(Ordering::Relaxed);
        let active = now_epoch_ms().saturating_sub(last) < 600;
        let bars = std::array::from_fn(|i| {
            f32::from_bits(self.spectrum_bars_bits[i].load(Ordering::Relaxed))
        });
        (bars, active)
    }

    #[inline]
    pub fn ui_lang(&self) -> UiLang {
        UiLang::from_u32(self.ui_lang.load(Ordering::Relaxed))
    }

    pub fn set_ui_lang(&self, lang: UiLang) {
        self.ui_lang.store(lang as u32, Ordering::Relaxed);
        save_ui_lang(lang);
    }

    pub fn set_status(&self, kind: StatusKind) {
        if let Ok(mut s) = self.status.lock() {
            *s = kind;
        }
    }

    pub fn get_status(&self) -> (String, bool) {
        let lang = self.ui_lang();
        if let Ok(s) = self.status.lock() {
            (s.format(lang), s.is_error())
        } else {
            (String::new(), false)
        }
    }

    pub fn set_profile_and_optionally_save(
        &self,
        valid: bool,
        timestamp_ms: u64,
        sample_rate: f32,
        bins_db: Box<[f32; PROFILE_BINS]>,
        save_to_disk: bool,
    ) {
        if let Ok(mut p) = self.profile_data.lock() {
            p.valid = valid;
            p.timestamp_ms = timestamp_ms;
            p.sample_rate = sample_rate;
            p.bins_db = bins_db;
        }
        self.profile_valid.store(valid, Ordering::Release);
        self.profile_timestamp_ms.store(timestamp_ms, Ordering::Release);
        self.profile_sample_rate_bits.store(sample_rate.to_bits(), Ordering::Release);
        self.profile_gen.fetch_add(1, Ordering::Release);

        if valid {
            self.set_status(StatusKind::ProfileLoaded { sample_rate });
        } else {
            self.set_status(StatusKind::NoProfile);
        }

        if save_to_disk {
            let chunk = self.build_chunk();
            if save_profile_atomic(&chunk).is_ok() {
                if let Ok(mut m) = self.last_disk_mtime.lock() {
                    *m = profile_mtime();
                }
            }
        }
    }

    pub fn build_chunk(&self) -> StateChunk {
        let params = self.get_all_params();
        let (valid, ts, sr, bins_db) = if let Ok(p) = self.profile_data.lock() {
            (p.valid, p.timestamp_ms, p.sample_rate, p.bins_db.clone())
        } else {
            (false, 0, self.sample_rate(), Box::new([MIN_PROFILE_DB; PROFILE_BINS]))
        };
        StateChunk {
            capture_timestamp_ms: ts,
            sample_rate: sr,
            params,
            profile_valid: valid,
            profile_db: bins_db,
        }
    }

    pub fn apply_chunk(&self, chunk: &StateChunk) {
        for (i, &v) in chunk.params.iter().enumerate() {
            self.params[i].store(v.to_bits(), Ordering::Relaxed);
        }
        if let Ok(mut p) = self.profile_data.lock() {
            p.valid = chunk.profile_valid;
            p.timestamp_ms = chunk.capture_timestamp_ms;
            p.sample_rate = chunk.sample_rate;
            p.bins_db = chunk.profile_db.clone();
        }
        self.profile_valid.store(chunk.profile_valid, Ordering::Release);
        self.profile_timestamp_ms
            .store(chunk.capture_timestamp_ms, Ordering::Release);
        self.profile_sample_rate_bits
            .store(chunk.sample_rate.to_bits(), Ordering::Release);
        self.profile_gen.fetch_add(1, Ordering::Release);

        if chunk.profile_valid {
            self.set_status(StatusKind::ProfileLoaded {
                sample_rate: chunk.sample_rate,
            });
        } else {
            self.set_status(StatusKind::NoProfile);
        }
    }

    pub fn notify_host_param(&self, idx: usize, value: f32, io_changed: bool) {
        let cb_info = self.host_cb.lock().ok().and_then(|g| *g);
        if let Some((cb, eff_ptr)) = cb_info {
            let eff = eff_ptr as *mut c_void;
            unsafe {
                cb(eff, AUDIO_MASTER_AUTOMATE, idx as i32, 0, std::ptr::null_mut(), value);
                if io_changed {
                    cb(eff, AUDIO_MASTER_IO_CHANGED, 0, 0, std::ptr::null_mut(), 0.0);
                }
                cb(eff, AUDIO_MASTER_UPDATE_DISPLAY, 0, 0, std::ptr::null_mut(), 0.0);
            }
        }
    }

    pub fn notify_host_display(&self) {
        let cb_info = self.host_cb.lock().ok().and_then(|g| *g);
        if let Some((cb, eff_ptr)) = cb_info {
            let eff = eff_ptr as *mut c_void;
            unsafe {
                cb(eff, AUDIO_MASTER_UPDATE_DISPLAY, 0, 0, std::ptr::null_mut(), 0.0);
            }
        }
    }

    /// Background watcher polling `capture.flag` and `profile.bin` off the audio thread.
    pub fn run_watcher_loop(state: Arc<Self>) {
        // Initial load check: if no valid profile yet in chunk, try loading profile.bin
        state.poll_disk_state(true);
        while !state.stop_watcher.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(150));
            if state.stop_watcher.load(Ordering::Relaxed) {
                break;
            }
            state.poll_disk_state(false);
        }
    }

    pub fn poll_disk_state(&self, allow_initial_fallback: bool) {
        let cap_active = is_capture_flag_active();
        self.capture_bypass.store(cap_active, Ordering::Relaxed);

        let cur_mtime = profile_mtime();
        let last_mtime = self.last_disk_mtime.lock().ok().and_then(|g| *g);
        let changed = cur_mtime.is_some() && cur_mtime != last_mtime;
        let need_initial = allow_initial_fallback && !self.profile_valid.load(Ordering::Relaxed);

        if changed || need_initial {
            if let Some((disk_chunk, mtime)) = load_profile_from_disk() {
                if let Ok(mut m) = self.last_disk_mtime.lock() {
                    *m = Some(mtime);
                }
                let current_ts = self.profile_timestamp_ms.load(Ordering::Relaxed);
                let current_valid = self.profile_valid.load(Ordering::Relaxed);
                let should_adopt = (disk_chunk.capture_timestamp_ms > current_ts)
                    || (need_initial && !current_valid && disk_chunk.profile_valid);
                if should_adopt {
                    self.set_profile_and_optionally_save(
                        disk_chunk.profile_valid,
                        disk_chunk.capture_timestamp_ms,
                        disk_chunk.sample_rate,
                        disk_chunk.profile_db,
                        false,
                    );
                }
            }
        }
    }
}
