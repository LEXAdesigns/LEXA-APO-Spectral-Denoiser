use std::fs;

use crate::capture::{ensure_data_dir, DATA_DIR};
use crate::dsp::{param_floor_db, param_threshold_db, LatencyMode, PARAM_BYPASS, PARAM_FLOOR, PARAM_HPF, PARAM_LATENCY, PARAM_REDUCTION, PARAM_SMOOTHING, PARAM_THRESHOLD};

pub const UI_LANG_PATH: &str = r"C:\ProgramData\ApoSpectralDenoiser\ui_lang.txt";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum UiLang {
    En = 0,
    Uk = 1,
}

impl UiLang {
    #[inline]
    pub fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Uk,
            _ => Self::En,
        }
    }

    #[inline]
    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Uk => "uk",
        }
    }

    #[inline]
    pub fn from_code(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "uk" | "ua" => Self::Uk,
            _ => Self::En,
        }
    }
}

pub fn load_ui_lang() -> UiLang {
    load_ui_lang_from(UI_LANG_PATH)
}

pub fn load_ui_lang_from(path: &str) -> UiLang {
    match fs::read_to_string(path) {
        Ok(s) => UiLang::from_code(&s),
        Err(_) => UiLang::En,
    }
}

pub fn save_ui_lang(lang: UiLang) {
    let _ = ensure_data_dir();
    let tmp = format!("{UI_LANG_PATH}.tmp");
    if fs::write(&tmp, lang.code()).is_ok() {
        let _ = fs::rename(&tmp, UI_LANG_PATH);
    } else {
        let _ = fs::write(UI_LANG_PATH, lang.code());
    }
    let _ = DATA_DIR;
}

#[derive(Clone, Debug)]
pub enum StatusKind {
    NoProfile,
    ProfileLoaded { sample_rate: f32 },
    ProfileReady { secs: f32, clean_pct: f32, sample_rate: f32 },
    Capturing { elapsed: f32, total: f32, pct: f32 },
    CapturingStart { total: f32 },
    StoppingEarly,
    CaptureTooShort,
    CaptureError(String),
}

impl StatusKind {
    pub fn format(&self, lang: UiLang) -> String {
        match (self, lang) {
            (Self::NoProfile, UiLang::En) => "No profile captured — click Capture".to_string(),
            (Self::NoProfile, UiLang::Uk) => "Немає зліпка шуму — натисніть «Зліпок»".to_string(),

            (Self::ProfileLoaded { sample_rate }, UiLang::En) => {
                format!("Profile loaded • {:.1} kHz", sample_rate / 1000.0)
            }
            (Self::ProfileLoaded { sample_rate }, UiLang::Uk) => {
                format!("Зліпок завантажено • {:.1} кГц", sample_rate / 1000.0)
            }

            (Self::ProfileReady { secs, clean_pct, sample_rate }, UiLang::En) => {
                format!("Profile ready • {secs:.1}s ({clean_pct:.0}% clean) • {:.1} kHz", sample_rate / 1000.0)
            }
            (Self::ProfileReady { secs, clean_pct, sample_rate }, UiLang::Uk) => {
                format!("Зліпок готовий • {secs:.1}с ({clean_pct:.0}% чистих) • {:.1} кГц", sample_rate / 1000.0)
            }

            (Self::CapturingStart { total }, UiLang::En) => {
                format!("Stay quiet — recording noise ({total:.0}s)... click Stop to finish early")
            }
            (Self::CapturingStart { total }, UiLang::Uk) => {
                format!("Не шуміть — запис зліпка ({total:.0}с)... натисніть «Стоп», щоб завершити")
            }

            (Self::Capturing { elapsed, total, pct }, UiLang::En) => {
                format!("Recording noise... {elapsed:.1}s / {total:.0}s ({pct:.0}%) — click Stop to finish early")
            }
            (Self::Capturing { elapsed, total, pct }, UiLang::Uk) => {
                format!("Запис шуму... {elapsed:.1}с / {total:.0}с ({pct:.0}%) — натисніть «Стоп», щоб завершити")
            }

            (Self::StoppingEarly, UiLang::En) => "Stopping early and building profile...".to_string(),
            (Self::StoppingEarly, UiLang::Uk) => "Дострокова зупинка та побудова зліпка...".to_string(),

            (Self::CaptureTooShort, UiLang::En) => "Capture failed: audio buffer too short".to_string(),
            (Self::CaptureTooShort, UiLang::Uk) => "Помилка запису: занадто короткий фрагмент".to_string(),

            (Self::CaptureError(e), UiLang::En) => format!("Capture error: {e}"),
            (Self::CaptureError(e), UiLang::Uk) => format!("Помилка запису: {e}"),
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Self::CaptureTooShort | Self::CaptureError(_))
    }
}

