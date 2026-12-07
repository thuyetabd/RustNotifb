use anyhow::Result;

#[cfg(windows)]
const RUN_KEY_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const APP_VALUE_NAME: &str = "RustInbox";

/// Kiểm tra xem RustInbox đã bật tự khởi động cùng Windows hay chưa
pub fn is_autostart_enabled() -> bool {
    #[cfg(windows)]
    {
        use winreg::enums::*;
        use winreg::RegKey;

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(key) = hkcu.open_subkey_with_flags(RUN_KEY_PATH, KEY_READ) {
            if let Ok(val) = key.get_value::<String, _>(APP_VALUE_NAME) {
                return !val.trim().is_empty();
            }
        }
        false
    }

    #[cfg(not(windows))]
    {
        false
    }
}

/// Đăng ký tự khởi động cùng Windows ở chế độ thu nhỏ xuống khay (--tray)
pub fn install_autostart() -> Result<String> {
    #[cfg(windows)]
    {
        use anyhow::Context;
        use winreg::enums::*;
        use winreg::RegKey;

        let exe_path =
            std::env::current_exe().context("Không xác định được đường dẫn file .exe")?;
        let command = format!("\"{}\" --tray", exe_path.display());

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (key, _) = hkcu
            .create_subkey(RUN_KEY_PATH)
            .context("Không thể mở khóa Registry Run")?;
        key.set_value(APP_VALUE_NAME, &command)
            .context("Không thể ghi giá trị tự khởi động vào Registry")?;
        Ok(command)
    }

    #[cfg(not(windows))]
    {
        Ok("(Chỉ hỗ trợ tự khởi động trên Windows)".to_string())
    }
}

/// Gỡ đăng ký tự khởi động cùng Windows
pub fn remove_autostart() -> Result<()> {
    #[cfg(windows)]
    {
        use winreg::enums::*;
        use winreg::RegKey;

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(key) = hkcu.open_subkey_with_flags(RUN_KEY_PATH, KEY_SET_VALUE) {
            let _ = key.delete_value(APP_VALUE_NAME);
        }
        Ok(())
    }

    #[cfg(not(windows))]
    {
        Ok(())
    }
}
