use anyhow::Result;
use std::f32::consts::PI;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};

static CURRENT_VOLUME: AtomicU8 = AtomicU8::new(100);

pub fn set_current_volume(vol: u8) {
    CURRENT_VOLUME.store(vol.min(100), Ordering::SeqCst);
}

pub fn current_volume() -> u8 {
    CURRENT_VOLUME.load(Ordering::SeqCst).min(100)
}

#[cfg(windows)]
const SND_SYNC: u32 = 0x0000;
#[cfg(windows)]
const SND_MEMORY: u32 = 0x0004;
#[cfg(windows)]
const SND_NODEFAULT: u32 = 0x0002;
#[cfg(windows)]
const SND_FILENAME: u32 = 0x0002_0000;

#[cfg(windows)]
#[link(name = "winmm")]
extern "system" {
    fn PlaySoundW(psz_sound: *const u16, hmod: *mut core::ffi::c_void, fdw_sound: u32) -> i32;
}

/// Tổng hợp một tiếng gõ mõ gỗ ("CỐC!") to, vang, dứt khoát và rõ nét
fn wooden_fish_hit(dt: f32, base_freq: f32) -> f32 {
    if dt < 0.0 || dt > 0.28 {
        return 0.0;
    }

    let attack = (dt / 0.001).min(1.0);
    let pitch_drop = 1.0 + 0.08 * (-dt * 130.0).exp();
    let f0 = base_freq * pitch_drop;

    // Khoang gỗ chính cộng hưởng mạnh & ấm hơn
    let body_env = attack * (-dt * 18.5).exp();
    let body = 1.05 * (2.0 * PI * f0 * dt).sin();

    // Họa âm khoang rỗng đặc trưng của mõ gỗ
    let overtone1_env = attack * (-dt * 38.0).exp();
    let overtone1 = 0.52 * (2.0 * PI * (f0 * 2.31) * dt).sin();

    let overtone2_env = attack * (-dt * 72.0).exp();
    let overtone2 = 0.26 * (2.0 * PI * (f0 * 3.46) * dt).sin();

    // Tiếng dùi gỗ gõ sắc nét ở 3ms đầu giúp nghe rõ cả trong môi trường ồn
    let click_env = attack * (-dt * 280.0).exp();
    let click = 0.42 * (2.0 * PI * 2400.0 * dt).sin() + 0.22 * (2.0 * PI * 3600.0 * dt).sin();

    body_env * body + overtone1_env * overtone1 + overtone2_env * overtone2 + click_env * click
}

/// Tạo âm thanh gõ mõ 2 nhịp to rõ ("CỐC - CỐC!") chuẩn WAV 44.1kHz 16-bit mono theo âm lượng (0..=100)
pub fn generate_bell_wav(volume: u8) -> Vec<u8> {
    let sample_rate: u32 = 44_100;
    let duration_secs: f32 = 0.62;
    let total_samples = (sample_rate as f32 * duration_secs) as usize;
    let mut pcm_bytes = Vec::with_capacity(total_samples * 2);
    let vol_scale = (volume.min(100) as f32) / 100.0;

    for i in 0..total_samples {
        let t = i as f32 / sample_rate as f32;
        let raw = wooden_fish_hit(t, 640.0) + wooden_fish_hit(t - 0.22, 700.0);
        // Khuếch đại mềm bằng tanh để tối đa độ to mà không bị rè méo tiếng
        let boosted = (raw * 1.95).tanh();
        let scaled = (boosted * vol_scale * 0.98).clamp(-1.0, 1.0);
        let value = (scaled * i16::MAX as f32) as i16;
        pcm_bytes.extend_from_slice(&value.to_le_bytes());
    }

    let data_len = pcm_bytes.len() as u32;
    let riff_len = 36 + data_len;
    let byte_rate = sample_rate * 2;

    let mut wav = Vec::with_capacity(44 + pcm_bytes.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_len.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(&pcm_bytes);
    wav
}

/// Phát tiếng gõ mõ báo tin trên PC theo mức âm lượng hiện tại
pub fn ring_bell(custom_wav: Option<&Path>, repeats: u32) -> Result<()> {
    let vol = current_volume();
    if vol == 0 {
        return Ok(());
    }
    let times = repeats.max(1);

    #[cfg(windows)]
    {
        if let Some(path) = custom_wav {
            if path.exists() {
                use std::os::windows::ffi::OsStrExt;
                let wide: Vec<u16> = path
                    .as_os_str()
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                for _ in 0..times {
                    unsafe {
                        PlaySoundW(
                            wide.as_ptr(),
                            core::ptr::null_mut(),
                            SND_FILENAME | SND_SYNC | SND_NODEFAULT,
                        );
                    }
                }
                return Ok(());
            }
        }

        let wav = generate_bell_wav(vol);
        for _ in 0..times {
            unsafe {
                PlaySoundW(
                    wav.as_ptr() as *const u16,
                    core::ptr::null_mut(),
                    SND_MEMORY | SND_SYNC | SND_NODEFAULT,
                );
            }
        }
        Ok(())
    }

    #[cfg(not(windows))]
    {
        let _ = (custom_wav, generate_bell_wav(vol));
        for _ in 0..times {
            print!("\x07");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_wav_header() {
        let wav = generate_bell_wav(100);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert!(wav.len() > 40_000);
    }
}
