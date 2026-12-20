use std::ffi::c_void;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread::JoinHandle;

use crate::dsp::{
    param_display, param_name, LatencyMode, SpectralDenoiser, StateChunk, NUM_PARAMS,
    PARAM_LATENCY,
};
use crate::gui::{EditorWindow, GUI_HEIGHT, GUI_WIDTH};
use crate::state::{HostCallback, SharedState, AUDIO_MASTER_IO_CHANGED};

// --- VST 2.4 Constants ---
pub const K_EFFECT_MAGIC: i32 = 0x5673_7450; // 'VstP'
pub const UNIQUE_ID: i32 = 0x4153_444E; // 'ASDN'
pub const PLUGIN_VERSION: i32 = 1000;

pub const EFF_FLAGS_HAS_EDITOR: i32 = 1 << 0;
pub const EFF_FLAGS_CAN_REPLACING: i32 = 1 << 4;
pub const EFF_FLAGS_PROGRAM_CHUNKS: i32 = 1 << 5;

// Dispatcher opcodes
const EFF_OPEN: i32 = 0;
const EFF_CLOSE: i32 = 1;
const EFF_SET_PROGRAM: i32 = 2;
const EFF_GET_PROGRAM: i32 = 3;
const EFF_SET_PROGRAM_NAME: i32 = 4;
const EFF_GET_PROGRAM_NAME: i32 = 5;
const EFF_GET_PARAM_LABEL: i32 = 6;
const EFF_GET_PARAM_DISPLAY: i32 = 7;
const EFF_GET_PARAM_NAME: i32 = 8;
const EFF_SET_SAMPLE_RATE: i32 = 10;
const EFF_SET_BLOCK_SIZE: i32 = 11;
const EFF_MAINS_CHANGED: i32 = 12;
const EFF_EDIT_GET_RECT: i32 = 13;
const EFF_EDIT_OPEN: i32 = 14;
const EFF_EDIT_CLOSE: i32 = 15;
const EFF_EDIT_IDLE: i32 = 19;
const EFF_GET_CHUNK: i32 = 23;
const EFF_SET_CHUNK: i32 = 24;
const EFF_CAN_BE_AUTOMATED: i32 = 26;
const EFF_GET_EFFECT_NAME: i32 = 45;
const EFF_GET_VENDOR_STRING: i32 = 47;
const EFF_GET_PRODUCT_STRING: i32 = 48;
const EFF_GET_VENDOR_VERSION: i32 = 49;
const EFF_CAN_DO: i32 = 51;
const EFF_GET_TAIL_SIZE: i32 = 52;
const EFF_GET_VST_VERSION: i32 = 58;
const EFF_START_PROCESS: i32 = 71;
const EFF_STOP_PROCESS: i32 = 72;
const EFF_GET_NUM_MIDI_INPUT_CHANNELS: i32 = 78;
const EFF_GET_NUM_MIDI_OUTPUT_CHANNELS: i32 = 79;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ERect {
    pub top: i16,
    pub left: i16,
    pub bottom: i16,
    pub right: i16,
}

#[repr(C)]
pub struct AEffect {
    pub magic: i32,
    pub dispatcher: unsafe extern "C" fn(*mut AEffect, i32, i32, isize, *mut c_void, f32) -> isize,
    pub process: unsafe extern "C" fn(*mut AEffect, *const *const f32, *mut *mut f32, i32),
    pub set_parameter: unsafe extern "C" fn(*mut AEffect, i32, f32),
    pub get_parameter: unsafe extern "C" fn(*mut AEffect, i32) -> f32,
    pub num_programs: i32,
    pub num_params: i32,
    pub num_inputs: i32,
    pub num_outputs: i32,
    pub flags: i32,
    pub resvd1: isize,
    pub resvd2: isize,
    pub initial_delay: i32,
    pub real_qualities: i32,
    pub off_qualities: i32,
    pub io_ratio: f32,
    pub object: *mut c_void,
    pub user: *mut c_void,
    pub unique_id: i32,
    pub version: i32,
    pub process_replacing: unsafe extern "C" fn(*mut AEffect, *const *const f32, *mut *mut f32, i32),
    pub process_double_replacing: *const c_void,
    pub future: [u8; 56],
}

