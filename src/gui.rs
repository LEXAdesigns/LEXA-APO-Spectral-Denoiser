use std::ffi::c_void;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};

use crate::capture::{
    list_capture_devices, now_epoch_ms, preferred_device_index, record_pcm_for_profile,
};
use crate::dsp::{
    bar_freq_hz, build_profile_with_stats, compute_spectrum_bars_from_pcm, default_params,
    param_floor_db, param_threshold_db, LatencyMode, PARAM_BYPASS, PARAM_FLOOR, PARAM_HPF,
    PARAM_LATENCY, PARAM_REDUCTION, PARAM_SMOOTHING, PARAM_THRESHOLD, PROFILE_BINS, SPECTRUM_BARS,
};
use crate::i18n::{
    bypass_button_label, capture_button_label, clear_label, duration_label, empty_canvas_hint,
    footer_hint, header_badge, hpf_button_label, latency_label, legend_labels, no_device_label,
    param_display_localized, slider_label, tooltip_text, StatusKind, UiLang, PRODUCT_NAME,
    TIP_BYPASS, TIP_CAPTURE, TIP_CLEAR, TIP_DEVICE, TIP_DURATION, TIP_HEADER_BADGE, TIP_HPF,
    TIP_LANG, TIP_LATENCY, TIP_SLIDER_FLOOR, TIP_SLIDER_REDUCTION, TIP_SLIDER_SMOOTHING,
    TIP_SLIDER_THRESHOLD, TIP_SPECTRUM,
};
use crate::state::SharedState;

pub const GUI_WIDTH: i32 = 680;
pub const GUI_HEIGHT: i32 = 440;

// --- Win32 Types & Constants ---
type HWND = *mut c_void;
type HDC = *mut c_void;
type HBITMAP = *mut c_void;
type HBRUSH = *mut c_void;
type HPEN = *mut c_void;
type HFONT = *mut c_void;
type HGDIOBJ = *mut c_void;
type HINSTANCE = *mut c_void;
type HCURSOR = *mut c_void;
type WPARAM = usize;
type LPARAM = isize;
type LRESULT = isize;
type COLORREF = u32;

const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_CLIPCHILDREN: u32 = 0x0200_0000;
const WS_VSCROLL: u32 = 0x0020_0000;
const WS_POPUP: u32 = 0x8000_0000;

const WS_EX_TOPMOST: u32 = 0x0000_0008;
const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;

const CBS_DROPDOWNLIST: u32 = 0x0003;
const CBS_HASSTRINGS: u32 = 0x0200;
const CB_ADDSTRING: u32 = 0x0143;
const CB_RESETCONTENT: u32 = 0x014B;
const CB_SETCURSEL: u32 = 0x014E;
const CB_GETCURSEL: u32 = 0x0147;
const CB_GETDROPPEDSTATE: u32 = 0x0157;
const CBN_SELCHANGE: u32 = 1;
const CBN_DROPDOWN: u32 = 7;

const WM_CREATE: u32 = 0x0001;
const WM_DESTROY: u32 = 0x0002;
const WM_PAINT: u32 = 0x000F;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_SETFONT: u32 = 0x0030;
const WM_COMMAND: u32 = 0x0111;
const WM_TIMER: u32 = 0x0113;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const CS_DBLCLKS: u32 = 0x0008;
const CS_HREDRAW: u32 = 0x0002;
const CS_VREDRAW: u32 = 0x0001;

const GWLP_USERDATA: i32 = -21;
const IDC_ARROW: usize = 32512;
const TRANSPARENT: i32 = 1;
const PS_SOLID: i32 = 0;
const PS_DASH: i32 = 1;
const SRCCOPY: u32 = 0x00CC_0020;
const DT_LEFT: u32 = 0x0000;
const DT_CENTER: u32 = 0x0001;
const DT_RIGHT: u32 = 0x0002;
const DT_VCENTER: u32 = 0x0004;
const DT_WORDBREAK: u32 = 0x0010;
const DT_SINGLELINE: u32 = 0x0020;
const DT_CALCRECT: u32 = 0x0400;
const DT_END_ELLIPSIS: u32 = 0x8000;

const SW_HIDE: i32 = 0;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_SHOWWINDOW: u32 = 0x0040;
const HWND_TOPMOST: HWND = (-1isize) as HWND;
const GA_ROOT: u32 = 2;
const SM_CXSCREEN: i32 = 0;
const SM_CYSCREEN: i32 = 1;

const FW_NORMAL: i32 = 400;
const FW_SEMIBOLD: i32 = 600;
const FW_BOLD: i32 = 700;
const DEFAULT_CHARSET: u32 = 1;
const CLEARTYPE_QUALITY: u32 = 5;

const TIMER_REFRESH_ID: usize = 1;
const ID_COMBO_DEVICE: usize = 1001;
const ID_COMBO_LATENCY: usize = 1002;

#[repr(C)]
#[derive(Clone, Copy)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl RECT {
    const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
    fn width(&self) -> i32 {
        self.right - self.left
    }
    fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct POINT {
    x: i32,
    y: i32,
}

#[repr(C)]
struct PAINTSTRUCT {
    hdc: HDC,
    f_erase: i32,
    rc_paint: RECT,
    f_restore: i32,
    f_inc_update: i32,
    rgb_reserved: [u8; 32],
}

