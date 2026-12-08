use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    /// Đường dẫn tới file cookie JSON xuất từ trình duyệt
    #[serde(default = "default_cookies_path")]
    pub cookies_path: String,

    /// ID Fanpage (asset_id trên URL Meta Business Suite), để null nếu muốn tự dò
    #[serde(default)]
    pub page_id: Option<String>,

    /// Đường dẫn file âm thanh .wav tùy chỉnh (để null sẽ dùng tiếng gõ mõ tích hợp sẵn)
    #[serde(default)]
    pub bell_wav_path: Option<String>,

    /// Số lần gõ mõ mỗi khi có tin nhắn mới
    #[serde(default = "default_bell_repeats")]
    pub bell_repeats: u32,

    /// Âm lượng chuông gõ mõ (0 - 100)
    #[serde(default = "default_bell_volume")]
    pub bell_volume: u8,

    /// Hiển thị thông báo góc màn hình Windows
    #[serde(default = "default_true")]
    pub show_toast: bool,

    /// Danh sách ID người gửi cần bỏ qua (ví dụ ID Page hoặc nhân viên trả lời)
    #[serde(default)]
    pub ignore_sender_ids: Vec<String>,

    /// Thời gian chờ cơ bản trước khi kết nối lại (giây)
    #[serde(default = "default_reconnect_secs")]
    pub reconnect_base_secs: u64,

    /// Chu kỳ gửi gói MQTT PINGREQ giữ kết nối (giây)
    #[serde(default = "default_ping_secs")]
    pub ping_interval_secs: u64,

    /// In chi tiết các gói tin MQTT/LightSpeed để kiểm tra
    #[serde(default)]
    pub debug_frames: bool,
}

fn default_cookies_path() -> String {
    "cookies.json".to_string()
}

fn default_bell_repeats() -> u32 {
    1
}

fn default_bell_volume() -> u8 {
    100
}

fn default_true() -> bool {
    true
}

fn default_reconnect_secs() -> u64 {
    5
}

fn default_ping_secs() -> u64 {
    25
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            cookies_path: default_cookies_path(),
            page_id: None,
            bell_wav_path: None,
            bell_repeats: default_bell_repeats(),
            bell_volume: default_bell_volume(),
            show_toast: true,
            ignore_sender_ids: Vec::new(),
            reconnect_base_secs: default_reconnect_secs(),
            ping_interval_secs: default_ping_secs(),
            debug_frames: false,
        }
    }
}

impl AppConfig {
    pub fn load_or_default(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Không thể đọc file cấu hình: {}", path.display()))?;
        let mut cfg: AppConfig = serde_json::from_str(&raw)
            .with_context(|| format!("File cấu hình JSON không hợp lệ: {}", path.display()))?;
        cfg.bell_volume = cfg.bell_volume.min(100);
        Ok(cfg)
    }

    pub fn save_to_file(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)?;
        fs::write(path, json)
            .with_context(|| format!("Không thể lưu file cấu hình: {}", path.display()))?;
        Ok(())
    }

    pub fn resolve_relative(&self, base_dir: &Path, target: &str) -> PathBuf {
        let p = PathBuf::from(target);
        if p.is_absolute() {
            p
        } else {
            base_dir.join(p)
        }
    }
}