pub struct PluginInstance {
    pub effect: Box<AEffect>,
    pub state: Arc<SharedState>,
    pub host_cb: HostCallback,
    dsp: SpectralDenoiser,
    applied_profile_gen: u64,
    scratch_in_l: Vec<f32>,
    scratch_in_r: Vec<f32>,
    scratch_out_l: Vec<f32>,
    scratch_out_r: Vec<f32>,
    editor: Option<Box<EditorWindow>>,
    editor_rect: ERect,
    watcher_thread: Option<JoinHandle<()>>,
}

impl PluginInstance {
    pub fn create(host_cb: HostCallback) -> *mut AEffect {
        let state = SharedState::new();
        let initial_mode = LatencyMode::from_param(state.get_param(PARAM_LATENCY));
        let effect = Box::new(AEffect {
            magic: K_EFFECT_MAGIC,
            dispatcher: dispatcher_proc,
            process: process_deprecated_proc,
            set_parameter: set_parameter_proc,
            get_parameter: get_parameter_proc,
            num_programs: 1,
            num_params: NUM_PARAMS as i32,
            num_inputs: 2,
            num_outputs: 2,
            flags: EFF_FLAGS_HAS_EDITOR | EFF_FLAGS_CAN_REPLACING | EFF_FLAGS_PROGRAM_CHUNKS,
            resvd1: 0,
            resvd2: 0,
            initial_delay: initial_mode.win_size() as i32,
            real_qualities: 0,
            off_qualities: 0,
            io_ratio: 1.0,
            object: std::ptr::null_mut(),
            user: std::ptr::null_mut(),
            unique_id: UNIQUE_ID,
            version: PLUGIN_VERSION,
            process_replacing: process_replacing_proc,
            process_double_replacing: std::ptr::null(),
            future: [0u8; 56],
        });

        let mut inst = Box::new(PluginInstance {
            effect,
            state,
            host_cb,
            dsp: SpectralDenoiser::new(48000.0),
            applied_profile_gen: 0,
            scratch_in_l: vec![0.0f32; 4096],
            scratch_in_r: vec![0.0f32; 4096],
            scratch_out_l: vec![0.0f32; 4096],
            scratch_out_r: vec![0.0f32; 4096],
            editor: None,
            editor_rect: ERect {
                top: 0,
                left: 0,
                bottom: GUI_HEIGHT as i16,
                right: GUI_WIDTH as i16,
            },
            watcher_thread: None,
        });

        let st_for_cb = Arc::clone(&inst.state);
        let eff_ptr: *mut AEffect = &mut *inst.effect;
        let inst_ptr: *mut PluginInstance = Box::into_raw(inst);
        unsafe {
            (*eff_ptr).object = inst_ptr as *mut c_void;
        }
        if let Ok(mut hc) = st_for_cb.host_cb.lock() {
            *hc = Some((host_cb, eff_ptr as usize));
        }
        eff_ptr
    }

    fn start_watcher(&mut self) {
        if self.watcher_thread.is_some() {
            return;
        }
        self.state.stop_watcher.store(false, Ordering::Relaxed);
        let st = Arc::clone(&self.state);
        self.watcher_thread = std::thread::Builder::new()
            .name("asdn-watcher".to_string())
            .spawn(move || SharedState::run_watcher_loop(st))
            .ok();
    }

    fn stop_watcher(&mut self) {
        self.state.stop_watcher.store(true, Ordering::Relaxed);
        if let Some(h) = self.watcher_thread.take() {
            let _ = h.join();
        }
    }

