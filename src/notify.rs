use anyhow::Result;

/// Tạo URL hộp thư Meta Business Suite (gắn asset_id nếu có)
pub fn business_suite_url(page_id: Option<&str>) -> String {
    match page_id {
        Some(pid) if !pid.trim().is_empty() => format!(
            "https://business.facebook.com/latest/inbox/all?asset_id={}",
            pid.trim()
        ),
        _ => "https://business.facebook.com/latest/inbox/all".to_string(),
    }
}

/// Mở hộp thư Meta Business Suite bằng trình duyệt mặc định của Windows
pub fn open_business_suite(page_id: Option<&str>) {
    let url = business_suite_url(page_id);
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let op: Vec<u16> = std::ffi::OsStr::new("open")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let target: Vec<u16> = std::ffi::OsStr::new(&url)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            ShellExecuteW(
                core::ptr::null_mut(),
                op.as_ptr(),
                target.as_ptr(),
                core::ptr::null(),
                core::ptr::null(),
                SW_SHOWNORMAL,
            );
        }
    }

    #[cfg(not(windows))]
    {
        println!("[OPEN URL] {}", url);
    }
}

/// Hiển thị thông báo góc màn hình Windows (nhấp vào sẽ mở Meta Business Suite)
pub fn show_windows_toast(title: &str, body: &str) -> Result<()> {
    #[cfg(windows)]
    {
        crate::gui::show_tray_notification(title, body);
        Ok(())
    }

    #[cfg(not(windows))]
    {
        println!("[TOAST] {} — {}", title, body);
        Ok(())
    }
}
