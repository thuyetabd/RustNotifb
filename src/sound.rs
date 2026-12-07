use anyhow::Result;
use std::f32::consts::PI;
use std::path::Path;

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

/// Tổng hợp một tiếng gõ mõ gỗ ("cốc") với khoang rỗng đặc trưng và nhịp gõ dứt khoát
fn wooden_fish_hit(dt: f32, base_freq: f32) -> f32 {
    if dt < 0.0 || dt > 0.24 {
        return 0.0;
    }

    // Biên độ tấn công cực nhanh (1.2ms) rồi tắt gọn kiểu gỗ rỗng
    let attack = (dt / 0.0012).min(1.0);

    // Độ cao hơi rơi nhẹ ngay lúc dùi chạm gỗ tạo cảm giác "cốc" tự nhiên
    let pitch_drop = 1.0 + 0.075 * (-dt * 140.0).exp();
    let f0 = base_freq * pitch_drop;

    // Khoang gỗ chính (fundamental)
    let body_env = attack * (-dt * 26.0).exp();
    let body = 0.78 * (2.0 * PI * f0 * dt).sin();

    // Họa âm khoang rỗng không điều hòa (đặc trưng của mõ gỗ / woodblock)
    let overtone1_env = attack * (-dt * 52.0).exp();
    let overtone1 = 0.34 * (2.0 * PI * (f0 * 2.32) * dt).sin();

    let overtone2_env = attack * (-dt * 95.0).exp();
    let overtone2 = 0.16 * (2.0 * PI * (f0 * 3.47) * dt).sin();

    // Tiếng dùi gỗ gõ sắc nét ở 3ms đầu
    let click_env = attack * (-dt * 340.0).exp();
    let click = 0.28 * (2.0 * PI * 2450.0 * dt).sin() + 0.15 * (2.0 * PI * 3680.0 * dt).sin();

    body_env * body + overtone1_env * overtone1 + overtone2_env * overtone2 + click_env * click
}

/// Tạo âm thanh gõ mõ 2 nhịp ("cốc - cốc") chuẩn WAV 44.1kHz 16-bit mono trong RAM
pub fn generate_bell_wav() -> Vec<u8> {
    let sample_rate: u32 = 44_100;
    let duration_secs: f32 = 0.58;
    let total_samples = (sample_rate as f32 * duration_secs) as usize;
    let mut pcm_bytes = Vec::with_capacity(total_samples * 2);

    for i in 0..total_samples {
        let t = i as f32 / sample_rate as f32;
        // 2 nhịp gõ mõ gỗ rõ ràng: nhịp 1 (630 Hz) + nhịp 2 sau 0.22s (685 Hz)
        let sample = wooden_fish_hit(t, 630.0) + wooden_fish_hit(t - 0.22, 685.0);
        let clamped = (sample * 0.78).clamp(-1.0, 1.0);
        let value = (clamped * i16::MAX as f32) as i16;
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

/// Phát tiếng gõ mõ báo tin trên PC (dùng file .wav riêng nếu có, ngược lại dùng tiếng mõ tích hợp)
pub fn ring_bell(custom_wav: Option<&Path>, repeats: u32) -> Result<()> {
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

        let wav = generate_bell_wav();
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
        let _ = (custom_wav, generate_bell_wav());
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
        let wav = generate_bell_wav();
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert!(wav.len() > 40_000);
    }
}
