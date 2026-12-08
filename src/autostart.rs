use anyhow::Result;

#[cfg(windows)]
const RUN_KEY_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const STARTUP_APPROVED_PATH: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
#[cfg(windows)]
const APP_VALUE_NAME: &str = "RustNotifb";
#[cfg(windows)]
const LEGACY_VALUE_NAME: &str = "RustInbox";

#[cfg(windows)]
fn expected_command() -> Result<String> {
    use anyhow::Context;
    let exe_path = std::env::current_exe().context("Không xác định được đường dẫn file .exe")?;
    Ok(format!("\"{}\" --tray", exe_path.display()))
}

/// Kiểm tra RustNotifb có đang được đăng ký tự khởi động với ĐÚNG đường dẫn .exe hiện tại không
pub fn is_autostart_enabled() -> bool {
    #[cfg(windows)]
    {
        use winreg::enums::*;
        use winreg::RegKey;

        let Ok(expected) = expected_command() else {
            return false;
        };
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(key) = hkcu.open_subkey_with_flags(RUN_KEY_PATH, KEY_READ) {
            if let Ok(val) = key.get_value::<String, _>(APP_VALUE_NAME) {
                return val.trim().eq_ignore_ascii_case(expected.trim());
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

        let command = expected_command()?;
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (key, _) = hkcu
            .create_subkey(RUN_KEY_PATH)
            .context("Không thể mở khóa Registry Run")?;
        key.set_value(APP_VALUE_NAME, &command)
            .context("Không thể ghi giá trị tự khởi động vào Registry")?;
        // Dọn khóa cũ RustInbox nếu còn sót lại
        let _ = key.delete_value(LEGACY_VALUE_NAME);

        if let Ok(approved) = hkcu.open_subkey_with_flags(STARTUP_APPROVED_PATH, KEY_SET_VALUE) {
            let _ = approved.delete_value(APP_VALUE_NAME);
            let _ = approved.delete_value(LEGACY_VALUE_NAME);
        }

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
            let _ = key.delete_value(LEGACY_VALUE_NAME);
        }
        if let Ok(approved) = hkcu.open_subkey_with_flags(STARTUP_APPROVED_PATH, KEY_SET_VALUE) {
            let _ = approved.delete_value(APP_VALUE_NAME);
            let _ = approved.delete_value(LEGACY_VALUE_NAME);
        }
        Ok(())
    }

    #[cfg(not(windows))]
    {
        Ok(())
    }
}