pub const PRODUCT_NAME: &str = "LEXA APO Spectral Denoiser";

// Tooltip IDs
pub const TIP_SPECTRUM: u32 = 1;
pub const TIP_DEVICE: u32 = 2;
pub const TIP_CAPTURE: u32 = 3;
pub const TIP_DURATION: u32 = 4;
pub const TIP_CLEAR: u32 = 5;
pub const TIP_LATENCY: u32 = 6;
pub const TIP_SLIDER_REDUCTION: u32 = 7;
pub const TIP_SLIDER_THRESHOLD: u32 = 8;
pub const TIP_SLIDER_FLOOR: u32 = 9;
pub const TIP_SLIDER_SMOOTHING: u32 = 10;
pub const TIP_HPF: u32 = 11;
pub const TIP_BYPASS: u32 = 12;
pub const TIP_HEADER_BADGE: u32 = 13;
pub const TIP_LANG: u32 = 14;

pub fn header_badge(lang: UiLang, lat_ms: f32, sr_khz: f32) -> String {
    match lang {
        UiLang::En => format!("Latency: {lat_ms:.1} ms  •  {sr_khz:.1} kHz"),
        UiLang::Uk => format!("Затримка: {lat_ms:.1} мс  •  {sr_khz:.1} кГц"),
    }
}

pub fn legend_labels(lang: UiLang) -> (&'static str, &'static str, &'static str) {
    match lang {
        UiLang::En => ("● Live", "● Profile", "● Threshold"),
        UiLang::Uk => ("● Сигнал", "● Зліпок", "● Поріг"),
    }
}

pub fn empty_canvas_hint(lang: UiLang) -> &'static str {
    match lang {
        UiLang::En => "Click \"Capture\" while fan noise is playing to build a profile",
        UiLang::Uk => "Натисніть «Зліпок» під час шуму вентилятора, щоб створити профіль",
    }
}

pub fn no_device_label(lang: UiLang) -> &'static str {
    match lang {
        UiLang::En => "No capture device found",
        UiLang::Uk => "Пристрій запису не знайдено",
    }
}

pub fn capture_button_label(lang: UiLang, capturing: bool, dur_secs: u32, elapsed: f32) -> String {
    match (lang, capturing) {
        (UiLang::En, false) => format!("Capture ({dur_secs}s)"),
        (UiLang::En, true) => format!("Stop ({elapsed:.1}s)"),
        (UiLang::Uk, false) => format!("Зліпок ({dur_secs}с)"),
        (UiLang::Uk, true) => format!("Стоп ({elapsed:.1}с)"),
    }
}

pub fn duration_label(lang: UiLang, dur_secs: u32) -> String {
    match lang {
        UiLang::En => format!("{dur_secs}s"),
        UiLang::Uk => format!("{dur_secs}с"),
    }
}

pub fn clear_label(lang: UiLang) -> &'static str {
    match lang {
        UiLang::En => "Clear",
        UiLang::Uk => "Скинути",
    }
}

pub fn latency_label(lang: UiLang, mode: LatencyMode) -> &'static str {
    match (lang, mode) {
        (UiLang::En, LatencyMode::Low) => "Low (10.7 ms)",
        (UiLang::En, LatencyMode::Balanced) => "Balanced (21.3 ms)",
        (UiLang::En, LatencyMode::High) => "High (42.7 ms)",
        (UiLang::Uk, LatencyMode::Low) => "Низька (10.7 мс)",
        (UiLang::Uk, LatencyMode::Balanced) => "Баланс (21.3 мс)",
        (UiLang::Uk, LatencyMode::High) => "Точна (42.7 мс)",
    }
}