#[repr(C)]
struct WNDCLASSEXW {
    cb_size: u32,
    style: u32,
    lpfn_wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: HINSTANCE,
    h_icon: *mut c_void,
    h_cursor: HCURSOR,
    hbr_background: HBRUSH,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    h_icon_sm: *mut c_void,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassExW(wc: *const WNDCLASSEXW) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: HWND,
        menu: *mut c_void,
        instance: HINSTANCE,
        param: *mut c_void,
    ) -> HWND;
    fn DestroyWindow(hwnd: HWND) -> i32;
    fn DefWindowProcW(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
    fn SetWindowLongPtrW(hwnd: HWND, index: i32, new_long: isize) -> isize;
    fn GetWindowLongPtrW(hwnd: HWND, index: i32) -> isize;
    fn BeginPaint(hwnd: HWND, ps: *mut PAINTSTRUCT) -> HDC;
    fn EndPaint(hwnd: HWND, ps: *const PAINTSTRUCT) -> i32;
    fn InvalidateRect(hwnd: HWND, rect: *const RECT, erase: i32) -> i32;
    fn FillRect(hdc: HDC, rect: *const RECT, brush: HBRUSH) -> i32;
    fn DrawTextW(hdc: HDC, text: *const u16, count: i32, rect: *mut RECT, format: u32) -> i32;
    fn SetTimer(hwnd: HWND, id: usize, elapse: u32, proc: *const c_void) -> usize;
    fn KillTimer(hwnd: HWND, id: usize) -> i32;
    fn SendMessageW(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
    fn SetCapture(hwnd: HWND) -> HWND;
    fn ReleaseCapture() -> i32;
    fn LoadCursorW(instance: HINSTANCE, cursor_name: usize) -> HCURSOR;
    fn GetCursorPos(pt: *mut POINT) -> i32;
    fn ScreenToClient(hwnd: HWND, pt: *mut POINT) -> i32;
    fn ClientToScreen(hwnd: HWND, pt: *mut POINT) -> i32;
    fn WindowFromPoint(pt: POINT) -> HWND;
    fn GetAncestor(hwnd: HWND, flags: u32) -> HWND;
    fn IsWindowVisible(hwnd: HWND) -> i32;
    fn ShowWindow(hwnd: HWND, cmd_show: i32) -> i32;
    fn SetWindowPos(
        hwnd: HWND,
        insert_after: HWND,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn GetDC(hwnd: HWND) -> HDC;
    fn ReleaseDC(hwnd: HWND, hdc: HDC) -> i32;
    fn GetClientRect(hwnd: HWND, rect: *mut RECT) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(hdc: HDC) -> HDC;
    fn DeleteDC(hdc: HDC) -> i32;
    fn CreateCompatibleBitmap(hdc: HDC, cx: i32, cy: i32) -> HBITMAP;
    fn SelectObject(hdc: HDC, obj: HGDIOBJ) -> HGDIOBJ;
    fn DeleteObject(obj: HGDIOBJ) -> i32;
    fn BitBlt(
        hdc: HDC,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        hdc_src: HDC,
        x1: i32,
        y1: i32,
        rop: u32,
    ) -> i32;
    fn CreateSolidBrush(color: COLORREF) -> HBRUSH;
    fn CreatePen(style: i32, width: i32, color: COLORREF) -> HPEN;
    fn MoveToEx(hdc: HDC, x: i32, y: i32, pt: *mut POINT) -> i32;
    fn LineTo(hdc: HDC, x: i32, y: i32) -> i32;
    fn RoundRect(hdc: HDC, l: i32, t: i32, r: i32, b: i32, rw: i32, rh: i32) -> i32;
    fn Ellipse(hdc: HDC, l: i32, t: i32, r: i32, b: i32) -> i32;
    fn SetBkMode(hdc: HDC, mode: i32) -> i32;
    fn SetTextColor(hdc: HDC, color: COLORREF) -> COLORREF;
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike_out: u32,
        char_set: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch_and_family: u32,
        face_name: *const u16,
    ) -> HFONT;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(module_name: *const u16) -> HINSTANCE;
}

#[inline]
const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// Palette (dark modern studio theme)
const COL_BG: COLORREF = rgb(0x1E, 0x1E, 0x22);
const COL_CARD: COLORREF = rgb(0x2A, 0x2A, 0x30);
const COL_CARD_BORDER: COLORREF = rgb(0x3D, 0x3D, 0x46);
const COL_CANVAS: COLORREF = rgb(0x13, 0x14, 0x18);
const COL_GRID: COLORREF = rgb(0x28, 0x2A, 0x33);
const COL_TEXT: COLORREF = rgb(0xE6, 0xE6, 0xEA);
const COL_MUTED: COLORREF = rgb(0x98, 0x98, 0xA6);
const COL_ACCENT: COLORREF = rgb(0x3B, 0x82, 0xF6);
const COL_ACCENT_HOV: COLORREF = rgb(0x60, 0xA5, 0xFA);
const COL_AMBER: COLORREF = rgb(0xF5, 0x9E, 0x0B);
const COL_CYAN: COLORREF = rgb(0x22, 0xD3, 0xEE);
const COL_GREEN: COLORREF = rgb(0x22, 0xC5, 0x5E);
const COL_RED: COLORREF = rgb(0xEF, 0x44, 0x44);
const COL_BTN: COLORREF = rgb(0x35, 0x35, 0x3E);
const COL_TOOLTIP_BG: COLORREF = rgb(0x14, 0x14, 0x1A);
const COL_TOOLTIP_BORDER: COLORREF = rgb(0x4B, 0x55, 0x63);
const COL_TOOLTIP_TEXT: COLORREF = rgb(0xF3, 0xF4, 0xF6);

// Layout rectangles
const RC_HEADER_BADGE: RECT = RECT::new(310, 10, 282, 22);
const RC_BTN_LANG: RECT = RECT::new(600, 9, 60, 24);
const RC_CANVAS: RECT = RECT::new(20, 40, 640, 170);
const RC_COMBO_DEVICE: RECT = RECT::new(20, 222, 206, 24);
const RC_BTN_CAPTURE: RECT = RECT::new(234, 220, 136, 28);
const RC_BTN_DURATION: RECT = RECT::new(376, 220, 44, 28);
const RC_BTN_CLEAR: RECT = RECT::new(426, 220, 68, 28);
const RC_COMBO_LATENCY: RECT = RECT::new(502, 222, 158, 24);
const RC_BTN_HPF: RECT = RECT::new(36, 386, 170, 28);
const RC_BTN_BYPASS: RECT = RECT::new(218, 386, 140, 28);

struct SliderDef {
    param_idx: usize,
    rect: RECT,
}

const SLIDERS: [SliderDef; 4] = [
    SliderDef {
        param_idx: PARAM_REDUCTION,
        rect: RECT::new(36, 290, 288, 42),
    },
    SliderDef {
        param_idx: PARAM_THRESHOLD,
        rect: RECT::new(356, 290, 288, 42),
    },
    SliderDef {
        param_idx: PARAM_FLOOR,
        rect: RECT::new(36, 338, 288, 42),
    },
    SliderDef {
        param_idx: PARAM_SMOOTHING,
        rect: RECT::new(356, 338, 288, 42),
    },
];

struct TooltipData {
    text: String,
    font: HFONT,
}

pub struct EditorWindow {
    pub hwnd: HWND,
    combo_device: HWND,
    combo_latency: HWND,
    tooltip_hwnd: HWND,
    font_title: HFONT,
    font_ui: HFONT,
    font_small: HFONT,
    state: Arc<SharedState>,
    devices: Vec<(u32, String)>,
    dragging_slider: Option<usize>,
    hover_btn: i32, // 0=none, 1=capture, 2=clear, 3=hpf, 4=bypass, 5=duration, 6=lang
    tip_candidate_id: u32,
    tip_hover_ticks: u32,
    tip_visible_id: u32,
}

static CLASS_REGISTERED: OnceLock<u16> = OnceLock::new();
static TIP_CLASS_REGISTERED: OnceLock<u16> = OnceLock::new();
const CLASS_NAME: &str = "ApoSpectralDenoiserGuiClass";
const TIP_CLASS_NAME: &str = "ApoSpectralDenoiserTooltipClass";

fn ensure_class_registered() -> HINSTANCE {
    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    CLASS_REGISTERED.get_or_init(|| {
        let cname = wide(CLASS_NAME);
        let wc = WNDCLASSEXW {
            cb_size: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfn_wnd_proc: wnd_proc,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: hinst,
            h_icon: std::ptr::null_mut(),
            h_cursor: unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) },
            hbr_background: std::ptr::null_mut(),
            lpsz_menu_name: std::ptr::null(),
            lpsz_class_name: cname.as_ptr(),
            h_icon_sm: std::ptr::null_mut(),
        };
        unsafe { RegisterClassExW(&wc) }
    });
    TIP_CLASS_REGISTERED.get_or_init(|| {
        let tname = wide(TIP_CLASS_NAME);
        let wc = WNDCLASSEXW {
            cb_size: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfn_wnd_proc: tooltip_wnd_proc,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: hinst,
            h_icon: std::ptr::null_mut(),
            h_cursor: std::ptr::null_mut(),
            hbr_background: std::ptr::null_mut(),
            lpsz_menu_name: std::ptr::null(),
            lpsz_class_name: tname.as_ptr(),
            h_icon_sm: std::ptr::null_mut(),
        };
        unsafe { RegisterClassExW(&wc) }
    });
    hinst
}