    fn sync_profile_nonblocking(&mut self) {
        let gen = self.state.profile_gen.load(Ordering::Acquire);
        if gen != self.applied_profile_gen {
            if let Ok(p) = self.state.profile_data.try_lock() {
                self.dsp.set_profile(p.valid, &p.bins_db);
                self.applied_profile_gen = gen;
            }
        }
    }

    fn update_latency_field(&mut self) {
        let mode = LatencyMode::from_param(self.state.get_param(PARAM_LATENCY));
        self.dsp.set_latency_mode(mode);
        self.effect.initial_delay = self.dsp.latency_samples() as i32;
    }
}

unsafe fn copy_cstr(dst: *mut c_void, s: &str, max_len: usize) {
    if dst.is_null() || max_len == 0 {
        return;
    }
    let out = std::slice::from_raw_parts_mut(dst as *mut u8, max_len);
    let bytes = s.as_bytes();
    let n = bytes.len().min(max_len - 1);
    out[..n].copy_from_slice(&bytes[..n]);
    out[n] = 0;
}

#[inline]
unsafe fn get_inst<'a>(effect: *mut AEffect) -> Option<&'a mut PluginInstance> {
    if effect.is_null() {
        return None;
    }
    let p = (*effect).object as *mut PluginInstance;
    if p.is_null() {
        None
    } else {
        Some(&mut *p)
    }
}