pub fn slider_label(lang: UiLang, param_idx: usize) -> &'static str {
    match (lang, param_idx) {
        (UiLang::En, PARAM_REDUCTION) => "Reduction",
        (UiLang::En, PARAM_THRESHOLD) => "Threshold Offset",
        (UiLang::En, PARAM_FLOOR) => "Noise Floor",
        (UiLang::En, PARAM_SMOOTHING) => "Smoothing",
        (UiLang::Uk, PARAM_REDUCTION) => "Подавлення",
        (UiLang::Uk, PARAM_THRESHOLD) => "Зсув порога",
        (UiLang::Uk, PARAM_FLOOR) => "Нижній поріг",
        (UiLang::Uk, PARAM_SMOOTHING) => "Згладжування",
        _ => "",
    }
}

pub fn param_display_localized(lang: UiLang, idx: usize, v: f32) -> String {
    match (lang, idx) {
        (_, PARAM_LATENCY) => latency_label(lang, LatencyMode::from_param(v)).to_string(),
        (_, PARAM_REDUCTION) => format!("{:.0}%", v.clamp(0.0, 1.0) * 100.0),
        (UiLang::En, PARAM_FLOOR) => format!("{:.1} dB", param_floor_db(v)),
        (UiLang::Uk, PARAM_FLOOR) => format!("{:.1} дБ", param_floor_db(v)),
        (UiLang::En, PARAM_THRESHOLD) => format!("{:+.1} dB", param_threshold_db(v)),
        (UiLang::Uk, PARAM_THRESHOLD) => format!("{:+.1} дБ", param_threshold_db(v)),
        (_, PARAM_SMOOTHING) => format!("{:.0}%", v.clamp(0.0, 1.0) * 100.0),
        (UiLang::En, PARAM_HPF) => if v >= 0.5 { "On".to_string() } else { "Off".to_string() },
        (UiLang::Uk, PARAM_HPF) => if v >= 0.5 { "Увімк".to_string() } else { "Вимк".to_string() },
        (UiLang::En, PARAM_BYPASS) => if v >= 0.5 { "On".to_string() } else { "Off".to_string() },
        (UiLang::Uk, PARAM_BYPASS) => if v >= 0.5 { "Увімк".to_string() } else { "Вимк".to_string() },
        _ => String::new(),
    }
}

pub fn hpf_button_label(lang: UiLang, on: bool) -> &'static str {
    match (lang, on) {
        (UiLang::En, true) => "HPF 80 Hz: ON",
        (UiLang::En, false) => "HPF 80 Hz: OFF",
        (UiLang::Uk, true) => "ФВЧ 80 Гц: УВІМК",
        (UiLang::Uk, false) => "ФВЧ 80 Гц: ВИМК",
    }
}

pub fn bypass_button_label(lang: UiLang, on: bool) -> &'static str {
    match (lang, on) {
        (UiLang::En, true) => "Bypass: ON",
        (UiLang::En, false) => "Bypass (A/B)",
        (UiLang::Uk, true) => "Обхід: УВІМК",
        (UiLang::Uk, false) => "Обхід (A/B)",
    }
}

pub fn footer_hint(lang: UiLang) -> &'static str {
    match lang {
        UiLang::En => "Hover for tooltips  •  Double-click slider to reset",
        UiLang::Uk => "Наведіть для підказки  •  Подвійний клік — скидання",
    }
}

