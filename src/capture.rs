use std::ffi::c_void;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::dsp::StateChunk;

pub const DATA_DIR: &str = r"C:\ProgramData\ApoSpectralDenoiser";
pub const PROFILE_PATH: &str = r"C:\ProgramData\ApoSpectralDenoiser\profile.bin";
pub const CAPTURE_FLAG_PATH: &str = r"C:\ProgramData\ApoSpectralDenoiser\capture.flag";

#[inline]
pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn ensure_data_dir() -> std::io::Result<()> {
    fs::create_dir_all(DATA_DIR)
}

/// Write `capture.flag` atomically so live `audiodg.exe` workers bypass subtraction
/// during profile calibration. Automatically removed when dropped.
pub struct CaptureFlagGuard;

impl CaptureFlagGuard {
    pub fn acquire() -> Self {
        let _ = ensure_data_dir();
        let tmp = format!("{CAPTURE_FLAG_PATH}.tmp");
        let ts = now_epoch_ms().to_string();
        if fs::write(&tmp, ts.as_bytes()).is_ok() {
            let _ = fs::rename(&tmp, CAPTURE_FLAG_PATH);
        } else {
            let _ = fs::write(CAPTURE_FLAG_PATH, ts.as_bytes());
        }
        Self
    }
}

impl Drop for CaptureFlagGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(CAPTURE_FLAG_PATH);
    }
}

pub fn is_capture_flag_active() -> bool {
    let Ok(bytes) = fs::read_to_string(CAPTURE_FLAG_PATH) else {
        return false;
    };
    let Ok(ts) = bytes.trim().parse::<u64>() else {
        return false;
    };
    let now = now_epoch_ms();
    now.saturating_sub(ts) < 15_000
}

pub fn save_profile_atomic(chunk: &StateChunk) -> std::io::Result<()> {
    ensure_data_dir()?;
    let bytes = chunk.serialize();
    let pid = std::process::id();
    let tmp = PathBuf::from(format!("{PROFILE_PATH}.{pid}.tmp"));
    fs::write(&tmp, &bytes)?;
    fs::rename(&tmp, PROFILE_PATH)?;
    Ok(())
}

pub fn load_profile_from_disk() -> Option<(StateChunk, SystemTime)> {
    let meta = fs::metadata(PROFILE_PATH).ok()?;
    let mtime = meta.modified().ok()?;
    let bytes = fs::read(PROFILE_PATH).ok()?;
    let chunk = StateChunk::deserialize(&bytes)?;
    Some((chunk, mtime))
}

pub fn profile_mtime() -> Option<SystemTime> {
    fs::metadata(PROFILE_PATH).ok()?.modified().ok()
}

// --- Direct winmm.dll FFI ---

#[repr(C)]
#[derive(Clone, Copy)]
struct WAVEFORMATEX {
    w_format_tag: u16,
    n_channels: u16,
    n_samples_per_sec: u32,
    n_avg_bytes_per_sec: u32,
    n_block_align: u16,
    w_bits_per_sample: u16,
    cb_size: u16,
}

#[repr(C)]
struct WAVEHDR {
    lp_data: *mut u8,
    dw_buffer_length: u32,
    dw_bytes_recorded: u32,
    dw_user: usize,
    dw_flags: u32,
    dw_loops: u32,
    lp_next: *mut WAVEHDR,
    reserved: usize,
}

#[repr(C)]
struct WAVEINCAPSW {
    w_mid: u16,
    w_pid: u16,
    v_driver_version: u32,
    sz_pname: [u16; 32],
    dw_formats: u32,
    w_channels: u16,
    w_reserved1: u16,
}

const WHDR_DONE: u32 = 0x0000_0001;
const WAVE_FORMAT_PCM: u16 = 1;

#[link(name = "winmm")]
extern "system" {
    fn waveInGetNumDevs() -> u32;
    fn waveInGetDevCapsW(u_device_id: usize, pwic: *mut WAVEINCAPSW, cbwic: u32) -> u32;
    fn waveInOpen(
        phwi: *mut *mut c_void,
        u_device_id: u32,
        pwfx: *const WAVEFORMATEX,
        dw_callback: usize,
        dw_instance: usize,
        fdw_open: u32,
    ) -> u32;
    fn waveInPrepareHeader(hwi: *mut c_void, pwh: *mut WAVEHDR, cbwh: u32) -> u32;
    fn waveInUnprepareHeader(hwi: *mut c_void, pwh: *mut WAVEHDR, cbwh: u32) -> u32;
    fn waveInAddBuffer(hwi: *mut c_void, pwh: *mut WAVEHDR, cbwh: u32) -> u32;
    fn waveInStart(hwi: *mut c_void) -> u32;
    fn waveInStop(hwi: *mut c_void) -> u32;
    fn waveInReset(hwi: *mut c_void) -> u32;
    fn waveInClose(hwi: *mut c_void) -> u32;
}

pub fn list_capture_devices() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    unsafe {
        let count = waveInGetNumDevs();
        for i in 0..count {
            let mut caps: WAVEINCAPSW = std::mem::zeroed();
            let rc = waveInGetDevCapsW(
                i as usize,
                &mut caps,
                std::mem::size_of::<WAVEINCAPSW>() as u32,
            );
            if rc == 0 {
                let end = caps
                    .sz_pname
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(caps.sz_pname.len());
                let name = String::from_utf16_lossy(&caps.sz_pname[..end]);
                out.push((i, name));
            }
        }
    }
    out
}