unsafe extern "C" fn dispatcher_proc(
    effect: *mut AEffect,
    opcode: i32,
    index: i32,
    value: isize,
    ptr: *mut c_void,
    opt: f32,
) -> isize {
    let Some(inst) = get_inst(effect) else {
        return 0;
    };

    match opcode {
        EFF_OPEN => {
            inst.start_watcher();
            0
        }
        EFF_CLOSE => {
            if let Some(ed) = inst.editor.take() {
                ed.close();
            }
            inst.stop_watcher();
            let raw = (*effect).object as *mut PluginInstance;
            (*effect).object = std::ptr::null_mut();
            drop(Box::from_raw(raw));
            0
        }
        EFF_SET_PROGRAM => 0,
        EFF_GET_PROGRAM => 0,
        EFF_SET_PROGRAM_NAME => 0,
        EFF_GET_PROGRAM_NAME => {
            copy_cstr(ptr, "Default", 24);
            0
        }
        EFF_GET_PARAM_LABEL => {
            let lbl = match index as usize {
                0 => "ms",
                1 => "%",
                2 => "dB",
                3 => "dB",
                4 => "%",
                _ => "",
            };
            copy_cstr(ptr, lbl, 8);
            0
        }
        EFF_GET_PARAM_DISPLAY => {
            let v = inst.state.get_param(index as usize);
            let s = param_display(index as usize, v);
            copy_cstr(ptr, &s, 24);
            0
        }
        EFF_GET_PARAM_NAME => {
            copy_cstr(ptr, param_name(index as usize), 16);
            0
        }
        EFF_SET_SAMPLE_RATE => {
            inst.state.set_sample_rate(opt);
            inst.dsp.set_sample_rate(opt);
            0
        }
        EFF_SET_BLOCK_SIZE => {
            let max_frames = (value as usize).max(64).min(65536);
            if inst.scratch_in_l.len() < max_frames {
                inst.scratch_in_l.resize(max_frames, 0.0);
                inst.scratch_in_r.resize(max_frames, 0.0);
                inst.scratch_out_l.resize(max_frames, 0.0);
                inst.scratch_out_r.resize(max_frames, 0.0);
            }
            0
        }
        EFF_MAINS_CHANGED => {
            if value != 0 {
                inst.dsp.reset();
                inst.update_latency_field();
            }
            0
        }
        EFF_START_PROCESS => {
            inst.sync_profile_nonblocking();
            0
        }
        EFF_STOP_PROCESS => 0,
        EFF_EDIT_GET_RECT => {
            if !ptr.is_null() {
                let out = ptr as *mut *mut ERect;
                *out = &mut inst.editor_rect;
                return 1;
            }
            0
        }
        EFF_EDIT_OPEN => {
            if let Some(old) = inst.editor.take() {
                old.close();
            }
            inst.editor = EditorWindow::open(ptr, Arc::clone(&inst.state));
            if inst.editor.is_some() { 1 } else { 0 }
        }
        EFF_EDIT_CLOSE => {
            if let Some(ed) = inst.editor.take() {
                ed.close();
            }
            0
        }
        EFF_EDIT_IDLE => 0,
        EFF_GET_CHUNK => {
            if ptr.is_null() {
                return 0;
            }
            let chunk = inst.state.build_chunk();
            let bytes = chunk.serialize();
            if let Ok(mut cache) = inst.state.chunk_cache.lock() {
                *cache = bytes;
                let out = ptr as *mut *const u8;
                *out = cache.as_ptr();
                return cache.len() as isize;
            }
            0
        }
        EFF_SET_CHUNK => {
            if ptr.is_null() || value <= 0 {
                return 0;
            }
            let slice = std::slice::from_raw_parts(ptr as *const u8, value as usize);
            if let Some(chunk) = StateChunk::deserialize(slice) {
                inst.state.apply_chunk(&chunk);
                inst.dsp.set_profile(chunk.profile_valid, &chunk.profile_db);
                inst.applied_profile_gen = inst.state.profile_gen.load(Ordering::Acquire);
                inst.update_latency_field();
                return 1;
            }
            0
        }
        EFF_CAN_BE_AUTOMATED => 1,
        EFF_GET_EFFECT_NAME => {
            copy_cstr(ptr, "LEXA APO Spectral Denoiser", 32);
            1
        }
        EFF_GET_VENDOR_STRING => {
            copy_cstr(ptr, "LEXA", 64);
            1
        }
        EFF_GET_PRODUCT_STRING => {
            copy_cstr(ptr, "LEXA APO Spectral Denoiser", 64);
            1
        }
        EFF_GET_VENDOR_VERSION => PLUGIN_VERSION as isize,
        EFF_CAN_DO => {
            if ptr.is_null() {
                return 0;
            }
            let cstr = std::ffi::CStr::from_ptr(ptr as *const i8);
            match cstr.to_str().unwrap_or("") {
                "bypass" | "receiveVstTimeInfo" => 0,
                _ => 0,
            }
        }
        EFF_GET_TAIL_SIZE => inst.dsp.latency_samples() as isize,
        EFF_GET_VST_VERSION => 2400,
        EFF_GET_NUM_MIDI_INPUT_CHANNELS => 0,
        EFF_GET_NUM_MIDI_OUTPUT_CHANNELS => 0,
        _ => 0,
    }
}

unsafe extern "C" fn set_parameter_proc(effect: *mut AEffect, index: i32, value: f32) {
    let Some(inst) = get_inst(effect) else {
        return;
    };
    let io_changed = inst.state.set_param(index as usize, value);
    if io_changed {
        inst.update_latency_field();
        (inst.host_cb)(effect as *mut c_void, AUDIO_MASTER_IO_CHANGED, 0, 0, std::ptr::null_mut(), 0.0);
    }
}

unsafe extern "C" fn get_parameter_proc(effect: *mut AEffect, index: i32) -> f32 {
    let Some(inst) = get_inst(effect) else {
        return 0.0;
    };
    inst.state.get_param(index as usize)
}

unsafe extern "C" fn process_deprecated_proc(
    effect: *mut AEffect,
    inputs: *const *const f32,
    outputs: *mut *mut f32,
    sample_frames: i32,
) {
    process_replacing_proc(effect, inputs, outputs, sample_frames);
}

