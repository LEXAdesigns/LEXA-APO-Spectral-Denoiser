pub mod capture;
pub mod dsp;
pub mod fft;
pub mod gui;
pub mod i18n;
pub mod state;
pub mod vst2;

use std::ffi::c_void;

use crate::state::{HostCallback, AUDIO_MASTER_VERSION};
use crate::vst2::{AEffect, PluginInstance};

#[no_mangle]
pub unsafe extern "C" fn VSTPluginMain(audio_master: Option<HostCallback>) -> *mut AEffect {
    let Some(cb) = audio_master else {
        return std::ptr::null_mut();
    };
    if cb(
        std::ptr::null_mut(),
        AUDIO_MASTER_VERSION,
        0,
        0,
        std::ptr::null_mut(),
        0.0,
    ) == 0
    {
        return std::ptr::null_mut();
    }
    PluginInstance::create(cb)
}

#[cfg(feature = "legacy-main")]
#[no_mangle]
pub unsafe extern "C" fn main(audio_master: Option<HostCallback>) -> *mut AEffect {
    VSTPluginMain(audio_master)
}

#[no_mangle]
#[allow(non_snake_case)]
pub extern "system" fn DllMain(_hinst: *mut c_void, _reason: u32, _reserved: *mut c_void) -> i32 {
    1
}
