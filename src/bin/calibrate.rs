use apo_spectral_denoiser::capture::{
    list_capture_devices, now_epoch_ms, preferred_device_index, record_pcm_for_profile,
    save_profile_atomic, PROFILE_PATH,
};
use apo_spectral_denoiser::dsp::{build_profile_with_stats, StateChunk};

fn main() {
    let duration_secs: f32 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse::<f32>().ok())
        .map(|v| v.clamp(1.0, 15.0))
        .unwrap_or(5.0);

    let devices = list_capture_devices();
    if devices.is_empty() {
        eprintln!("No capture devices found");
        std::process::exit(1);
    }
    for (id, name) in &devices {
        println!("Device {id}: {name}");
    }
    let sel = preferred_device_index(&devices);
    let (dev_id, dev_name) = &devices[sel];
    let sr = 48000u32;
    println!("Recording {duration_secs:.1}s fan noise from device {dev_id} ({dev_name}) at {sr} Hz...");

    let (pcm_l, pcm_r) = match record_pcm_for_profile(
        *dev_id,
        sr,
        duration_secs,
        |p, elapsed, _, _| {
            print!("\rProgress: {:3.0}% ({elapsed:.1}s)", p * 100.0);
            let _ = std::io::Write::flush(&mut std::io::stdout());
        },
        || false,
    ) {
        Ok(res) => res,
        Err(e) => {
            eprintln!("\nCapture failed: {e}");
            std::process::exit(1);
        }
    };
    println!("\nCaptured {} frames.", pcm_l.len());

    let rms_sq: f64 = pcm_l.iter().map(|&x| (x as f64) * (x as f64)).sum();
    let rms_db = 20.0 * ((rms_sq / pcm_l.len().max(1) as f64).sqrt().max(1e-12)).log10();
    println!("Input noise RMS: {rms_db:.2} dBFS");

    let (profile, kept, total) = build_profile_with_stats(&pcm_l, Some(&pcm_r), sr as f32)
        .expect("Failed to build profile from PCM");
    let clean_pct = (kept as f32 * 100.0 / total.max(1) as f32).round();
    let avg_db: f32 = profile.iter().sum::<f32>() / profile.len() as f32;
    let max_db: f32 = profile.iter().cloned().fold(-150.0f32, f32::max);
    println!(
        "Profile built: {} bins, clean frames={kept}/{total} ({clean_pct:.0}%), avg={avg_db:.2} dB, max={max_db:.2} dB",
        profile.len()
    );

    let mut chunk = StateChunk::default();
    chunk.capture_timestamp_ms = now_epoch_ms();
    chunk.sample_rate = sr as f32;
    chunk.profile_valid = true;
    chunk.profile_db = profile;

    save_profile_atomic(&chunk).expect("Failed to save profile.bin");
    println!("Saved profile to {PROFILE_PATH} (ts={})", chunk.capture_timestamp_ms);
}
