# LEXA APO Spectral Denoiser

A lightweight, low-latency **x64 VST2 spectral noise suppressor** built in **pure Rust** (zero external runtime dependencies, ~275 KB DLL) specifically for **Equalizer APO** on Windows.

Designed as a fast, reliable replacement for ReaFir `Subtract` inside Equalizer APO — with built-in microphone noise-profile capture that works even when Equalizer APO's Configuration Editor runs offline without a live audio stream.

---

## Features

- **Low Latency (4–8× faster than default ReaFir 4096):**
  - `Low (10.7 ms)` — W=512, hop=128, zero-padded FFT=1024 (at 48 kHz)
  - `Balanced (21.3 ms)` — W=1024, hop=256, zero-padded FFT=2048 (default)
  - `High (42.7 ms)` — W=2048, hop=512, zero-padded FFT=4096
- **Built-in Live Microphone Profile Capture (`3s / 5s / 10s`):**
  - Captures directly from your microphone via Windows `winmm.dll` inside the plugin panel — works even when Equalizer APO's `Open panel` host has no live input audio.
  - Automatically bypasses the live denoiser during recording (`capture.flag`) so it captures the true raw noise floor.
  - **Early Stop:** click `Stop` anytime during a 5s or 10s capture to build the profile from what was already recorded.
  - **Outlier Rejection:** automatically discards transient spikes (`> 2.2×` median frame energy) such as clicks, coughs, footsteps, or distant voices.
- **Smooth, Natural Sound:**
  - Ephraim–Malah **Log-MMSE** estimator with time-anchored Decision-Directed smoothing (`tau_dd = 40–180 ms`), stereo linking, and psychoacoustic ERB-like frequency smoothing (eliminates watery musical noise even at `10.7 ms`).
  - Asymmetric Attack/Release gain smoothing (`6–12 ms` attack keeps consonants crisp; `25–95 ms` release smooths tails).
  - dB-domain reduction blend (`g.powf(reduction)`) for natural attenuation without dead digital silence.
  - Zero-latency 80 Hz 2nd-order Butterworth high-pass filter before spectral denoising.
  - Exact COLA periodic Hann reconstruction with click-free `Bypass (A/B)`.
- **Dual Persistence & Hot Reload:**
  - Saves full profile and parameters inside Equalizer APO `ChunkData` (`ASDN` v1, 8,252 bytes).
  - Atomically mirrors the profile to `C:\ProgramData\ApoSpectralDenoiser\profile.bin` so the live `audiodg.exe` audio worker hot-reloads new profiles within ~150 ms.
- **Bilingual UI (English / Ukrainian) + Tooltips:**
  - Defaults to **English (`EN`)** with one-click toggle to **Ukrainian (`UA`)** in the top-right header (saved to `C:\ProgramData\ApoSpectralDenoiser\ui_lang.txt`).
  - Dark-themed floating tooltips on every UI element.
- **Zero External Dependencies:** Pure Rust + direct Win32/GDI/WinMM FFI, zero heap allocations on the audio thread.

---

## Download & Installation

### Requirements
- Windows 10 / 11 (x64)
- **Equalizer APO 1.4.2+** (a build with VST2 `ChunkData` / out-of-process host support, e.g. `EqualizerAPO-x64-1.4.2-with-VST3-support`)

### Step 1 — Download
Download `LEXA_APO_Spectral_Denoiser_v1.0.1_win64.zip` from the **Releases** page:

> [Releases — latest](https://github.com/LEXAdesigns/LEXA-APO-Spectral-Denoiser/releases/latest)

Extract the archive. It contains:
- `apo_spectral_denoiser.dll` — the x64 VST2 plugin
- `calibrate.exe` — optional CLI helper to capture a noise profile from the terminal
- `README.md` and `LICENSE`

### Step 2 — Place the DLL
Copy `apo_spectral_denoiser.dll` to a folder readable by both your user account and Windows Audio (`audiodg.exe`):
- **Recommended:** `C:\ProgramData\ApoSpectralDenoiser\apo_spectral_denoiser.dll`
- Alternatively: `C:\Program Files\EqualizerAPO\VSTPlugins\apo_spectral_denoiser.dll`

*(Note: `C:\ProgramData\ApoSpectralDenoiser\` is created automatically when saving a profile or language preference, and allows updating without admin permissions.)*

### Step 3 — Add to Equalizer APO
1. Open **Equalizer APO Configuration Editor**.
2. Make sure your microphone configuration file is included from `C:\Program Files\EqualizerAPO\config\config.txt`, for example:
   ```text
   Include: my_mic.txt
   ```
   *(Equalizer APO watches `C:\Program Files\EqualizerAPO\config\` for live Instant Mode reloads.)*
3. In your microphone tab, add:
   - **Control → Device** → select your Capture microphone (e.g. `Microphone — Samson Meteor Mic`).
   - **Plugins → VST plugin** → select `apo_spectral_denoiser.dll`.
   - Keep **Zero latency (hybrid)** enabled if supported by your Equalizer APO build.
4. Click **Open panel**.

### Step 4 — Capture Your Noise Profile
1. In the plugin panel, choose your microphone from the left dropdown.
2. Select recording duration with the `3s / 5s / 10s` button:
   - `3s` — quick capture during a brief pause
   - `5s` — balanced default for noisy environments
   - `10s` — smoothest spectrum & lowest variance
3. Stay quiet (let only the fan/background noise play) and click **Capture**.
   - Click **Stop** if you want to finish early before the timer completes.
4. Check the status line (e.g. `Profile ready • 5.0s (96% clean) • 48.0 kHz`). The profile is automatically saved to both Equalizer APO and `C:\ProgramData\ApoSpectralDenoiser\profile.bin`.

---

## Controls & Latency Modes

| Control | Range / Options | Description |
| --- | --- | --- |
| **EN / UA** | `EN` (default) / `UA` | Switches entire UI and all tooltips between English and Ukrainian |
| **Capture / Stop** | 3s / 5s / 10s | Records raw background noise profile with auto-bypass and spike rejection |
| **Clear** | Button | Clears saved noise profile and syncs with Equalizer APO |
| **Latency** | `Low (10.7 ms)` / `Balanced (21.3 ms)` / `High (42.7 ms)` | FFT window & algorithmic latency mode |
| **Reduction** | `0–100%` (default `85%`) | Noise attenuation strength in dB domain |
| **Threshold Offset** | `-12..+24 dB` (default `+3.0 dB`) | Vertical shift above captured profile (raise to `+6..+9 dB` if faint hiss leaks through) |
| **Noise Floor** | `-60..0 dB` (default `-36.0 dB`) | Maximum attenuation limit |
| **Smoothing** | `0–100%` (default `65%`) | Time/frequency gain smoothing to reduce musical noise |
| **HPF 80 Hz** | `ON` (default) / `OFF` | Zero-latency 2nd-order Butterworth high-pass filter before denoising |
| **Bypass (A/B)** | `OFF` / `ON` | Click-free bypass keeping identical latency for A/B comparison |

*Tip:* Double-click any slider to reset it to its default value. Hover over any UI element for a detailed tooltip.

### Optional CLI Calibration
You can also capture a noise profile from PowerShell/CMD (default 5 seconds, pass seconds as an optional argument):
```powershell
.\calibrate.exe 10
```

---

## Building from Source

Requires Rust (`x86_64-pc-windows-msvc` toolchain with Visual Studio Build Tools):

```powershell
cargo test
cargo build --release --lib
cargo build --release --bin calibrate
```

Built outputs:
- `target\release\apo_spectral_denoiser.dll`
- `target\release\calibrate.exe`

---

## License

MIT License — see [LICENSE](LICENSE).