impl EditorWindow {
    pub fn open(parent: HWND, state: Arc<SharedState>) -> Option<Box<Self>> {
        let hinst = ensure_class_registered();
        let devices = list_capture_devices();
        let lang = state.ui_lang();

        let make_font = |h: i32, weight: i32| -> HFONT {
            let face = wide("Segoe UI");
            unsafe {
                CreateFontW(
                    h,
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    0,
                    0,
                    CLEARTYPE_QUALITY,
                    0,
                    face.as_ptr(),
                )
            }
        };

        let mut win = Box::new(Self {
            hwnd: std::ptr::null_mut(),
            combo_device: std::ptr::null_mut(),
            combo_latency: std::ptr::null_mut(),
            tooltip_hwnd: std::ptr::null_mut(),
            font_title: make_font(-16, FW_BOLD),
            font_ui: make_font(-13, FW_SEMIBOLD),
            font_small: make_font(-11, FW_NORMAL),
            state,
            devices,
            dragging_slider: None,
            hover_btn: 0,
            tip_candidate_id: 0,
            tip_hover_ticks: 0,
            tip_visible_id: 0,
        });

        let cname = wide(CLASS_NAME);
        let title = wide(PRODUCT_NAME);
        let self_ptr = &mut *win as *mut Self as *mut c_void;
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                cname.as_ptr(),
                title.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
                0,
                0,
                GUI_WIDTH,
                GUI_HEIGHT,
                parent,
                std::ptr::null_mut(),
                hinst,
                self_ptr,
            )
        };
        if hwnd.is_null() {
            unsafe {
                if !win.font_title.is_null() { DeleteObject(win.font_title); }
                if !win.font_ui.is_null() { DeleteObject(win.font_ui); }
                if !win.font_small.is_null() { DeleteObject(win.font_small); }
            }
            return None;
        }
        win.hwnd = hwnd;

        // Create floating dark tooltip popup window
        let tip_data = Box::new(TooltipData {
            text: String::new(),
            font: win.font_small,
        });
        let tip_data_ptr = Box::into_raw(tip_data) as *mut c_void;
        let tname = wide(TIP_CLASS_NAME);
        let tip_hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                tname.as_ptr(),
                std::ptr::null(),
                WS_POPUP,
                0,
                0,
                100,
                40,
                hwnd,
                std::ptr::null_mut(),
                hinst,
                tip_data_ptr,
            )
        };
        if tip_hwnd.is_null() {
            unsafe {
                drop(Box::from_raw(tip_data_ptr as *mut TooltipData));
            }
        }
        win.tooltip_hwnd = tip_hwnd;

        // Create Device combo
        let combo_cls = wide("COMBOBOX");
        let combo_dev = unsafe {
            CreateWindowExW(
                0,
                combo_cls.as_ptr(),
                std::ptr::null(),
                WS_CHILD | WS_VISIBLE | WS_VSCROLL | CBS_DROPDOWNLIST | CBS_HASSTRINGS,
                RC_COMBO_DEVICE.left,
                RC_COMBO_DEVICE.top,
                RC_COMBO_DEVICE.width(),
                220,
                hwnd,
                ID_COMBO_DEVICE as *mut c_void,
                hinst,
                std::ptr::null_mut(),
            )
        };
        win.combo_device = combo_dev;
        if !combo_dev.is_null() {
            unsafe { SendMessageW(combo_dev, WM_SETFONT, win.font_small as WPARAM, 1); }
            win.populate_device_combo(lang);
        }

        // Create Latency combo
        let combo_lat = unsafe {
            CreateWindowExW(
                0,
                combo_cls.as_ptr(),
                std::ptr::null(),
                WS_CHILD | WS_VISIBLE | CBS_DROPDOWNLIST | CBS_HASSTRINGS,
                RC_COMBO_LATENCY.left,
                RC_COMBO_LATENCY.top,
                RC_COMBO_LATENCY.width(),
                180,
                hwnd,
                ID_COMBO_LATENCY as *mut c_void,
                hinst,
                std::ptr::null_mut(),
            )
        };
        win.combo_latency = combo_lat;
        if !combo_lat.is_null() {
            unsafe { SendMessageW(combo_lat, WM_SETFONT, win.font_small as WPARAM, 1); }
            win.populate_latency_combo(lang);
        }

        unsafe {
            SetTimer(hwnd, TIMER_REFRESH_ID, 60, std::ptr::null());
        }

        Some(win)
    }

    fn populate_device_combo(&self, lang: UiLang) {
        if self.combo_device.is_null() {
            return;
        }
        unsafe {
            let prev = SendMessageW(self.combo_device, CB_GETCURSEL, 0, 0);
            SendMessageW(self.combo_device, CB_RESETCONTENT, 0, 0);
            if self.devices.is_empty() {
                let s = wide(no_device_label(lang));
                SendMessageW(self.combo_device, CB_ADDSTRING, 0, s.as_ptr() as LPARAM);
                SendMessageW(self.combo_device, CB_SETCURSEL, 0, 0);
            } else {
                for (_, name) in &self.devices {
                    let s = wide(name);
                    SendMessageW(self.combo_device, CB_ADDSTRING, 0, s.as_ptr() as LPARAM);
                }
                let sel = if prev >= 0 && (prev as usize) < self.devices.len() {
                    prev as usize
                } else {
                    preferred_device_index(&self.devices)
                };
                SendMessageW(self.combo_device, CB_SETCURSEL, sel, 0);
            }
        }
    }

    fn populate_latency_combo(&self, lang: UiLang) {
        if self.combo_latency.is_null() {
            return;
        }
        unsafe {
            SendMessageW(self.combo_latency, CB_RESETCONTENT, 0, 0);
            for mode in [LatencyMode::Low, LatencyMode::Balanced, LatencyMode::High] {
                let s = wide(latency_label(lang, mode));
                SendMessageW(self.combo_latency, CB_ADDSTRING, 0, s.as_ptr() as LPARAM);
            }
            let cur_mode = LatencyMode::from_param(self.state.get_param(PARAM_LATENCY)) as usize;
            SendMessageW(self.combo_latency, CB_SETCURSEL, cur_mode, 0);
        }
    }

    fn set_language(&mut self, lang: UiLang) {
        if self.state.ui_lang() == lang {
            return;
        }
        self.state.set_ui_lang(lang);
        self.hide_tooltip();
        if self.devices.is_empty() {
            self.populate_device_combo(lang);
        }
        self.populate_latency_combo(lang);
    }

    pub fn close(self: Box<Self>) {
        unsafe {
            if !self.hwnd.is_null() {
                KillTimer(self.hwnd, TIMER_REFRESH_ID);
            }
            if !self.tooltip_hwnd.is_null() {
                let td_ptr = GetWindowLongPtrW(self.tooltip_hwnd, GWLP_USERDATA) as *mut TooltipData;
                SetWindowLongPtrW(self.tooltip_hwnd, GWLP_USERDATA, 0);
                DestroyWindow(self.tooltip_hwnd);
                if !td_ptr.is_null() {
                    drop(Box::from_raw(td_ptr));
                }
            }
            if !self.hwnd.is_null() {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                DestroyWindow(self.hwnd);
            }
            if !self.font_title.is_null() { DeleteObject(self.font_title); }
            if !self.font_ui.is_null() { DeleteObject(self.font_ui); }
            if !self.font_small.is_null() { DeleteObject(self.font_small); }
        }
    }

    fn hide_tooltip(&mut self) {
        if self.tip_visible_id != 0 {
            self.tip_visible_id = 0;
            if !self.tooltip_hwnd.is_null() {
                unsafe {
                    ShowWindow(self.tooltip_hwnd, SW_HIDE);
                }
            }
        }
        self.tip_candidate_id = 0;
        self.tip_hover_ticks = 0;
    }

    fn show_tooltip(&mut self, id: u32, anchor: RECT) {
        if self.tooltip_hwnd.is_null() || self.hwnd.is_null() {
            return;
        }
        let lang = self.state.ui_lang();
        let text = tooltip_text(lang, id);
        if text.is_empty() {
            self.hide_tooltip();
            return;
        }

        unsafe {
            let td_ptr = GetWindowLongPtrW(self.tooltip_hwnd, GWLP_USERDATA) as *mut TooltipData;
            if td_ptr.is_null() {
                return;
            }
            (*td_ptr).text = text.to_string();

            let hdc = GetDC(self.tooltip_hwnd);
            let old_f = SelectObject(hdc, self.font_small);
            let mut rc_calc = RECT::new(0, 0, 300, 0);
            let wtext = wide(text);
            DrawTextW(hdc, wtext.as_ptr(), -1, &mut rc_calc, DT_CALCRECT | DT_WORDBREAK | DT_LEFT);
            SelectObject(hdc, old_f);
            ReleaseDC(self.tooltip_hwnd, hdc);

            let tip_w = (rc_calc.width() + 20).clamp(120, 330);
            let tip_h = (rc_calc.height() + 14).max(28);

            let mut pt_tl = POINT { x: anchor.left, y: anchor.top };
            let mut pt_br = POINT { x: anchor.right, y: anchor.bottom };
            ClientToScreen(self.hwnd, &mut pt_tl);
            ClientToScreen(self.hwnd, &mut pt_br);

            let scr_w = GetSystemMetrics(SM_CXSCREEN).max(800);
            let scr_h = GetSystemMetrics(SM_CYSCREEN).max(600);

            let mut x = pt_tl.x;
            let mut y = pt_br.y + 6;
            if y + tip_h > scr_h - 10 {
                y = pt_tl.y - tip_h - 6;
            }
            if x + tip_w > scr_w - 8 {
                x = scr_w - tip_w - 8;
            }
            if x < 8 {
                x = 8;
            }
            if y < 8 {
                y = 8;
            }

            SetWindowPos(
                self.tooltip_hwnd,
                HWND_TOPMOST,
                x,
                y,
                tip_w,
                tip_h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            InvalidateRect(self.tooltip_hwnd, std::ptr::null(), 1);
            self.tip_visible_id = id;
        }
    }

    fn hit_tooltip(x: i32, y: i32) -> Option<(u32, RECT)> {
        if RC_BTN_LANG.contains(x, y) {
            return Some((TIP_LANG, RC_BTN_LANG));
        }
        if RC_HEADER_BADGE.contains(x, y) {
            return Some((TIP_HEADER_BADGE, RC_HEADER_BADGE));
        }
        if RC_CANVAS.contains(x, y) {
            return Some((TIP_SPECTRUM, RC_CANVAS));
        }
        if RC_COMBO_DEVICE.contains(x, y) {
            return Some((TIP_DEVICE, RC_COMBO_DEVICE));
        }
        if RC_BTN_CAPTURE.contains(x, y) {
            return Some((TIP_CAPTURE, RC_BTN_CAPTURE));
        }
        if RC_BTN_DURATION.contains(x, y) {
            return Some((TIP_DURATION, RC_BTN_DURATION));
        }
        if RC_BTN_CLEAR.contains(x, y) {
            return Some((TIP_CLEAR, RC_BTN_CLEAR));
        }
        if RC_COMBO_LATENCY.contains(x, y) {
            return Some((TIP_LATENCY, RC_COMBO_LATENCY));
        }
        if SLIDERS[0].rect.contains(x, y) {
            return Some((TIP_SLIDER_REDUCTION, SLIDERS[0].rect));
        }
        if SLIDERS[1].rect.contains(x, y) {
            return Some((TIP_SLIDER_THRESHOLD, SLIDERS[1].rect));
        }
        if SLIDERS[2].rect.contains(x, y) {
            return Some((TIP_SLIDER_FLOOR, SLIDERS[2].rect));
        }
        if SLIDERS[3].rect.contains(x, y) {
            return Some((TIP_SLIDER_SMOOTHING, SLIDERS[3].rect));
        }
        if RC_BTN_HPF.contains(x, y) {
            return Some((TIP_HPF, RC_BTN_HPF));
        }
        if RC_BTN_BYPASS.contains(x, y) {
            return Some((TIP_BYPASS, RC_BTN_BYPASS));
        }
        None
    }

    fn update_tooltip_hover(&mut self) {
        if self.hwnd.is_null() || self.dragging_slider.is_some() {
            self.hide_tooltip();
            return;
        }
        unsafe {
            if IsWindowVisible(self.hwnd) == 0 {
                self.hide_tooltip();
                return;
            }
            if !self.combo_device.is_null()
                && SendMessageW(self.combo_device, CB_GETDROPPEDSTATE, 0, 0) != 0
            {
                self.hide_tooltip();
                return;
            }
            if !self.combo_latency.is_null()
                && SendMessageW(self.combo_latency, CB_GETDROPPEDSTATE, 0, 0) != 0
            {
                self.hide_tooltip();
                return;
            }

            let mut pt = POINT { x: 0, y: 0 };
            if GetCursorPos(&mut pt) == 0 {
                self.hide_tooltip();
                return;
            }
            let under = WindowFromPoint(pt);
            if under.is_null() {
                self.hide_tooltip();
                return;
            }
            let our_root = GetAncestor(self.hwnd, GA_ROOT);
            let under_root = GetAncestor(under, GA_ROOT);
            if under != self.hwnd && under != self.combo_device && under != self.combo_latency && under_root != our_root {
                self.hide_tooltip();
                return;
            }

            ScreenToClient(self.hwnd, &mut pt);
            let Some((tip_id, anchor)) = Self::hit_tooltip(pt.x, pt.y) else {
                self.hide_tooltip();
                return;
            };

            if tip_id == self.tip_visible_id {
                return;
            }

            if self.tip_visible_id != 0 {
                self.tip_candidate_id = tip_id;
                self.tip_hover_ticks = 5;
                self.show_tooltip(tip_id, anchor);
                return;
            }

            if tip_id == self.tip_candidate_id {
                self.tip_hover_ticks += 1;
                if self.tip_hover_ticks >= 5 {
                    self.show_tooltip(tip_id, anchor);
                }
            } else {
                self.tip_candidate_id = tip_id;
                self.tip_hover_ticks = 1;
            }
        }
    }

    fn cycle_duration(&self) {
        if self.state.capturing.load(Ordering::Relaxed) {
            return;
        }
        let cur = self.state.capture_duration_secs.load(Ordering::Relaxed);
        let next = match cur {
            3 => 5,
            5 => 10,
            _ => 3,
        };
        self.state.capture_duration_secs.store(next, Ordering::Relaxed);
    }

    fn start_or_stop_capture(&mut self) {
        if self.state.capturing.load(Ordering::SeqCst) {
            self.state.capture_stop_requested.store(true, Ordering::SeqCst);
            self.state.set_status(StatusKind::StoppingEarly);
            return;
        }
        if self.state.capturing.swap(true, Ordering::SeqCst) {
            return;
        }
        self.state.capture_stop_requested.store(false, Ordering::SeqCst);

        let dev_idx = if !self.combo_device.is_null() {
            let sel = unsafe { SendMessageW(self.combo_device, CB_GETCURSEL, 0, 0) };
            if sel >= 0 { sel as usize } else { 0 }
        } else {
            0
        };
        let device_id = self.devices.get(dev_idx).map(|(id, _)| *id).unwrap_or(0);
        let sr = self.state.sample_rate().round() as u32;
        let duration_secs = self.state.capture_duration_secs.load(Ordering::Relaxed).clamp(3, 10) as f32;
        let state = Arc::clone(&self.state);
        state.capture_progress_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
        state.capture_elapsed_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
        state.set_status(StatusKind::CapturingStart { total: duration_secs });

        std::thread::spawn(move || {
            let mut bars = [-100.0f32; SPECTRUM_BARS];
            let state_for_stop = Arc::clone(&state);
            let res = record_pcm_for_profile(
                device_id,
                sr,
                duration_secs,
                |progress, elapsed, cl, cr| {
                    state.capture_progress_bits.store(progress.to_bits(), Ordering::Relaxed);
                    state.capture_elapsed_bits.store(elapsed.to_bits(), Ordering::Relaxed);
                    state.set_status(StatusKind::Capturing {
                        elapsed,
                        total: duration_secs,
                        pct: progress * 100.0,
                    });
                    compute_spectrum_bars_from_pcm(cl, Some(cr), sr as f32, &mut bars);
                    state.update_spectrum(&bars);
                },
                move || state_for_stop.capture_stop_requested.load(Ordering::Relaxed),
            );

            match res {
                Ok((pcm_l, pcm_r)) => {
                    let actual_secs = pcm_l.len() as f32 / sr as f32;
                    if let Some((profile, kept, total)) =
                        build_profile_with_stats(&pcm_l, Some(&pcm_r), sr as f32)
                    {
                        let clean_pct = (kept as f32 * 100.0 / total.max(1) as f32).round();
                        state.set_profile_and_optionally_save(
                            true,
                            now_epoch_ms(),
                            sr as f32,
                            profile,
                            true,
                        );
                        state.set_status(StatusKind::ProfileReady {
                            secs: actual_secs,
                            clean_pct,
                            sample_rate: sr as f32,
                        });
                        state.notify_host_display();
                    } else {
                        state.set_status(StatusKind::CaptureTooShort);
                    }
                }
                Err(e) => {
                    state.set_status(StatusKind::CaptureError(e));
                }
            }
            state.capture_stop_requested.store(false, Ordering::SeqCst);
            state.capture_progress_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
            state.capture_elapsed_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
            state.capturing.store(false, Ordering::SeqCst);
        });
    }

    fn clear_profile(&self) {
        if self.state.capturing.load(Ordering::Relaxed) {
            return;
        }
        self.state.set_profile_and_optionally_save(
            false,
            now_epoch_ms(),
            self.state.sample_rate(),
            Box::new([-150.0; PROFILE_BINS]),
            true,
        );
        self.state.notify_host_display();
    }

    fn slider_value_from_x(def: &SliderDef, x: i32) -> f32 {
        let track_l = def.rect.left + 6;
        let track_r = def.rect.right - 6;
        let span = (track_r - track_l).max(1) as f32;
        ((x - track_l) as f32 / span).clamp(0.0, 1.0)
    }

    fn hit_btn(x: i32, y: i32) -> i32 {
        if RC_BTN_CAPTURE.contains(x, y) { 1 }
        else if RC_BTN_CLEAR.contains(x, y) { 2 }
        else if RC_BTN_HPF.contains(x, y) { 3 }
        else if RC_BTN_BYPASS.contains(x, y) { 4 }
        else if RC_BTN_DURATION.contains(x, y) { 5 }
        else if RC_BTN_LANG.contains(x, y) { 6 }
        else { 0 }
    }

    fn paint(&self, hwnd: HWND) {
        let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
        let hdc_win = unsafe { BeginPaint(hwnd, &mut ps) };
        if hdc_win.is_null() {
            return;
        }

        let lang = self.state.ui_lang();

        unsafe {
            let mem_dc = CreateCompatibleDC(hdc_win);
            let bmp = CreateCompatibleBitmap(hdc_win, GUI_WIDTH, GUI_HEIGHT);
            let old_bmp = SelectObject(mem_dc, bmp);
            SetBkMode(mem_dc, TRANSPARENT);

            // Background
            let bg_brush = CreateSolidBrush(COL_BG);
            let full = RECT::new(0, 0, GUI_WIDTH, GUI_HEIGHT);
            FillRect(mem_dc, &full, bg_brush);
            DeleteObject(bg_brush);

            // Header
            let sr = self.state.sample_rate();
            let mode = LatencyMode::from_param(self.state.get_param(PARAM_LATENCY));
            let lat_ms = (mode.win_size() as f32) * 1000.0 / sr;
            draw_text(
                mem_dc,
                self.font_title,
                COL_TEXT,
                RECT::new(20, 8, 286, 26),
                PRODUCT_NAME,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
            let badge = header_badge(lang, lat_ms, sr / 1000.0);
            draw_text(
                mem_dc,
                self.font_small,
                COL_CYAN,
                RC_HEADER_BADGE,
                &badge,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
            );

            // Segmented EN / UA language toggle
            self.draw_lang_toggle(mem_dc, lang);

            // Spectrum Canvas
            self.draw_spectrum(mem_dc, sr, lang);

            // Status text
            let (status, is_error) = self.state.get_status();
            let status_color = if is_error {
                COL_RED
            } else if self.state.capturing.load(Ordering::Relaxed) {
                COL_AMBER
            } else if self.state.profile_valid.load(Ordering::Relaxed) {
                COL_GREEN
            } else {
                COL_MUTED
            };
            draw_text(
                mem_dc,
                self.font_small,
                status_color,
                RECT::new(20, 254, 640, 20),
                &status,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );

            // Action buttons
            let capturing = self.state.capturing.load(Ordering::Relaxed);
            let dur_secs = self.state.capture_duration_secs.load(Ordering::Relaxed);
            let cap_prog = f32::from_bits(self.state.capture_progress_bits.load(Ordering::Relaxed));
            let cap_elapsed = f32::from_bits(self.state.capture_elapsed_bits.load(Ordering::Relaxed));
            let cap_lbl = capture_button_label(lang, capturing, dur_secs, cap_elapsed);
            if capturing {
                draw_progress_button(mem_dc, self.font_small, RC_BTN_CAPTURE, cap_prog, &cap_lbl);
            } else {
                let bg = if self.hover_btn == 1 { COL_ACCENT_HOV } else { COL_ACCENT };
                draw_button(mem_dc, self.font_small, RC_BTN_CAPTURE, bg, COL_ACCENT, rgb(255, 255, 255), &cap_lbl);
            }

            let dur_bg = if capturing {
                rgb(0x28, 0x28, 0x30)
            } else if self.hover_btn == 5 {
                rgb(0x46, 0x46, 0x52)
            } else {
                COL_BTN
            };
            let dur_fg = if capturing { COL_MUTED } else { COL_CYAN };
            let dur_lbl = duration_label(lang, dur_secs);
            draw_button(mem_dc, self.font_small, RC_BTN_DURATION, dur_bg, COL_CARD_BORDER, dur_fg, &dur_lbl);

            let clr_bg = if self.hover_btn == 2 && !capturing { rgb(0x46, 0x46, 0x52) } else { COL_BTN };
            let clr_fg = if capturing { COL_MUTED } else { COL_TEXT };
            draw_button(mem_dc, self.font_small, RC_BTN_CLEAR, clr_bg, COL_CARD_BORDER, clr_fg, clear_label(lang));

            // Controls card
            draw_rounded_box(mem_dc, RECT::new(20, 280, 640, 144), 10, COL_CARD, COL_CARD_BORDER);

            // Sliders
            for def in &SLIDERS {
                let v = self.state.get_param(def.param_idx);
                let disp = param_display_localized(lang, def.param_idx, v);
                self.draw_slider(mem_dc, def, slider_label(lang, def.param_idx), v, &disp);
            }

            // Toggle buttons
            let hpf_on = self.state.get_param(PARAM_HPF) >= 0.5;
            let bypass_on = self.state.get_param(PARAM_BYPASS) >= 0.5;
            draw_button(
                mem_dc,
                self.font_small,
                RC_BTN_HPF,
                if hpf_on { rgb(0x1D, 0x4E, 0xD8) } else { COL_BTN },
                if hpf_on { COL_ACCENT_HOV } else { COL_CARD_BORDER },
                COL_TEXT,
                hpf_button_label(lang, hpf_on),
            );
            draw_button(
                mem_dc,
                self.font_small,
                RC_BTN_BYPASS,
                if bypass_on { rgb(0xB4, 0x53, 0x09) } else { COL_BTN },
                if bypass_on { COL_AMBER } else { COL_CARD_BORDER },
                COL_TEXT,
                bypass_button_label(lang, bypass_on),
            );

            draw_text(
                mem_dc,
                self.font_small,
                COL_MUTED,
                RECT::new(364, 390, 280, 20),
                footer_hint(lang),
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
            );

            BitBlt(hdc_win, 0, 0, GUI_WIDTH, GUI_HEIGHT, mem_dc, 0, 0, SRCCOPY);
            SelectObject(mem_dc, old_bmp);
            DeleteObject(bmp);
            DeleteDC(mem_dc);
            EndPaint(hwnd, &ps);
        }
    }

    fn draw_lang_toggle(&self, hdc: HDC, lang: UiLang) {
        let r = RC_BTN_LANG;
        let half = r.width() / 2;
        let rc_en = RECT::new(r.left, r.top, half, r.height());
        let rc_ua = RECT::new(r.left + half, r.top, r.width() - half, r.height());
        draw_rounded_box(hdc, r, 6, COL_BTN, if self.hover_btn == 6 { COL_ACCENT_HOV } else { COL_CARD_BORDER });

        let en_active = lang == UiLang::En;
        if en_active {
            draw_rounded_box(hdc, RECT::new(rc_en.left + 1, rc_en.top + 1, rc_en.width() - 1, rc_en.height() - 2), 5, COL_ACCENT, COL_ACCENT);
        } else {
            draw_rounded_box(hdc, RECT::new(rc_ua.left, rc_ua.top + 1, rc_ua.width() - 1, rc_ua.height() - 2), 5, COL_ACCENT, COL_ACCENT);
        }

        draw_text(
            hdc,
            self.font_small,
            if en_active { rgb(255, 255, 255) } else { COL_MUTED },
            rc_en,
            "EN",
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        draw_text(
            hdc,
            self.font_small,
            if !en_active { rgb(255, 255, 255) } else { COL_MUTED },
            rc_ua,
            "UA",
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
    }

    fn draw_spectrum(&self, hdc: HDC, sr: f32, lang: UiLang) {
        let r = RC_CANVAS;
        draw_rounded_box(hdc, r, 8, COL_CANVAS, COL_CARD_BORDER);

        let pad_l = 34;
        let pad_r = 10;
        let pad_t = 12;
        let pad_b = 22;
        let gx = r.left + pad_l;
        let gy = r.top + pad_t;
        let gw = r.width() - pad_l - pad_r;
        let gh = r.height() - pad_t - pad_b;

        let db_to_y = |db: f32| -> i32 {
            let t = (db.clamp(-100.0, 0.0) / -100.0).clamp(0.0, 1.0);
            gy + (t * gh as f32).round() as i32
        };
        let freq_to_x = |f: f32| -> i32 {
            let t = ((f / 50.0).ln() / (20000.0f32 / 50.0).ln()).clamp(0.0, 1.0);
            gx + (t * gw as f32).round() as i32
        };

        unsafe {
            let pen_grid = CreatePen(PS_SOLID, 1, COL_GRID);
            let old_pen = SelectObject(hdc, pen_grid);

            for &db in &[0.0f32, -20.0, -40.0, -60.0, -80.0, -100.0] {
                let y = db_to_y(db);
                MoveToEx(hdc, gx, y, std::ptr::null_mut());
                LineTo(hdc, gx + gw, y);
                let lbl = format!("{:.0}", db);
                draw_text(
                    hdc,
                    self.font_small,
                    COL_MUTED,
                    RECT::new(r.left + 2, y - 7, pad_l - 6, 14),
                    &lbl,
                    DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
                );
            }

            for &(f, lbl) in &[
                (50.0f32, "50"),
                (100.0, "100"),
                (200.0, "200"),
                (500.0, "500"),
                (1000.0, "1k"),
                (2000.0, "2k"),
                (5000.0, "5k"),
                (10000.0, "10k"),
                (20000.0, "20k"),
            ] {
                let x = freq_to_x(f);
                MoveToEx(hdc, x, gy, std::ptr::null_mut());
                LineTo(hdc, x, gy + gh);
                draw_text(
                    hdc,
                    self.font_small,
                    COL_MUTED,
                    RECT::new(x - 16, gy + gh + 3, 32, 16),
                    lbl,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
            }

            SelectObject(hdc, old_pen);
            DeleteObject(pen_grid);

            // Noise floor subtle hint line
            let floor_db = param_floor_db(self.state.get_param(PARAM_FLOOR));
            let fy = db_to_y(floor_db);
            let pen_floor = CreatePen(PS_DASH, 1, rgb(0x52, 0x52, 0x62));
            let old_p = SelectObject(hdc, pen_floor);
            MoveToEx(hdc, gx, fy, std::ptr::null_mut());
            LineTo(hdc, gx + gw, fy);
            SelectObject(hdc, old_p);
            DeleteObject(pen_floor);

            // Live spectrum bars
            let (bars, active) = self.state.read_spectrum();
            if active {
                let pen_live = CreatePen(PS_SOLID, 2, COL_GREEN);
                let old_l = SelectObject(hdc, pen_live);
                let mut first = true;
                for (i, &db) in bars.iter().enumerate() {
                    let f = bar_freq_hz(i, SPECTRUM_BARS);
                    let x = freq_to_x(f);
                    let y = db_to_y(db);
                    if first {
                        MoveToEx(hdc, x, y, std::ptr::null_mut());
                        first = false;
                    } else {
                        LineTo(hdc, x, y);
                    }
                }
                SelectObject(hdc, old_l);
                DeleteObject(pen_live);
            }

            // Saved noise profile & shifted threshold curve
            let prof_snap = self.state.profile_data.lock().ok().map(|p| (p.valid, p.bins_db.clone()));
            if let Some((true, bins_db)) = prof_snap {
                let thresh_db = param_threshold_db(self.state.get_param(PARAM_THRESHOLD));
                let nyq = sr * 0.5;
                let max_bin = (PROFILE_BINS - 1) as f32;

                // Amber noise profile curve
                let pen_prof = CreatePen(PS_SOLID, 2, COL_AMBER);
                let old_p = SelectObject(hdc, pen_prof);
                for i in 0..SPECTRUM_BARS {
                    let f = bar_freq_hz(i, SPECTRUM_BARS);
                    let bf = (f * max_bin / nyq).clamp(0.0, max_bin);
                    let b0 = bf.floor() as usize;
                    let b1 = (b0 + 1).min(PROFILE_BINS - 1);
                    let frac = bf - b0 as f32;
                    let db = (1.0 - frac) * bins_db[b0] + frac * bins_db[b1];
                    let x = freq_to_x(f);
                    let y = db_to_y(db);
                    if i == 0 {
                        MoveToEx(hdc, x, y, std::ptr::null_mut());
                    } else {
                        LineTo(hdc, x, y);
                    }
                }
                SelectObject(hdc, old_p);
                DeleteObject(pen_prof);

                // Cyan effective threshold curve
                let pen_th = CreatePen(PS_SOLID, 2, COL_CYAN);
                let old_t = SelectObject(hdc, pen_th);
                for i in 0..SPECTRUM_BARS {
                    let f = bar_freq_hz(i, SPECTRUM_BARS);
                    let bf = (f * max_bin / nyq).clamp(0.0, max_bin);
                    let b0 = bf.floor() as usize;
                    let b1 = (b0 + 1).min(PROFILE_BINS - 1);
                    let frac = bf - b0 as f32;
                    let db = (1.0 - frac) * bins_db[b0] + frac * bins_db[b1] + thresh_db;
                    let x = freq_to_x(f);
                    let y = db_to_y(db);
                    if i == 0 {
                        MoveToEx(hdc, x, y, std::ptr::null_mut());
                    } else {
                        LineTo(hdc, x, y);
                    }
                }
                SelectObject(hdc, old_t);
                DeleteObject(pen_th);
            } else if !active {
                draw_text(
                    hdc,
                    self.font_small,
                    COL_MUTED,
                    RECT::new(gx, gy + gh / 2 - 10, gw, 20),
                    empty_canvas_hint(lang),
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
            }
        }

        let (leg_live, leg_prof, leg_th) = legend_labels(lang);
        draw_text(hdc, self.font_small, COL_GREEN, RECT::new(r.right - 240, r.top + 6, 70, 16), leg_live, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
        draw_text(hdc, self.font_small, COL_AMBER, RECT::new(r.right - 166, r.top + 6, 74, 16), leg_prof, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
        draw_text(hdc, self.font_small, COL_CYAN, RECT::new(r.right - 88, r.top + 6, 78, 16), leg_th, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
    }

    fn draw_slider(&self, hdc: HDC, def: &SliderDef, label: &str, val: f32, disp: &str) {
        let r = def.rect;
        draw_text(
            hdc,
            self.font_small,
            COL_TEXT,
            RECT::new(r.left, r.top, 180, 18),
            label,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        draw_text(
            hdc,
            self.font_small,
            COL_CYAN,
            RECT::new(r.right - 100, r.top, 100, 18),
            disp,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );

        let track_l = r.left + 6;
        let track_r = r.right - 6;
        let cy = r.top + 29;
        let fill_x = track_l + (((track_r - track_l) as f32) * val.clamp(0.0, 1.0)).round() as i32;

        draw_rounded_box(hdc, RECT::new(track_l, cy - 3, track_r - track_l, 6), 3, rgb(0x16, 0x16, 0x1B), rgb(0x3F, 0x3F, 0x48));
        if fill_x > track_l + 2 {
            draw_rounded_box(hdc, RECT::new(track_l, cy - 3, fill_x - track_l, 6), 3, COL_ACCENT, COL_ACCENT);
        }

        unsafe {
            let brush = CreateSolidBrush(rgb(0xF3, 0xF4, 0xF6));
            let pen = CreatePen(PS_SOLID, 2, COL_ACCENT);
            let old_b = SelectObject(hdc, brush);
            let old_p = SelectObject(hdc, pen);
            Ellipse(hdc, fill_x - 7, cy - 7, fill_x + 7, cy + 7);
            SelectObject(hdc, old_b);
            SelectObject(hdc, old_p);
            DeleteObject(brush);
            DeleteObject(pen);
        }
    }
}

fn draw_rounded_box(hdc: HDC, r: RECT, radius: i32, fill: COLORREF, border: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(fill);
        let pen = CreatePen(PS_SOLID, 1, border);
        let old_b = SelectObject(hdc, brush);
        let old_p = SelectObject(hdc, pen);
        RoundRect(hdc, r.left, r.top, r.right, r.bottom, radius, radius);
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        DeleteObject(brush);
        DeleteObject(pen);
    }
}

fn draw_button(
    hdc: HDC,
    font: HFONT,
    r: RECT,
    fill: COLORREF,
    border: COLORREF,
    text_color: COLORREF,
    label: &str,
) {
    draw_rounded_box(hdc, r, 6, fill, border);
    draw_text(hdc, font, text_color, r, label, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
}

fn draw_progress_button(hdc: HDC, font: HFONT, r: RECT, progress: f32, label: &str) {
    draw_rounded_box(hdc, r, 6, rgb(0x3A, 0x26, 0x10), COL_AMBER);
    let fw = ((r.width() - 2) as f32 * progress.clamp(0.0, 1.0)).round() as i32;
    if fw > 2 {
        draw_rounded_box(hdc, RECT::new(r.left + 1, r.top + 1, fw, r.height() - 2), 5, rgb(0xB4, 0x53, 0x09), COL_AMBER);
    }
    draw_text(hdc, font, rgb(255, 255, 255), r, label, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
}

fn draw_text(hdc: HDC, font: HFONT, color: COLORREF, mut rect: RECT, text: &str, flags: u32) {
    let w = wide(text);
    unsafe {
        let old_f = SelectObject(hdc, font);
        SetTextColor(hdc, color);
        DrawTextW(hdc, w.as_ptr(), -1, &mut rect, flags);
        SelectObject(hdc, old_f);
    }
}

#[inline]
fn lo_word(v: isize) -> i32 {
    (v as i16) as i32
}

#[inline]
fn hi_word(v: isize) -> i32 {
    (((v as usize) >> 16) as i16) as i32
}

unsafe extern "system" fn tooltip_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let cs = lparam as *const *mut c_void;
        if !cs.is_null() {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs) as isize);
        }
        return 0;
    }
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !hdc.is_null() {
                let td_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const TooltipData;
                if !td_ptr.is_null() {
                    let td = &*td_ptr;
                    let mut rc = RECT::new(0, 0, 1, 1);
                    GetClientRect(hwnd, &mut rc);
                    let w = rc.width().max(1);
                    let h = rc.height().max(1);
                    let box_rc = RECT::new(0, 0, w, h);
                    let bg_brush = CreateSolidBrush(COL_TOOLTIP_BG);
                    FillRect(hdc, &box_rc, bg_brush);
                    DeleteObject(bg_brush);

                    let border_pen = CreatePen(PS_SOLID, 1, COL_TOOLTIP_BORDER);
                    let old_p = SelectObject(hdc, border_pen);
                    MoveToEx(hdc, 0, 0, std::ptr::null_mut());
                    LineTo(hdc, w - 1, 0);
                    LineTo(hdc, w - 1, h - 1);
                    LineTo(hdc, 0, h - 1);
                    LineTo(hdc, 0, 0);
                    SelectObject(hdc, old_p);
                    DeleteObject(border_pen);

                    SetBkMode(hdc, TRANSPARENT);
                    let old_f = SelectObject(hdc, td.font);
                    SetTextColor(hdc, COL_TOOLTIP_TEXT);
                    rc = RECT::new(10, 7, (w - 20).max(1), (h - 14).max(1));
                    let wt = wide(&td.text);
                    DrawTextW(hdc, wt.as_ptr(), -1, &mut rc, DT_LEFT | DT_WORDBREAK);
                    SelectObject(hdc, old_f);
                }
                EndPaint(hwnd, &ps);
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_CREATE {
        let cs = lparam as *const *mut c_void;
        if !cs.is_null() {
            let ptr = *cs;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
        }
        return 0;
    }

    let win_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut EditorWindow;
    if win_ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let win = &mut *win_ptr;

    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            win.paint(hwnd);
            0
        }
        WM_TIMER => {
            if !win.combo_latency.is_null() {
                let mode_idx = LatencyMode::from_param(win.state.get_param(PARAM_LATENCY)) as isize;
                let cur = SendMessageW(win.combo_latency, CB_GETCURSEL, 0, 0);
                if cur != mode_idx {
                    SendMessageW(win.combo_latency, CB_SETCURSEL, mode_idx as WPARAM, 0);
                }
            }
            win.update_tooltip_hover();
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            let code = ((wparam >> 16) & 0xFFFF) as u32;
            if code == CBN_DROPDOWN {
                win.hide_tooltip();
            }
            if id == ID_COMBO_LATENCY && code == CBN_SELCHANGE {
                let sel = SendMessageW(win.combo_latency, CB_GETCURSEL, 0, 0);
                let mode = match sel {
                    0 => LatencyMode::Low,
                    2 => LatencyMode::High,
                    _ => LatencyMode::Balanced,
                };
                let val = mode.to_param();
                let io_changed = win.state.set_param(PARAM_LATENCY, val);
                win.state.notify_host_param(PARAM_LATENCY, val, io_changed);
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_LBUTTONDOWN => {
            win.hide_tooltip();
            let x = lo_word(lparam);
            let y = hi_word(lparam);
            let btn = EditorWindow::hit_btn(x, y);
            if btn == 6 {
                let new_lang = if x < RC_BTN_LANG.left + RC_BTN_LANG.width() / 2 {
                    UiLang::En
                } else {
                    UiLang::Uk
                };
                win.set_language(new_lang);
                InvalidateRect(hwnd, std::ptr::null(), 0);
                return 0;
            } else if btn == 1 {
                win.start_or_stop_capture();
                InvalidateRect(hwnd, std::ptr::null(), 0);
                return 0;
            } else if btn == 5 {
                win.cycle_duration();
                InvalidateRect(hwnd, std::ptr::null(), 0);
                return 0;
            } else if btn == 2 {
                win.clear_profile();
                InvalidateRect(hwnd, std::ptr::null(), 0);
                return 0;
            } else if btn == 3 {
                let new_v = if win.state.get_param(PARAM_HPF) >= 0.5 { 0.0 } else { 1.0 };
                win.state.set_param(PARAM_HPF, new_v);
                win.state.notify_host_param(PARAM_HPF, new_v, false);
                InvalidateRect(hwnd, std::ptr::null(), 0);
                return 0;
            } else if btn == 4 {
                let new_v = if win.state.get_param(PARAM_BYPASS) >= 0.5 { 0.0 } else { 1.0 };
                win.state.set_param(PARAM_BYPASS, new_v);
                win.state.notify_host_param(PARAM_BYPASS, new_v, false);
                InvalidateRect(hwnd, std::ptr::null(), 0);
                return 0;
            }

            for (i, def) in SLIDERS.iter().enumerate() {
                if def.rect.contains(x, y) {
                    win.dragging_slider = Some(i);
                    SetCapture(hwnd);
                    let v = EditorWindow::slider_value_from_x(def, x);
                    win.state.set_param(def.param_idx, v);
                    win.state.notify_host_param(def.param_idx, v, false);
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                    return 0;
                }
            }
            0
        }
        WM_LBUTTONDBLCLK => {
            win.hide_tooltip();
            let x = lo_word(lparam);
            let y = hi_word(lparam);
            let defs = default_params();
            for def in &SLIDERS {
                if def.rect.contains(x, y) {
                    let v = defs[def.param_idx];
                    win.state.set_param(def.param_idx, v);
                    win.state.notify_host_param(def.param_idx, v, false);
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                    return 0;
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            let x = lo_word(lparam);
            let y = hi_word(lparam);
            if let Some(i) = win.dragging_slider {
                let def = &SLIDERS[i];
                let v = EditorWindow::slider_value_from_x(def, x);
                win.state.set_param(def.param_idx, v);
                win.state.notify_host_param(def.param_idx, v, false);
                InvalidateRect(hwnd, std::ptr::null(), 0);
            } else {
                let h = EditorWindow::hit_btn(x, y);
                if h != win.hover_btn {
                    win.hover_btn = h;
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            if win.dragging_slider.take().is_some() {
                ReleaseCapture();
            }
            0
        }
        WM_DESTROY => 0,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