unsafe extern "C" fn process_replacing_proc(
    effect: *mut AEffect,
    inputs: *const *const f32,
    outputs: *mut *mut f32,
    sample_frames: i32,
) {
    let Some(inst) = get_inst(effect) else {
        return;
    };
    if inputs.is_null() || outputs.is_null() || sample_frames <= 0 {
        return;
    }

    let in0 = *inputs.add(0);
    let in1 = *inputs.add(1);
    let out0 = *outputs.add(0);
    let out1 = *outputs.add(1);
    if in0.is_null() || out0.is_null() {
        return;
    }

    inst.sync_profile_nonblocking();

    let params = inst.state.get_all_params();
    let capture_bypass = inst.state.capture_bypass.load(Ordering::Relaxed);
    let total = sample_frames as usize;
    let chunk_cap = inst.scratch_in_l.len().max(1);

    let mut offset = 0usize;
    while offset < total {
        let n = (total - offset).min(chunk_cap);
        let src_l = std::slice::from_raw_parts(in0.add(offset), n);
        inst.scratch_in_l[..n].copy_from_slice(src_l);
        if !in1.is_null() {
            let src_r = std::slice::from_raw_parts(in1.add(offset), n);
            inst.scratch_in_r[..n].copy_from_slice(src_r);
        } else {
            inst.scratch_in_r[..n].copy_from_slice(src_l);
        }

        inst.dsp.process_block(
            &inst.scratch_in_l[..n],
            &inst.scratch_in_r[..n],
            &mut inst.scratch_out_l[..n],
            &mut inst.scratch_out_r[..n],
            &params,
            capture_bypass,
        );

        let dst_l = std::slice::from_raw_parts_mut(out0.add(offset), n);
        dst_l.copy_from_slice(&inst.scratch_out_l[..n]);
        if !out1.is_null() {
            let dst_r = std::slice::from_raw_parts_mut(out1.add(offset), n);
            dst_r.copy_from_slice(&inst.scratch_out_r[..n]);
        }

        offset += n;
    }

    // Keep AEffect::initial_delay aligned if latency changed
    let lat = inst.dsp.latency_samples() as i32;
    if inst.effect.initial_delay != lat {
        inst.effect.initial_delay = lat;
    }

    // Publish lock-free live spectrum snapshot to GUI
    inst.state.update_spectrum(inst.dsp.live_spectrum_db());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    #[test]
    fn aeffect_x64_abi_layout() {
        assert_eq!(std::mem::size_of::<AEffect>(), 192);
        assert_eq!(offset_of!(AEffect, magic), 0x00);
        assert_eq!(offset_of!(AEffect, dispatcher), 0x08);
        assert_eq!(offset_of!(AEffect, process), 0x10);
        assert_eq!(offset_of!(AEffect, set_parameter), 0x18);
        assert_eq!(offset_of!(AEffect, get_parameter), 0x20);
        assert_eq!(offset_of!(AEffect, num_programs), 0x28);
        assert_eq!(offset_of!(AEffect, num_params), 0x2C);
        assert_eq!(offset_of!(AEffect, num_inputs), 0x30);
        assert_eq!(offset_of!(AEffect, num_outputs), 0x34);
        assert_eq!(offset_of!(AEffect, flags), 0x38);
        assert_eq!(offset_of!(AEffect, resvd1), 0x40);
        assert_eq!(offset_of!(AEffect, resvd2), 0x48);
        assert_eq!(offset_of!(AEffect, initial_delay), 0x50);
        assert_eq!(offset_of!(AEffect, object), 0x60);
        assert_eq!(offset_of!(AEffect, user), 0x68);
        assert_eq!(offset_of!(AEffect, unique_id), 0x70);
        assert_eq!(offset_of!(AEffect, version), 0x74);
        assert_eq!(offset_of!(AEffect, process_replacing), 0x78);
        assert_eq!(offset_of!(AEffect, process_double_replacing), 0x80);
        assert_eq!(offset_of!(AEffect, future), 0x88);
    }
}