pub fn preferred_device_index(devices: &[(u32, String)]) -> usize {
    devices
        .iter()
        .position(|(_, name)| name.to_ascii_lowercase().contains("samson meteor"))
        .unwrap_or(0)
}

/// Record stereo 16-bit PCM in ~100 ms chunks while reporting progress + chunk PCM
/// for live spectrum feedback. Stops early cleanly if `should_stop()` returns `true`.
pub fn record_pcm_for_profile<F, S>(
    device_id: u32,
    sample_rate: u32,
    seconds: f32,
    mut on_chunk: F,
    should_stop: S,
) -> Result<(Vec<f32>, Vec<f32>), String>
where
    F: FnMut(f32, f32, &[f32], &[f32]),
    S: Fn() -> bool,
{
    let _guard = CaptureFlagGuard::acquire();
    // Wait briefly so audiodg.exe watcher observes capture.flag and bypasses denoising
    std::thread::sleep(Duration::from_millis(200));

    let channels = 2u16;
    let block_align = channels * 2;
    let fmt = WAVEFORMATEX {
        w_format_tag: WAVE_FORMAT_PCM,
        n_channels: channels,
        n_samples_per_sec: sample_rate,
        n_avg_bytes_per_sec: sample_rate * (block_align as u32),
        n_block_align: block_align,
        w_bits_per_sample: 16,
        cb_size: 0,
    };

    let mut hwi: *mut c_void = std::ptr::null_mut();
    let rc = unsafe { waveInOpen(&mut hwi, device_id, &fmt, 0, 0, 0) };
    if rc != 0 || hwi.is_null() {
        return Err(format!("waveInOpen failed (err {rc})"));
    }

    let total_frames = ((sample_rate as f32) * seconds.clamp(0.5, 15.0)) as usize;
    let chunk_frames = ((sample_rate as usize) / 10).max(512); // ~100 ms
    let chunk_bytes = chunk_frames * (block_align as usize);
    let mut raw_buf = vec![0u8; chunk_bytes];

    let mut pcm_l = Vec::with_capacity(total_frames);
    let mut pcm_r = Vec::with_capacity(total_frames);
    let mut chunk_l = Vec::with_capacity(chunk_frames);
    let mut chunk_r = Vec::with_capacity(chunk_frames);

    let result = (|| -> Result<(), String> {
        while pcm_l.len() < total_frames {
            if !pcm_l.is_empty() && should_stop() {
                break;
            }
            let mut hdr: WAVEHDR = unsafe { std::mem::zeroed() };
            hdr.lp_data = raw_buf.as_mut_ptr();
            hdr.dw_buffer_length = chunk_bytes as u32;

            let rc = unsafe {
                waveInPrepareHeader(hwi, &mut hdr, std::mem::size_of::<WAVEHDR>() as u32)
            };
            if rc != 0 {
                return Err(format!("waveInPrepareHeader failed (err {rc})"));
            }

            let rc = unsafe { waveInAddBuffer(hwi, &mut hdr, std::mem::size_of::<WAVEHDR>() as u32) };
            if rc != 0 {
                unsafe {
                    waveInUnprepareHeader(hwi, &mut hdr, std::mem::size_of::<WAVEHDR>() as u32);
                }
                return Err(format!("waveInAddBuffer failed (err {rc})"));
            }

            if pcm_l.is_empty() {
                let rc = unsafe { waveInStart(hwi) };
                if rc != 0 {
                    unsafe {
                        waveInReset(hwi);
                        waveInUnprepareHeader(hwi, &mut hdr, std::mem::size_of::<WAVEHDR>() as u32);
                    }
                    return Err(format!("waveInStart failed (err {rc})"));
                }
            }

            let mut waited_ms = 0u32;
            while (unsafe { std::ptr::read_volatile(&hdr.dw_flags) } & WHDR_DONE) == 0
                && waited_ms < 2000
            {
                std::thread::sleep(Duration::from_millis(10));
                waited_ms += 10;
            }

            unsafe {
                waveInUnprepareHeader(hwi, &mut hdr, std::mem::size_of::<WAVEHDR>() as u32);
            }

            let recorded_bytes = (hdr.dw_bytes_recorded as usize).min(chunk_bytes);
            let frames = recorded_bytes / (block_align as usize);
            if frames == 0 {
                return Err("No audio received from capture device".to_string());
            }

            chunk_l.clear();
            chunk_r.clear();
            for i in 0..frames {
                let off = i * 4;
                let s_l = i16::from_le_bytes([raw_buf[off], raw_buf[off + 1]]) as f32 / 32768.0;
                let s_r = i16::from_le_bytes([raw_buf[off + 2], raw_buf[off + 3]]) as f32 / 32768.0;
                pcm_l.push(s_l);
                pcm_r.push(s_r);
                chunk_l.push(s_l);
                chunk_r.push(s_r);
            }
            let elapsed_secs = pcm_l.len() as f32 / sample_rate as f32;
            let progress = (pcm_l.len() as f32 / total_frames as f32).clamp(0.0, 1.0);
            on_chunk(progress, elapsed_secs, &chunk_l, &chunk_r);
        }
        Ok(())
    })();

    unsafe {
        waveInStop(hwi);
        waveInReset(hwi);
        waveInClose(hwi);
    }

    result?;
    Ok((pcm_l, pcm_r))
}
