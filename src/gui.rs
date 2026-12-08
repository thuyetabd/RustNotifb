#[cfg(windows)]
mod win_impl {
    use crate::autostart;
    use crate::config::AppConfig;
    use crate::cookies::CookieBundle;
    use crate::notify::{
        open_business_suite, open_url, COOKIE_EDITOR_EXT_URL, GITHUB_REPO_URL,
    };
    use crate::sound::{self, ring_bell};
    use std::ffi::OsStr;
    use std::fs;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicI64, AtomicIsize, AtomicU32, Ordering};
    use std::sync::{Mutex, OnceLock};
    use tokio::sync::watch;
    use windows_sys::Win32::Foundation::{
        GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        CreateBitmap, CreateFontW, DeleteObject, COLOR_BTNFACE, HFONT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::Controls::{
        InitCommonControlsEx, ICC_BAR_CLASSES, INITCOMMONCONTROLSEX, TBM_SETPOS,
        TBM_SETRANGE, TBM_SETTICFREQ, TBS_AUTOTICKS, TBS_HORZ,
    };
    use windows_sys::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_NOSOUND, NIIF_USER,
        NIM_ADD, NIM_DELETE, NIM_MODIFY, NIN_BALLOONUSERCLICK, NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
        DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowW, GetCursorPos,
        GetMessageW, GetSystemMetrics, GetWindowTextLengthW, GetWindowTextW, LoadCursorW,
        MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
        SendMessageW, SetForegroundWindow, SetWindowTextW, ShowWindow, TrackPopupMenu,
        TranslateMessage, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CS_HREDRAW,
        CS_VREDRAW, ES_AUTOVSCROLL, ES_MULTILINE, ES_WANTRETURN, HICON, ICONINFO, IDC_ARROW,
        MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MF_SEPARATOR, MF_STRING, MSG, SIZE_MINIMIZED,
        SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_RESTORE, SW_SHOW, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
        WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_HSCROLL, WM_LBUTTONUP, WM_RBUTTONUP,
        WM_SETFONT, WM_SIZE, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_CLIENTEDGE,
        WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
    };

    const WM_APP_TRAY: u32 = WM_APP + 1;
    const WM_APP_STATUS: u32 = WM_APP + 2;
    const WM_APP_NOTIFY: u32 = WM_APP + 3;
    const WM_APP_ICON_STATE: u32 = WM_APP + 4;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum TrayState {
        Connecting,
        Ok,
        Unread,
        CookieError,
    }

    const ID_STATUS_LABEL: usize = 1001;
    const ID_COOKIE_EDIT: usize = 1002;
    const ID_BTN_SAVE: usize = 1003;
    const ID_BTN_TEST: usize = 1004;
    const ID_BTN_OPEN_WEB: usize = 1005;
    const ID_CHK_AUTOSTART: usize = 1006;
    const ID_BTN_TRAY: usize = 1007;
    const ID_BTN_COOKIE_EXT: usize = 1008;
    const ID_BTN_GITHUB: usize = 1009;
    const ID_VOL_LABEL: usize = 1010;
    const ID_VOL_SLIDER: usize = 1011;

    const MENU_OPEN_UI: usize = 2001;
    const MENU_OPEN_WEB: usize = 2002;
    const MENU_TEST_SOUND: usize = 2003;
    const MENU_OPEN_GITHUB: usize = 2004;
    const MENU_EXIT: usize = 2005;

    const BM_GETCHECK: u32 = 0x00F0;
    const BM_SETCHECK: u32 = 0x00F1;
    const EM_SETLIMITTEXT: u32 = 0x00C5;
    const TBM_GETPOS: u32 = 0x0400;
    const TRAY_UID: u32 = 1;

    struct AppState {
        cfg: AppConfig,
        cfg_path: PathBuf,
        cookies_path: PathBuf,
        custom_wav: Option<PathBuf>,
        reload_tx: watch::Sender<u64>,
        status_text: String,
        detected_page_id: Option<String>,
        detected_business_id: Option<String>,
        last_thread_id: Option<String>,
        pending_notif: Option<(String, String)>,
        icon_ok: isize,
        icon_unread: isize,
        icon_warn: isize,
        icon_err: isize,
        tray_state: TrayState,
        tray_tip: String,
        status_hwnd: isize,
        edit_hwnd: isize,
        chk_hwnd: isize,
        vol_label_hwnd: isize,
        vol_slider_hwnd: isize,
    }

    static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
    static CURRENT_SEQ: AtomicI64 = AtomicI64::new(0);
    static DISMISSED_SEQ: AtomicI64 = AtomicI64::new(0);
    static WM_TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
    static APP_STATE: OnceLock<Mutex<AppState>> = OnceLock::new();

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn copy_wide_into(src: &str, dst: &mut [u16]) {
        dst.fill(0);
        for (i, ch) in OsStr::new(src)
            .encode_wide()
            .take(dst.len().saturating_sub(1))
            .enumerate()
        {
            dst[i] = ch;
        }
    }

    /// Tạo icon 32x32 gọn nhẹ trong RAM theo trạng thái
    unsafe fn create_state_icon(state: TrayState) -> HICON {
        const W: i32 = 32;
        const H: i32 = 32;
        let mut pixels = vec![0u8; (W * H * 4) as usize];
        let mut mask = vec![0u8; ((W * H) / 8) as usize];

        let (bg_b, bg_g, bg_r): (u8, u8, u8) = match state {
            TrayState::Ok | TrayState::Unread => (242, 119, 24),
            TrayState::Connecting => (11, 158, 245),
            TrayState::CookieError => (38, 38, 220),
        };

        for y in 0..H {
            for x in 0..W {
                let dx = x as f32 - 15.5;
                let dy = y as f32 - 15.5;
                let dist = (dx * dx + dy * dy).sqrt();
                let idx = ((y * W + x) * 4) as usize;

                let badge_dx = x as f32 - 24.5;
                let badge_dy = y as f32 - 7.5;
                let badge_dist = (badge_dx * badge_dx + badge_dy * badge_dy).sqrt();

                if state == TrayState::Unread && badge_dist <= 6.8 {
                    if badge_dist <= 5.2 {
                        pixels[idx] = 68;
                        pixels[idx + 1] = 68;
                        pixels[idx + 2] = 239;
                        pixels[idx + 3] = 255;
                    } else {
                        pixels[idx] = 255;
                        pixels[idx + 1] = 255;
                        pixels[idx + 2] = 255;
                        pixels[idx + 3] = 255;
                    }
                } else if dist <= 14.5 {
                    let is_white = match state {
                        TrayState::CookieError => {
                            let bar = dx.abs() <= 2.3 && dy >= -9.0 && dy <= 2.5;
                            let dot = (dx * dx + (dy - 7.5) * (dy - 7.5)) <= 6.2;
                            bar || dot
                        }
                        _ => {
                            let in_bell_body =
                                (dx * dx / 36.0 + (dy + 1.0) * (dy + 1.0) / 42.0) <= 1.0;
                            let in_bell_base = dy >= 4.0 && dy <= 7.0 && dx.abs() <= 7.5;
                            let in_clapper = (dx * dx + (dy - 9.0) * (dy - 9.0)) <= 5.0;
                            in_bell_body || in_bell_base || in_clapper
                        }
                    };

                    if is_white {
                        pixels[idx] = 255;
                        pixels[idx + 1] = 255;
                        pixels[idx + 2] = 255;
                        pixels[idx + 3] = 255;
                    } else {
                        pixels[idx] = bg_b;
                        pixels[idx + 1] = bg_g;
                        pixels[idx + 2] = bg_r;
                        pixels[idx + 3] = 255;
                    }
                } else {
                    let bit_index = (y * W + x) as usize;
                    mask[bit_index / 8] |= 1 << (7 - (bit_index % 8));
                }
            }
        }

        let hbm_color = CreateBitmap(W, H, 1, 32, pixels.as_ptr() as *const _);
        let hbm_mask = CreateBitmap(W, H, 1, 1, mask.as_ptr() as *const _);

        let info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon = CreateIconIndirect(&info);
        DeleteObject(hbm_color as _);
        DeleteObject(hbm_mask as _);
        hicon
    }

    unsafe fn add_tray_icon(hwnd: HWND, hicon: HICON, tip: &str) {
        let mut nid: NOTIFYICONDATAW = core::mem::zeroed();
        nid.cbSize = core::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_APP_TRAY;
        nid.hIcon = hicon;
        copy_wide_into(tip, &mut nid.szTip);
        for _ in 0..10 {
            if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }

    unsafe fn update_tray_icon_and_tip(hwnd: HWND, hicon: HICON, tip: &str) {
        let mut nid: NOTIFYICONDATAW = core::mem::zeroed();
        nid.cbSize = core::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        nid.uFlags = NIF_ICON | NIF_TIP;
        nid.hIcon = hicon;
        copy_wide_into(tip, &mut nid.szTip);
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }

    unsafe fn remove_tray_icon(hwnd: HWND) {
        let mut nid: NOTIFYICONDATAW = core::mem::zeroed();
        nid.cbSize = core::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }

    unsafe fn push_tray_balloon(hwnd: HWND, hicon: HICON, title: &str, body: &str) {
        let mut nid: NOTIFYICONDATAW = core::mem::zeroed();
        nid.cbSize = core::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        nid.uFlags = NIF_INFO | NIF_ICON;
        nid.hIcon = hicon;
        nid.dwInfoFlags = NIIF_USER | NIIF_NOSOUND;
        copy_wide_into(title, &mut nid.szInfoTitle);
        copy_wide_into(body, &mut nid.szInfo);
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }

    pub fn update_status(text: &str) {
        if let Some(lock) = APP_STATE.get() {
            if let Ok(mut st) = lock.lock() {
                st.status_text = text.to_string();
            }
        }
        let raw_hwnd = MAIN_HWND.load(Ordering::SeqCst);
        if raw_hwnd != 0 {
            unsafe {
                PostMessageW(raw_hwnd as HWND, WM_APP_STATUS, 0, 0);
            }
        }
    }

    pub fn set_detected_page_id(page_id: Option<String>, business_id: Option<String>) {
        if let Some(lock) = APP_STATE.get() {
            if let Ok(mut st) = lock.lock() {
                st.detected_page_id = page_id;
                st.detected_business_id = business_id;
            }
        }
    }

    pub fn set_last_thread_id(thread_id: Option<String>) {
        if let Some(tid) = thread_id {
            if !tid.trim().is_empty() {
                if let Some(lock) = APP_STATE.get() {
                    if let Ok(mut st) = lock.lock() {
                        st.last_thread_id = Some(tid);
                    }
                }
            }
        }
    }

    pub fn set_tray_state(state: TrayState, tip: &str) {
        if let Some(lock) = APP_STATE.get() {
            if let Ok(mut st) = lock.lock() {
                st.tray_state = state;
                st.tray_tip = tip.to_string();
            }
        }
        let raw_hwnd = MAIN_HWND.load(Ordering::SeqCst);
        if raw_hwnd != 0 {
            unsafe {
                PostMessageW(raw_hwnd as HWND, WM_APP_ICON_STATE, 0, 0);
            }
        }
    }

    pub fn show_tray_notification(title: &str, body: &str) {
        if let Some(lock) = APP_STATE.get() {
            if let Ok(mut st) = lock.lock() {
                st.pending_notif = Some((title.to_string(), body.to_string()));
            }
        }
        let raw_hwnd = MAIN_HWND.load(Ordering::SeqCst);
        if raw_hwnd != 0 {
            unsafe {
                PostMessageW(raw_hwnd as HWND, WM_APP_NOTIFY, 0, 0);
            }
        }
    }

    pub fn sync_unread_state(unread_count: usize, seq_id: i64, page_label: &str) {
        if seq_id > 0 {
            CURRENT_SEQ.store(seq_id, Ordering::SeqCst);
        }
        if unread_count == 0 {
            DISMISSED_SEQ.store(0, Ordering::SeqCst);
            set_tray_state(
                TrayState::Ok,
                &format!("RustNotifb — Đang theo dõi Page {} (đã đọc hết)", page_label),
            );
        } else {
            let dismissed = DISMISSED_SEQ.load(Ordering::SeqCst);
            if seq_id == 0 || seq_id > dismissed {
                set_tray_state(
                    TrayState::Unread,
                    &format!(
                        "RustNotifb — Có {} hội thoại chưa đọc (nhấp icon để mở Business Suite)",
                        unread_count
                    ),
                );
            }
        }
    }

    unsafe fn show_window_front(hwnd: HWND) {
        ShowWindow(hwnd, SW_SHOW);
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }

    unsafe fn read_edit_text(edit_hwnd: HWND) -> String {
        let len = GetWindowTextLengthW(edit_hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(edit_hwnd, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..copied.max(0) as usize])
    }

    unsafe fn handle_save_cookies(hwnd: HWND) {
        let (edit_hwnd, cookies_path) = {
            let Some(lock) = APP_STATE.get() else { return };
            let st = lock.lock().unwrap();
            (st.edit_hwnd as HWND, st.cookies_path.clone())
        };

        let raw = read_edit_text(edit_hwnd);
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            let msg = to_wide("Bạn chưa dán nội dung Cookie JSON.");
            let title = to_wide("RustNotifb");
            MessageBoxW(hwnd, msg.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
            return;
        }

        match CookieBundle::parse_json(trimmed) {
            Ok(bundle) => {
                if let Err(e) = fs::write(&cookies_path, trimmed) {
                    let msg = to_wide(&format!("Không lưu được file cookies.json: {}", e));
                    let title = to_wide("RustNotifb — Lỗi lưu file");
                    MessageBoxW(hwnd, msg.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
                    return;
                }
                if let Some(lock) = APP_STATE.get() {
                    let mut st = lock.lock().unwrap();
                    let next_ver = *st.reload_tx.borrow() + 1;
                    let _ = st.reload_tx.send(next_ver);
                    st.status_text = format!(
                        "Đã lưu {} cookie (c_user={}). Đang kết nối lại...",
                        bundle.count, bundle.c_user
                    );
                }
                PostMessageW(hwnd, WM_APP_STATUS, 0, 0);
                let msg = to_wide(&format!(
                    "Đã lưu thành công {} cookie!\nRustNotifb đang tự động kết nối lại tới Meta Business Suite.",
                    bundle.count
                ));
                let title = to_wide("RustNotifb");
                MessageBoxW(hwnd, msg.as_ptr(), title.as_ptr(), MB_OK | MB_ICONINFORMATION);
            }
            Err(e) => {
                let msg = to_wide(&format!("Cookie JSON chưa hợp lệ:\n{}", e));
                let title = to_wide("RustNotifb — Lỗi định dạng");
                MessageBoxW(hwnd, msg.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
            }
        }
    }

    unsafe fn handle_test_sound() {
        let (custom_wav, repeats) = {
            let Some(lock) = APP_STATE.get() else { return };
            let st = lock.lock().unwrap();
            (st.custom_wav.clone(), st.cfg.bell_repeats)
        };
        show_tray_notification(
            "RustNotifb — Tin nhắn mới (Thử nghiệm)",
            "Nhấp vào thông báo này để mở Meta Business Suite!",
        );
        std::thread::spawn(move || {
            let _ = ring_bell(custom_wav.as_deref(), repeats);
        });
    }

    unsafe fn handle_volume_change() {
        let Some(lock) = APP_STATE.get() else { return };
        let (vol, vol_label_hwnd, cfg_copy, cfg_path) = {
            let mut st = lock.lock().unwrap();
            let pos = SendMessageW(st.vol_slider_hwnd as HWND, TBM_GETPOS, 0, 0).clamp(0, 100) as u8;
            st.cfg.bell_volume = pos;
            (
                pos,
                st.vol_label_hwnd as HWND,
                st.cfg.clone(),
                st.cfg_path.clone(),
            )
        };
        sound::set_current_volume(vol);
        let lbl = to_wide(&format!("Âm lượng gõ mõ: {}%", vol));
        SetWindowTextW(vol_label_hwnd, lbl.as_ptr());
        let _ = cfg_copy.save_to_file(&cfg_path);
    }

    unsafe fn clear_unread_badge() {
        let cur = CURRENT_SEQ.load(Ordering::SeqCst);
        if cur > 0 {
            DISMISSED_SEQ.store(cur, Ordering::SeqCst);
        }
        let changed = if let Some(lock) = APP_STATE.get() {
            if let Ok(mut st) = lock.lock() {
                if st.tray_state == TrayState::Unread {
                    st.tray_state = TrayState::Ok;
                    let tip = match st.detected_page_id.as_deref() {
                        Some(pid) => format!("RustNotifb — Đang theo dõi Page {}", pid),
                        None => "RustNotifb — Đang chạy ngầm".to_string(),
                    };
                    st.tray_tip = tip;
                    true
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };
        if changed {
            let raw_hwnd = MAIN_HWND.load(Ordering::SeqCst);
            if raw_hwnd != 0 {
                PostMessageW(raw_hwnd as HWND, WM_APP_ICON_STATE, 0, 0);
            }
        }
    }

    unsafe fn handle_open_web() {
        let (page_id, business_id, thread_id) = APP_STATE
            .get()
            .and_then(|l| l.lock().ok())
            .map(|st| {
                (
                    st.detected_page_id.clone(),
                    st.detected_business_id.clone(),
                    st.last_thread_id.clone(),
                )
            })
            .unwrap_or((None, None, None));
        open_business_suite(
            page_id.as_deref(),
            business_id.as_deref(),
            thread_id.as_deref(),
        );
    }

    unsafe fn handle_toggle_autostart(hwnd: HWND) {
        let chk_hwnd = {
            let Some(lock) = APP_STATE.get() else { return };
            lock.lock().unwrap().chk_hwnd as HWND
        };
        let checked = SendMessageW(chk_hwnd, BM_GETCHECK, 0, 0) != 0;
        let res = if checked {
            autostart::install_autostart().map(|cmd| {
                update_status(&format!("Đã bật tự khởi động Windows ({})", cmd));
            })
        } else {
            autostart::remove_autostart().map(|_| {
                update_status("Đã tắt tự khởi động cùng Windows");
            })
        };
        if let Err(e) = res {
            let msg = to_wide(&format!("Không thay đổi được tự khởi động Windows:\n{}", e));
            let title = to_wide("RustNotifb");
            MessageBoxW(hwnd, msg.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
            let actual = if autostart::is_autostart_enabled() { 1 } else { 0 };
            SendMessageW(chk_hwnd, BM_SETCHECK, actual, 0);
        }
    }

    unsafe fn show_tray_menu(hwnd: HWND) {
        let hmenu = CreatePopupMenu();
        if hmenu.is_null() {
            return;
        }
        AppendMenuW(hmenu, MF_STRING, MENU_OPEN_UI, to_wide("Mở giao diện RustNotifb").as_ptr());
        AppendMenuW(hmenu, MF_STRING, MENU_OPEN_WEB, to_wide("Mở Meta Business Suite").as_ptr());
        AppendMenuW(hmenu, MF_STRING, MENU_TEST_SOUND, to_wide("Thử tiếng mõ & thông báo").as_ptr());
        AppendMenuW(hmenu, MF_STRING, MENU_OPEN_GITHUB, to_wide("Trang GitHub (RustNotifb)").as_ptr());
        AppendMenuW(hmenu, MF_SEPARATOR, 0, core::ptr::null());
        AppendMenuW(hmenu, MF_STRING, MENU_EXIT, to_wide("Thoát RustNotifb").as_ptr());

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(
            hmenu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            core::ptr::null(),
        );
        DestroyMenu(hmenu);
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_APP_STATUS => {
                if let Some(lock) = APP_STATE.get() {
                    let (status_hwnd, text) = {
                        let st = lock.lock().unwrap();
                        (st.status_hwnd as HWND, st.status_text.clone())
                    };
                    if !status_hwnd.is_null() {
                        let w = to_wide(&format!("Trạng thái: {}", text));
                        SetWindowTextW(status_hwnd, w.as_ptr());
                    }
                }
                0
            }
            WM_APP_NOTIFY => {
                if let Some(lock) = APP_STATE.get() {
                    let (hicon, notif) = {
                        let mut st = lock.lock().unwrap();
                        let ic = match st.tray_state {
                            TrayState::Ok => st.icon_ok,
                            TrayState::Unread => st.icon_unread,
                            TrayState::Connecting => st.icon_warn,
                            TrayState::CookieError => st.icon_err,
                        };
                        (ic as HICON, st.pending_notif.take())
                    };
                    if let Some((title, body)) = notif {
                        push_tray_balloon(hwnd, hicon, &title, &body);
                    }
                }
                0
            }
            WM_APP_ICON_STATE => {
                if let Some(lock) = APP_STATE.get() {
                    let (hicon, tip) = {
                        let st = lock.lock().unwrap();
                        let ic = match st.tray_state {
                            TrayState::Ok => st.icon_ok,
                            TrayState::Unread => st.icon_unread,
                            TrayState::Connecting => st.icon_warn,
                            TrayState::CookieError => st.icon_err,
                        };
                        (ic as HICON, st.tray_tip.clone())
                    };
                    update_tray_icon_and_tip(hwnd, hicon, &tip);
                }
                0
            }
            WM_APP_TRAY => {
                let event = (lparam as u32) & 0xFFFF;
                match event {
                    WM_LBUTTONUP => {
                        let cur_state = APP_STATE
                            .get()
                            .and_then(|l| l.lock().ok())
                            .map(|st| st.tray_state);
                        if cur_state == Some(TrayState::CookieError) {
                            show_window_front(hwnd);
                        } else {
                            clear_unread_badge();
                            handle_open_web();
                        }
                    }
                    WM_RBUTTONUP => show_tray_menu(hwnd),
                    NIN_BALLOONUSERCLICK => {
                        clear_unread_badge();
                        handle_open_web();
                    }
                    _ => {}
                }
                0
            }
            WM_HSCROLL => {
                handle_volume_change();
                0
            }
            WM_COMMAND => {
                let id = (wparam as usize) & 0xFFFF;
                match id {
                    ID_BTN_SAVE => handle_save_cookies(hwnd),
                    ID_BTN_TEST | MENU_TEST_SOUND => handle_test_sound(),
                    ID_BTN_OPEN_WEB | MENU_OPEN_WEB => handle_open_web(),
                    ID_BTN_COOKIE_EXT => open_url(COOKIE_EDITOR_EXT_URL),
                    ID_BTN_GITHUB | MENU_OPEN_GITHUB => open_url(GITHUB_REPO_URL),
                    ID_CHK_AUTOSTART => handle_toggle_autostart(hwnd),
                    ID_BTN_TRAY => {
                        ShowWindow(hwnd, SW_HIDE);
                    }
                    MENU_OPEN_UI => show_window_front(hwnd),
                    MENU_EXIT => {
                        remove_tray_icon(hwnd);
                        DestroyWindow(hwnd);
                    }
                    _ => {}
                }
                0
            }
            WM_SIZE => {
                if wparam as u32 == SIZE_MINIMIZED {
                    ShowWindow(hwnd, SW_HIDE);
                    return 0;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_CLOSE => {
                ShowWindow(hwnd, SW_HIDE);
                0
            }
            WM_DESTROY => {
                remove_tray_icon(hwnd);
                if let Some(lock) = APP_STATE.get() {
                    let st = lock.lock().unwrap();
                    for ic in [st.icon_ok, st.icon_unread, st.icon_warn, st.icon_err] {
                        if ic != 0 {
                            DestroyIcon(ic as HICON);
                        }
                    }
                }
                PostQuitMessage(0);
                0
            }
            _ => {
                let tb_msg = WM_TASKBAR_CREATED.load(Ordering::SeqCst);
                if tb_msg != 0 && msg == tb_msg {
                    if let Some(lock) = APP_STATE.get() {
                        let (hicon, tip) = {
                            let st = lock.lock().unwrap();
                            let ic = match st.tray_state {
                                TrayState::Ok => st.icon_ok,
                                TrayState::Unread => st.icon_unread,
                                TrayState::Connecting => st.icon_warn,
                                TrayState::CookieError => st.icon_err,
                            };
                            (ic as HICON, st.tray_tip.clone())
                        };
                        add_tray_icon(hwnd, hicon, &tip);
                    }
                    return 0;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
    }

    pub fn run_gui(
        cfg: AppConfig,
        cfg_path: PathBuf,
        cookies_path: PathBuf,
        custom_wav: Option<PathBuf>,
        start_in_tray: bool,
        reload_tx: watch::Sender<u64>,
    ) {
        unsafe {
            let icc = INITCOMMONCONTROLSEX {
                dwSize: core::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_BAR_CLASSES,
            };
            InitCommonControlsEx(&icc);

            let class_name = to_wide("RustNotifbMainWindowClass");

            let mutex_name = to_wide("Local\\RustNotifbSingleInstance");
            let _mutex = CreateMutexW(core::ptr::null(), 1, mutex_name.as_ptr());
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let existing = FindWindowW(class_name.as_ptr(), core::ptr::null());
                if !existing.is_null() {
                    show_window_front(existing);
                }
                return;
            }

            let hinstance = GetModuleHandleW(core::ptr::null());
            let icon_ok = create_state_icon(TrayState::Ok);
            let icon_unread = create_state_icon(TrayState::Unread);
            let icon_warn = create_state_icon(TrayState::Connecting);
            let icon_err = create_state_icon(TrayState::CookieError);
            let hicon = icon_warn;

            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: hicon,
                hCursor: LoadCursorW(core::ptr::null_mut(), IDC_ARROW),
                hbrBackground: (COLOR_BTNFACE + 1) as _,
                lpszMenuName: core::ptr::null(),
                lpszClassName: class_name.as_ptr(),
            };
            RegisterClassW(&wc);

            let win_w = 590;
            let win_h = 520;
            let screen_w = GetSystemMetrics(SM_CXSCREEN);
            let screen_h = GetSystemMetrics(SM_CYSCREEN);
            let pos_x = ((screen_w - win_w) / 2).max(40);
            let pos_y = ((screen_h - win_h) / 2).max(40);

            let title = to_wide("RustNotifb v1.0.2 — Báo tin nhắn Fanpage");
            let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                style,
                pos_x,
                pos_y,
                win_w,
                win_h,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                hinstance,
                core::ptr::null(),
            );
            if hwnd.is_null() {
                return;
            }
            MAIN_HWND.store(hwnd as isize, Ordering::SeqCst);

            let font_name = to_wide("Segoe UI");
            let hfont: HFONT = CreateFontW(
                -14,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                0,
                0,
                font_name.as_ptr(),
            );

            let static_cls = to_wide("STATIC");
            let edit_cls = to_wide("EDIT");
            let btn_cls = to_wide("BUTTON");
            let trackbar_cls = to_wide("msctls_trackbar32");

            let status_hwnd = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                to_wide("Trạng thái: Đang khởi động...").as_ptr(),
                WS_CHILD | WS_VISIBLE,
                16,
                14,
                542,
                22,
                hwnd,
                ID_STATUS_LABEL as _,
                hinstance,
                core::ptr::null(),
            );

            let label_cookie = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                to_wide("Dán mảng Cookie JSON từ business.facebook.com:").as_ptr(),
                WS_CHILD | WS_VISIBLE,
                16,
                46,
                340,
                22,
                hwnd,
                core::ptr::null_mut(),
                hinstance,
                core::ptr::null(),
            );

            let btn_ext = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("Tải tiện ích lấy Cookie").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_PUSHBUTTON as u32),
                372,
                41,
                186,
                26,
                hwnd,
                ID_BTN_COOKIE_EXT as _,
                hinstance,
                core::ptr::null(),
            );

            let initial_cookie = fs::read_to_string(&cookies_path).unwrap_or_default();
            let edit_hwnd = CreateWindowExW(
                WS_EX_CLIENTEDGE,
                edit_cls.as_ptr(),
                to_wide(&initial_cookie).as_ptr(),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_VSCROLL
                    | WS_TABSTOP
                    | WS_BORDER
                    | (ES_MULTILINE as u32)
                    | (ES_AUTOVSCROLL as u32)
                    | (ES_WANTRETURN as u32),
                16,
                74,
                542,
                225,
                hwnd,
                ID_COOKIE_EDIT as _,
                hinstance,
                core::ptr::null(),
            );
            SendMessageW(edit_hwnd, EM_SETLIMITTEXT, 512 * 1024, 0);

            let initial_vol = cfg.bell_volume.min(100);
            let vol_label_hwnd = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                to_wide(&format!("Âm lượng gõ mõ: {}%", initial_vol)).as_ptr(),
                WS_CHILD | WS_VISIBLE,
                16,
                314,
                165,
                22,
                hwnd,
                ID_VOL_LABEL as _,
                hinstance,
                core::ptr::null(),
            );

            let vol_slider_hwnd = CreateWindowExW(
                0,
                trackbar_cls.as_ptr(),
                core::ptr::null(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | TBS_HORZ | TBS_AUTOTICKS,
                186,
                309,
                372,
                30,
                hwnd,
                ID_VOL_SLIDER as _,
                hinstance,
                core::ptr::null(),
            );
            SendMessageW(vol_slider_hwnd, TBM_SETRANGE, 1, (100isize) << 16);
            SendMessageW(vol_slider_hwnd, TBM_SETTICFREQ, 10, 0);
            SendMessageW(vol_slider_hwnd, TBM_SETPOS, 1, initial_vol as isize);

            let btn_save = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("Lưu Cookie & Kết nối").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_DEFPUSHBUTTON as u32),
                16,
                352,
                174,
                34,
                hwnd,
                ID_BTN_SAVE as _,
                hinstance,
                core::ptr::null(),
            );

            let btn_test = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("Thử tiếng mõ & popup").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_PUSHBUTTON as u32),
                200,
                352,
                174,
                34,
                hwnd,
                ID_BTN_TEST as _,
                hinstance,
                core::ptr::null(),
            );

            let btn_web = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("Mở Business Suite").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_PUSHBUTTON as u32),
                384,
                352,
                174,
                34,
                hwnd,
                ID_BTN_OPEN_WEB as _,
                hinstance,
                core::ptr::null(),
            );

            let chk_hwnd = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("Khởi động cùng Windows (tự thu nhỏ xuống khay)").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_AUTOCHECKBOX as u32),
                16,
                402,
                355,
                26,
                hwnd,
                ID_CHK_AUTOSTART as _,
                hinstance,
                core::ptr::null(),
            );
            if autostart::is_autostart_enabled() {
                SendMessageW(chk_hwnd, BM_SETCHECK, 1, 0);
            }

            let btn_tray = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("Thu nhỏ xuống khay").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_PUSHBUTTON as u32),
                384,
                398,
                174,
                32,
                hwnd,
                ID_BTN_TRAY as _,
                hinstance,
                core::ptr::null(),
            );

            let btn_github = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                to_wide("GitHub: thuyetabd/RustNotifb").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_PUSHBUTTON as u32),
                16,
                442,
                220,
                28,
                hwnd,
                ID_BTN_GITHUB as _,
                hinstance,
                core::ptr::null(),
            );

            for ctrl in [
                status_hwnd,
                label_cookie,
                btn_ext,
                edit_hwnd,
                vol_label_hwnd,
                btn_save,
                btn_test,
                btn_web,
                chk_hwnd,
                btn_tray,
                btn_github,
            ] {
                SendMessageW(ctrl, WM_SETFONT, hfont as WPARAM, 1);
            }

            let detected_page_id = cfg.page_id.clone();
            let _ = APP_STATE.set(Mutex::new(AppState {
                cfg,
                cfg_path,
                cookies_path,
                custom_wav,
                reload_tx,
                status_text: "Đang khởi động...".to_string(),
                detected_page_id,
                detected_business_id: None,
                last_thread_id: None,
                pending_notif: None,
                icon_ok: icon_ok as isize,
                icon_unread: icon_unread as isize,
                icon_warn: icon_warn as isize,
                icon_err: icon_err as isize,
                tray_state: TrayState::Connecting,
                tray_tip: "RustNotifb — Đang kết nối...".to_string(),
                status_hwnd: status_hwnd as isize,
                edit_hwnd: edit_hwnd as isize,
                chk_hwnd: chk_hwnd as isize,
                vol_label_hwnd: vol_label_hwnd as isize,
                vol_slider_hwnd: vol_slider_hwnd as isize,
            }));

            let tb_msg = RegisterWindowMessageW(to_wide("TaskbarCreated").as_ptr());
            WM_TASKBAR_CREATED.store(tb_msg, Ordering::SeqCst);
            add_tray_icon(hwnd, hicon, "RustNotifb — Đang kết nối...");

            if !start_in_tray {
                ShowWindow(hwnd, SW_SHOW);
            }

            let mut msg: MSG = core::mem::zeroed();
            while GetMessageW(&mut msg, core::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            DeleteObject(hfont as _);
        }
    }
}

#[cfg(windows)]
pub use win_impl::{
    run_gui, set_detected_page_id, set_last_thread_id, set_tray_state, show_tray_notification,
    sync_unread_state, update_status, TrayState,
};

#[cfg(not(windows))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayState {
    Connecting,
    Ok,
    Unread,
    CookieError,
}

#[cfg(not(windows))]
pub fn update_status(_text: &str) {}

#[cfg(not(windows))]
pub fn set_detected_page_id(_page_id: Option<String>, _business_id: Option<String>) {}

#[cfg(not(windows))]
pub fn set_last_thread_id(_thread_id: Option<String>) {}

#[cfg(not(windows))]
pub fn set_tray_state(_state: TrayState, _tip: &str) {}

#[cfg(not(windows))]
pub fn sync_unread_state(_unread_count: usize, _seq_id: i64, _page_label: &str) {}

#[cfg(not(windows))]
#[allow(dead_code)]
pub fn show_tray_notification(_title: &str, _body: &str) {}
