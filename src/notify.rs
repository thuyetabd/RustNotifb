use anyhow::Result;

pub const COOKIE_EDITOR_EXT_URL: &str =
    "https://chromewebstore.google.com/detail/cookie-editor/hlkenndednhfkekhgcdicdfddnkalmdm";
pub const GITHUB_REPO_URL: &str = "https://github.com/thuyetabd/RustNotifb";

/// Tạo URL hộp thư Meta Business Suite (mở thẳng hội thoại của người gửi nếu có thread_id)
pub fn business_suite_url(
    page_id: Option<&str>,
    business_id: Option<&str>,
    selected_item_id: Option<&str>,
) -> String {
    let base = "https://business.facebook.com/latest/inbox/all";
    let mut params: Vec<String> = Vec::new();

    if let Some(pid) = page_id.map(str::trim).filter(|s| !s.is_empty()) {
        params.push(format!("asset_id={}", pid));
        if let Some(bid) = business_id.map(str::trim).filter(|s| !s.is_empty()) {
            params.push(format!("business_id={}", bid));
        }
        if let Some(tid) = selected_item_id.map(str::trim).filter(|s| !s.is_empty()) {
            params.push(format!("selected_item_id={}", tid));
            params.push("thread_type=FB_MESSAGE".to_string());
            params.push(format!("mailbox_id={}", pid));
        }
    }

    if params.is_empty() {
        base.to_string()
    } else {
        format!("{}?{}", base, params.join("&"))
    }
}

/// Mở bất kỳ đường dẫn web nào bằng trình duyệt mặc định của Windows
pub fn open_url(url: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let op: Vec<u16> = std::ffi::OsStr::new("open")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let target: Vec<u16> = std::ffi::OsStr::new(url)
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

/// Mở hộp thư Meta Business Suite (hoặc thẳng hội thoại người gửi) bằng trình duyệt mặc định
pub fn open_business_suite(
    page_id: Option<&str>,
    business_id: Option<&str>,
    selected_item_id: Option<&str>,
) {
    let url = business_suite_url(page_id, business_id, selected_item_id);
    open_url(&url);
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