pub fn tooltip_text(lang: UiLang, id: u32) -> &'static str {
    match (lang, id) {
        (UiLang::En, TIP_SPECTRUM) => "Spectrum analyzer (50 Hz – 20 kHz).\nGreen line — live input signal (during capture or active stream).\nAmber — captured noise profile (85th percentile).\nCyan — effective threshold (profile + Threshold Offset).\nDashed line — maximum attenuation floor (Noise Floor).",
        (UiLang::En, TIP_DEVICE) => "Select the microphone used for noise profile capture.\nMatch it to your Equalizer APO capture device (e.g. Samson Meteor Mic).",
        (UiLang::En, TIP_CAPTURE) => "Record a steady background noise profile (fan, hum, hiss).\nThe live denoiser automatically bypasses during capture, and sudden loud spikes (>2.2× median) are rejected.\nClick again while recording to stop early and build a profile from what was captured.",
        (UiLang::En, TIP_DURATION) => "Profile recording duration: 3 / 5 / 10 s.\nClick to cycle.\n• 3s — quick capture during a brief pause.\n• 5s — balanced default for noisy rooms.\n• 10s — lowest variance across frequencies and slow fan fluctuations.",
        (UiLang::En, TIP_CLEAR) => "Clear the saved noise profile.\nWithout a profile, spectral denoising is inactive (HPF 80 Hz remains active if enabled).\nChanges sync immediately with Equalizer APO.",
        (UiLang::En, TIP_LATENCY) => "FFT latency and resolution mode:\n• Low (10.7 ms) — minimum delay for calls and monitoring.\n• Balanced (21.3 ms) — best all-around choice for voice and fan noise.\n• High (42.7 ms) — highest frequency precision in the low end.",
        (UiLang::En, TIP_SLIDER_REDUCTION) => "Noise reduction strength (0–100%).\nApplied smoothly in the dB domain: 85% with a −36 dB floor yields ~−30.6 dB attenuation.\nLower to 70–80% if voice sounds slightly thin.\nDouble-click to reset to 85%.",
        (UiLang::En, TIP_SLIDER_THRESHOLD) => "Vertical shift above the noise profile (−12..+24 dB).\nRaise to +6..+9 dB if faint hiss peaks leak through.\nLower to 0..+3 dB if quiet speech tails get clipped.\nDouble-click to reset to +3.0 dB.",
        (UiLang::En, TIP_SLIDER_FLOOR) => "Maximum noise attenuation limit (−60..0 dB).\n−36 dB keeps a natural quiet floor without abrupt silence.\n−48..−60 dB suppresses more aggressively.\nDouble-click to reset to −36.0 dB.",
        (UiLang::En, TIP_SLIDER_SMOOTHING) => "Time and frequency gain smoothing (0–100%).\nReduces watery artifacts (musical noise).\nVery high values can slightly soften sharp consonants.\nDouble-click to reset to 65%.",
        (UiLang::En, TIP_HPF) => "80 Hz 2nd-order Butterworth high-pass filter (0 ms latency).\nRemoves sub-bass rumble, desk vibration, and plosive thumps before spectral denoising.",
        (UiLang::En, TIP_BYPASS) => "Instant A/B bypass.\nKeeps identical latency so toggling is click-free.\nUse it to compare noise reduction and voice clarity.",
        (UiLang::En, TIP_HEADER_BADGE) => "Current algorithmic latency and audio sample rate.\nChange the latency mode in the dropdown below.",
        (UiLang::En, TIP_LANG) => "Switch interface language: English (EN) / Ukrainian (UA).\nYour choice is saved automatically.",

        (UiLang::Uk, TIP_SPECTRUM) => "Спектральний аналізатор (50 Гц – 20 кГц).\nЗелена лінія — живий вхідний сигнал (під час запису або активного потоку).\nБурштинова — знятий зліпок шуму (85-й перцентиль).\nБлакитна — робочий поріг (зліпок + Зсув порога).\nПунктир — межа максимального подавлення (Нижній поріг).",
        (UiLang::Uk, TIP_DEVICE) => "Вибір мікрофона для запису зліпка шуму.\nМає збігатися з пристроєм запису в Equalizer APO (наприклад, Samson Meteor Mic).",
        (UiLang::Uk, TIP_CAPTURE) => "Запис зліпка постійного фонового шуму (вентилятор, гул, шипіння).\nНа час запису шумодав автоматично обходиться, а випадкові гучні сплески (>2.2× медіани) відсіваються.\nПовторний клік під час запису зупиняє її достроково та будує зліпок із записаного фрагмента.",
        (UiLang::Uk, TIP_DURATION) => "Тривалість запису зліпка шуму: 3 / 5 / 10 с.\nКлік перемикає по колу.\n• 3с — швидко зловити коротку паузу.\n• 5с — оптимальний баланс у шумних умовах.\n• 10с — найменший розкид по частотах і кращий облік коливань вентилятора.",
        (UiLang::Uk, TIP_CLEAR) => "Очистити збережений зліпок шуму.\nБез зліпка спектральне подавлення не працює (ФВЧ 80 Гц лишається активним, якщо увімкнений).\nЗміна миттєво синхронізується з Equalizer APO.",
        (UiLang::Uk, TIP_LATENCY) => "Режим затримки та точності FFT:\n• Низька (10.7 мс) — мінімум затримки для дзвінків і моніторингу.\n• Баланс (21.3 мс) — найкращий вибір для голосу та шуму вентилятора.\n• Точна (42.7 мс) — максимальна роздільність на низьких частотах.",
        (UiLang::Uk, TIP_SLIDER_REDUCTION) => "Сила подавлення шуму (0–100%).\nПрацює плавно у дБ-шкалі: 85% при нижньому порозі −36 дБ дає приблизно −30.6 дБ ослаблення.\nЗнизьте до 70–80%, якщо голос звучить дещо плоско.\nПодвійний клік скидає на 85%.",
        (UiLang::Uk, TIP_SLIDER_THRESHOLD) => "Вертикальний зсув порога відносно зліпка (−12..+24 дБ).\nПідвищте до +6..+9 дБ, якщо пробиваються залишки шипіння.\nЗменште до 0..+3 дБ, якщо обрізаються тихі закінчення слів.\nПодвійний клік скидає на +3.0 дБ.",
        (UiLang::Uk, TIP_SLIDER_FLOOR) => "Нижня межа ослаблення шуму (−60..0 дБ).\n−36 дБ залишає природний тихий фон без різкої «цифрової тиші».\n−48..−60 дБ глушить жорсткіше.\nПодвійний клік скидає на −36.0 дБ.",
        (UiLang::Uk, TIP_SLIDER_SMOOTHING) => "Згладжування підсилення по часу та частоті (0–100%).\nЗменшує «булькітливі» артефакти (musical noise).\nЗанадто високе значення може трохи пом’якшити чіткі приголосні.\nПодвійний клік скидає на 65%.",
        (UiLang::Uk, TIP_HPF) => "Фільтр високих частот 80 Гц (Баттерворт 2-го порядку, затримка 0 мс).\nПрибирає низький гул, вібрацію столу та задування мікрофона перед спектральним шумодавом.",
        (UiLang::Uk, TIP_BYPASS) => "Миттєвий обхід обробки (A/B-порівняння).\nЗберігає ту саму затримку, щоб при перемиканні не було клацань.\nЗручно оцінювати, скільки шуму прибрано та чи не спотворився голос.",
        (UiLang::Uk, TIP_HEADER_BADGE) => "Поточна алгоритмічна затримка плагіна та частота дискретизації.\nЗмінюється у випадаючому списку затримки нижче.",
        (UiLang::Uk, TIP_LANG) => "Перемикання мови інтерфейсу: англійська (EN) / українська (UA).\nВибір зберігається автоматично.",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_english_when_missing() {
        let missing = r"C:\ProgramData\ApoSpectralDenoiser\__definitely_missing_lang_file__.txt";
        assert_eq!(load_ui_lang_from(missing), UiLang::En);
        assert_eq!(UiLang::from_code("en"), UiLang::En);
        assert_eq!(UiLang::from_code("uk"), UiLang::Uk);
        assert_eq!(UiLang::from_code("UA"), UiLang::Uk);
        assert_eq!(UiLang::from_code("unknown"), UiLang::En);
    }

    #[test]
    fn all_tooltips_non_empty_in_en_and_uk() {
        for id in 1..=14u32 {
            assert!(!tooltip_text(UiLang::En, id).is_empty(), "empty EN tooltip id={id}");
            assert!(!tooltip_text(UiLang::Uk, id).is_empty(), "empty UK tooltip id={id}");
        }
    }

    #[test]
    fn status_formats_in_both_languages() {
        let samples = vec![
            StatusKind::NoProfile,
            StatusKind::ProfileLoaded { sample_rate: 48000.0 },
            StatusKind::ProfileReady { secs: 5.0, clean_pct: 96.0, sample_rate: 48000.0 },
            StatusKind::CapturingStart { total: 5.0 },
            StatusKind::Capturing { elapsed: 2.3, total: 5.0, pct: 46.0 },
            StatusKind::StoppingEarly,
            StatusKind::CaptureTooShort,
            StatusKind::CaptureError("boom".to_string()),
        ];
        for s in samples {
            let en = s.format(UiLang::En);
            let uk = s.format(UiLang::Uk);
            assert!(!en.is_empty());
            assert!(!uk.is_empty());
            assert_ne!(en, uk, "expected distinct EN/UK text for {s:?}");
        }
    }
}
