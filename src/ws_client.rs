use crate::bootstrap::{fetch_business_suite_bootstrap, DEFAULT_USER_AGENT};
use crate::config::AppConfig;
use crate::cookies::CookieBundle;
use crate::lightspeed::{build_ls_app_settings, build_ls_database_sync_request, count_unread_threads, inspect_ls_resp, parse_ls_resp_with_mode, IncomingMessage};
use crate::mqtt::{
    build_connect_packet, build_connect_username_zlib, build_pingreq_packet, build_puback_packet,
    build_publish_packet, build_subscribe_packet, parse_packet, MqttPacket,
};
use crate::gui::{self, TrayState};
use crate::notify::show_windows_toast;
use crate::sound::ring_bell;
use anyhow::{anyhow, Context, Result};
use chrono::Local;
use futures_util::{SinkExt, StreamExt};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::watch;
use tokio::time;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

const SUBSCRIBE_TOPICS: &[&str] = &["/ls_foreground_state", "/ls_resp", "/t_ms", "/orca_typing_notifications"];

struct Deduplicator {
    set: HashSet<String>,
    order: VecDeque<String>,
    capacity: usize,
}

impl Deduplicator {
    fn new(capacity: usize) -> Self {
        Self {
            set: HashSet::new(),
            order: VecDeque::new(),
            capacity,
        }
    }

    fn is_new(&mut self, key: String) -> bool {
        if self.set.contains(&key) {
            return false;
        }
        if self.order.len() >= self.capacity {
            if let Some(old) = self.order.pop_front() {
                self.set.remove(&old);
            }
        }
        self.set.insert(key.clone());
        self.order.push_back(key);
        true
    }
}

pub async fn run_forever_with_reload(
    cfg: AppConfig,
    cookies_path: PathBuf,
    custom_wav: Option<PathBuf>,
    mut reload_rx: watch::Receiver<u64>,
) {
    let mut dedup = Deduplicator::new(500);
    let mut backoff = cfg.reconnect_base_secs.max(3);

    loop {
        let cookies = match CookieBundle::load_from_file(&cookies_path) {
            Ok(c) => c,
            Err(e) => {
                let msg = format!("Chưa có cookie hợp lệ ({}). Hãy dán Cookie JSON vào giao diện.", e);
                log_line(&msg);
                gui::set_tray_state(TrayState::CookieError, "RustInbox — LỖI COOKIE! Nhấp để cập nhật");
                gui::update_status("Lỗi cookie — hãy dán Cookie JSON mới và bấm Lưu");
                if reload_rx.changed().await.is_err() {
                    return;
                }
                backoff = cfg.reconnect_base_secs.max(3);
                continue;
            }
        };

        log_line(&format!("Đã nạp {} cookie (c_user={}).", cookies.count, cookies.c_user));
        gui::set_tray_state(TrayState::Connecting, "RustInbox — Đang kiểm tra cookie...");
        gui::update_status("Đang kiểm tra phiên cookie trên Meta Business Suite...");
        log_line("Đang kiểm tra phiên cookie trên Meta Business Suite...");

        let bootstrap = match fetch_business_suite_bootstrap(&cookies, cfg.page_id.as_deref()).await {
            Ok(b) => {
                backoff = cfg.reconnect_base_secs.max(3);
                b
            }
            Err(e) => {
                let err_str = format!("{:#}", e);
                log_line(&format!("Lỗi xác thực phiên: {}", err_str));
                let is_cookie_dead = err_str.contains("hết hạn")
                    || err_str.contains("xác minh")
                    || err_str.contains("login")
                    || err_str.contains("checkpoint");

                if is_cookie_dead {
                    gui::set_tray_state(
                        TrayState::CookieError,
                        "RustInbox — COOKIE HỎNG/HẾT HẠN! Nhấp để dán lại",
                    );
                    gui::update_status("COOKIE HỎNG/HẾT HẠN — Đã tạm dừng, hãy dán Cookie JSON mới");
                    if cfg.show_toast {
                        let _ = show_windows_toast(
                            "RustInbox — Cookie Facebook bị hỏng/hết hạn",
                            "Đã tạm dừng để bảo vệ tài khoản. Nhấp biểu tượng đỏ dưới khay để dán cookie mới.",
                        );
                    }
                    // Dừng hẳn không spam Facebook cho tới khi người dùng dán cookie mới
                    if reload_rx.changed().await.is_err() {
                        return;
                    }
                    backoff = cfg.reconnect_base_secs.max(3);
                    continue;
                }

                gui::set_tray_state(TrayState::Connecting, "RustInbox — Lỗi mạng, đang thử lại...");
                gui::update_status(&format!("Lỗi kết nối mạng — thử lại sau {}s", backoff));
                tokio::select! {
                    _ = time::sleep(Duration::from_secs(backoff)) => {}
                    res = reload_rx.changed() => {
                        if res.is_err() { return; }
                        backoff = cfg.reconnect_base_secs.max(3);
                        continue;
                    }
                }
                backoff = (backoff * 2).min(300);
                continue;
            }
        };

        gui::set_detected_page_id(bootstrap.page_id.clone(), bootstrap.business_id.clone());
        log_line(&format!(
            "Xác thực OK | user={} | page={} | region={} | app_id={} | ls_sv={}",
            bootstrap.user_id,
            bootstrap.page_id.as_deref().unwrap_or("(tự động)"),
            bootstrap.region,
            bootstrap.app_id,
            bootstrap.ls_version
        ));
        gui::update_status(&format!(
            "Đang kết nối Page {}...",
            bootstrap.page_id.as_deref().unwrap_or(&bootstrap.user_id)
        ));

        let mut ignored_senders: HashSet<String> = cfg.ignore_sender_ids.iter().cloned().collect();
        if let Some(ref iu) = cookies.i_user {
            ignored_senders.insert(iu.clone());
        }
        if let Some(ref pid) = bootstrap.page_id {
            ignored_senders.insert(pid.clone());
        } else {
            ignored_senders.insert(cookies.c_user.clone());
        }

        let session_res = tokio::select! {
            r = run_ws_session(
                &cfg,
                &cookies,
                &bootstrap,
                &ignored_senders,
                &mut dedup,
                custom_wav.clone(),
            ) => Some(r),
            res = reload_rx.changed() => {
                if res.is_err() { return; }
                log_line("Nhận cookie mới từ giao diện — đang kết nối lại ngay...");
                backoff = cfg.reconnect_base_secs.max(3);
                None
            }
        };

        if let Some(res) = session_res {
            match res {
                Ok(()) => log_line("Kết nối WebSocket đã đóng. Đang chuẩn bị kết nối lại..."),
                Err(e) => log_line(&format!("Ngắt kết nối WebSocket: {:#}", e)),
            }
            gui::set_tray_state(TrayState::Connecting, "RustInbox — Mất kết nối, đang nối lại...");
            gui::update_status(&format!("Mất kết nối — tự nối lại sau {}s...", backoff));
            tokio::select! {
                _ = time::sleep(Duration::from_secs(backoff)) => {}
                r = reload_rx.changed() => {
                    if r.is_err() { return; }
                    backoff = cfg.reconnect_base_secs.max(3);
                    continue;
                }
            }
            backoff = (backoff * 2).min(120);
        }
    }
}

async fn run_ws_session(
    cfg: &AppConfig,
    cookies: &CookieBundle,
    bootstrap: &crate::bootstrap::SessionBootstrap,
    ignored_senders: &HashSet<String>,
    dedup: &mut Deduplicator,
    custom_wav: Option<PathBuf>,
) -> Result<()> {
    let mut req = bootstrap
        .ws_url
        .as_str()
        .into_client_request()
        .context("Không thể tạo yêu cầu WebSocket")?;

    let headers = req.headers_mut();
    headers.insert(
        "Cookie",
        HeaderValue::from_str(&cookies.header_value).context("Header Cookie WS không hợp lệ")?,
    );
    headers.insert(
        "Origin",
        HeaderValue::from_static("https://business.facebook.com"),
    );
    headers.insert(
        "User-Agent",
        HeaderValue::from_static(DEFAULT_USER_AGENT),
    );
    headers.insert(
        "Referer",
        HeaderValue::from_static("https://business.facebook.com/"),
    );
    headers.insert(
        "Accept-Language",
        HeaderValue::from_static("vi-VN,vi;q=0.9,en-US;q=0.8,en;q=0.7"),
    );

    log_line(&format!("Đang kết nối WebSocket tới {}...", bootstrap.ws_url));
    let (ws_stream, _resp) = connect_async(req)
        .await
        .context("Không thể bắt tay WebSocket tới máy chủ /chat của Meta")?;

    let (mut write, mut read) = ws_stream.split();

    let username_zlib = build_connect_username_zlib(
        &bootstrap.user_id,
        bootstrap.page_id.as_deref(),
        bootstrap.ig_account_id.as_deref(),
        bootstrap.session_id,
        &bootstrap.device_id,
        bootstrap.app_id,
        DEFAULT_USER_AGENT,
    )?;

    let connect_pkt = build_connect_packet("mqttwsclient", &username_zlib, 15);
    let connect_len = connect_pkt.len();
    write
        .send(Message::Binary(connect_pkt))
        .await
        .context("Không gửi được gói MQTT CONNECT")?;
    if cfg.debug_frames {
        log_line(&format!("[TX] MQTT CONNECT ({} B, MQIsdp JSON)", connect_len));
    }

    let mut ping_interval = time::interval(Duration::from_secs(cfg.ping_interval_secs.clamp(8, 12)));
    ping_interval.tick().await; // bỏ tick đầu tiên

    let mut sync_interval = time::interval(Duration::from_secs(20));
    sync_interval.tick().await; // bỏ tick đầu tiên

    let mut next_packet_id: u16 = 1;
    let mut next_ls_req_id: u64 = 1;
    let mut connected_ready = false;
    let mut baseline_ready = false;
    let mut last_seq_id: Option<i64> = None;
    let mut max_seen_ts_ms: i64 = 0;
    let mut typing_sync_at: Option<time::Instant> = None;
    let page_sync_params = bootstrap
        .page_id
        .as_deref()
        .map(|pid| format!(r#"{{"page_id":"{}"}}"#, pid));

    loop {
        tokio::select! {
            _ = ping_interval.tick() => {
                let ping = build_pingreq_packet();
                write.send(Message::Binary(ping.to_vec())).await.context("Lỗi gửi PINGREQ")?;
                if cfg.debug_frames {
                    log_line("[TX] MQTT PINGREQ (2 B)");
                }
            }
            _ = sync_interval.tick(), if connected_ready && baseline_ready => {
                let epoch_id = current_epoch_id();
                let sync_payload = build_ls_database_sync_request(
                    bootstrap.app_id,
                    205,
                    next_ls_req_id,
                    epoch_id,
                    &bootstrap.ls_version,
                    None,
                    page_sync_params.as_deref(),
                );
                next_ls_req_id += 1;
                let sync_pkt = build_publish_packet(
                    "/ls_req",
                    &sync_payload,
                    1,
                    Some(next_packet_id),
                );
                next_packet_id = next_packet_id.wrapping_add(1).max(1);
                write.send(Message::Binary(sync_pkt)).await?;
            }
            _ = async {
                if let Some(deadline) = typing_sync_at {
                    time::sleep_until(deadline).await;
                }
            }, if typing_sync_at.is_some() && connected_ready && baseline_ready => {
                typing_sync_at = None;
                let epoch_id = current_epoch_id();
                let sync_payload = build_ls_database_sync_request(
                    bootstrap.app_id,
                    205,
                    next_ls_req_id,
                    epoch_id,
                    &bootstrap.ls_version,
                    None,
                    page_sync_params.as_deref(),
                );
                next_ls_req_id += 1;
                let sync_pkt = build_publish_packet(
                    "/ls_req",
                    &sync_payload,
                    1,
                    Some(next_packet_id),
                );
                next_packet_id = next_packet_id.wrapping_add(1).max(1);
                write.send(Message::Binary(sync_pkt)).await?;
            }
            maybe_msg = read.next() => {
                let msg = match maybe_msg {
                    Some(Ok(m)) => m,
                    Some(Err(e)) => return Err(anyhow!("Lỗi đọc WebSocket: {}", e)),
                    None => return Ok(()),
                };

                match msg {
                    Message::Binary(bytes) => {
                        if cfg.debug_frames {
                            log_line(&format!("[RX] Binary frame {} B (prefix {:02X?})", bytes.len(), &bytes[..bytes.len().min(6)]));
                        }
                        match parse_packet(&bytes) {
                            Ok(MqttPacket::ConnAck { return_code }) => {
                                if return_code != 0 {
                                    if matches!(return_code, 4 | 5) {
                                        gui::set_tray_state(
                                            TrayState::CookieError,
                                            "RustInbox — COOKIE BỊ TỪ CHỐI! Nhấp để cập nhật",
                                        );
                                    }
                                    return Err(anyhow!("MQTT CONNACK từ chối kết nối (mã = {})", return_code));
                                }
                                log_line("Đã kết nối MQTT LightSpeed thành công! Đang lắng nghe tin nhắn đến Page...");
                                connected_ready = true;

                                // 1. Gửi cấu hình ứng dụng /ls_app_settings
                                let settings_payload = build_ls_app_settings(&bootstrap.ls_version);
                                let settings_pkt = build_publish_packet(
                                    "/ls_app_settings",
                                    &settings_payload,
                                    1,
                                    Some(next_packet_id),
                                );
                                next_packet_id = next_packet_id.wrapping_add(1).max(1);
                                write.send(Message::Binary(settings_pkt)).await?;

                                // 2. Đăng ký các kênh (/ls_resp dùng QoS 1 để nhận các gói SyncTransaction)
                                let sub_topics: Vec<(&str, u8)> = SUBSCRIBE_TOPICS
                                    .iter()
                                    .map(|&t| if t == "/ls_resp" { (t, 1) } else { (t, 0) })
                                    .collect();
                                let sub_pkt = build_subscribe_packet(next_packet_id, &sub_topics);
                                next_packet_id = next_packet_id.wrapping_add(1).max(1);
                                write.send(Message::Binary(sub_pkt)).await?;

                                // 3. Gửi yêu cầu đồng bộ Database Sync (type = 1) cho db=205 (hộp thư Page)
                                let page_sync_params = bootstrap
                                    .page_id
                                    .as_deref()
                                    .map(|pid| format!(r#"{{"page_id":"{}"}}"#, pid));
                                let epoch_id = current_epoch_id();
                                let sync_payload = build_ls_database_sync_request(
                                    bootstrap.app_id,
                                    205,
                                    next_ls_req_id,
                                    epoch_id,
                                    &bootstrap.ls_version,
                                    None,
                                    page_sync_params.as_deref(),
                                );
                                next_ls_req_id += 1;
                                let sync_pkt = build_publish_packet(
                                    "/ls_req",
                                    &sync_payload,
                                    1,
                                    Some(next_packet_id),
                                );
                                next_packet_id = next_packet_id.wrapping_add(1).max(1);
                                write.send(Message::Binary(sync_pkt)).await?;
                                if cfg.debug_frames {
                                    log_line(&format!(
                                        "[TX] /ls_req DatabaseSync db=205 app_id={} cursor=null params={}",
                                        bootstrap.app_id,
                                        page_sync_params.as_deref().unwrap_or("null")
                                    ));
                                }
                            }
                            Ok(MqttPacket::Publish { topic, qos, packet_id, payload }) => {
                                // Gửi ngay khung 4 B PUBACK nếu QoS 1
                                if qos == 1 {
                                    if let Some(pid) = packet_id {
                                        let ack = build_puback_packet(pid);
                                        write.send(Message::Binary(ack.to_vec())).await?;
                                        if cfg.debug_frames {
                                            log_line(&format!("[TX] MQTT PUBACK pid={} (4 B)", pid));
                                        }
                                    }
                                }

                                if cfg.debug_frames {
                                    log_line(&format!("[RX] PUBLISH topic={} len={} B", topic, payload.len()));
                                }

                                if topic == "/ls_resp" || topic == "/t_ms" {
                                    let meta = inspect_ls_resp(&payload);
                                    let is_reply = meta.as_ref().map(|m| m.is_reply).unwrap_or(false);

                                    if !is_reply {
                                        // Gói đẩy trực tiếp (request_id == null): kiểm tra typing hoặc tin nhắn mới
                                        if cfg.debug_frames {
                                            let preview = String::from_utf8_lossy(&payload);
                                            log_line(&format!("[RX] {} push: {}", topic, truncate_chars(&preview, 200)));
                                        }
                                        if meta.as_ref().map(|m| m.is_typing_stop).unwrap_or(false)
                                            && baseline_ready
                                        {
                                            // Đợi 1.8 giây sau khi khách ngừng gõ để Facebook kịp ghi tin nhắn rồi mới đồng bộ
                                            typing_sync_at = Some(time::Instant::now() + Duration::from_millis(1800));
                                        }

                                        let incoming = parse_ls_resp_with_mode(&payload, false);
                                        for item in incoming {
                                            if let Some(ts) = item.timestamp_ms {
                                                if ts > max_seen_ts_ms {
                                                    max_seen_ts_ms = ts;
                                                }
                                            }
                                            handle_incoming_message(
                                                item,
                                                ignored_senders,
                                                dedup,
                                                cfg,
                                                custom_wav.clone(),
                                            );
                                        }
                                    } else if let Some(m) = meta {
                                        // Phản hồi DatabaseSync (request_id != null)
                                        let seq = m.seq_id;
                                        let unread_opt = count_unread_threads(&payload);
                                        let pid_label = bootstrap.page_id.as_deref().unwrap_or(&bootstrap.user_id);

                                        // Cập nhật chấm đỏ theo trạng thái chưa đọc thực tế trên Facebook
                                        // (tôn trọng thao tác nhấp chuột trái đánh dấu đã đọc cho tới khi có seq mới)
                                        if let Some(unread_count) = unread_opt {
                                            gui::sync_unread_state(
                                                unread_count,
                                                seq.unwrap_or(0),
                                                pid_label,
                                            );
                                        }

                                        if !baseline_ready {
                                            let snapshot_items = parse_ls_resp_with_mode(&payload, true);
                                            for item in &snapshot_items {
                                                if let Some(ts) = item.timestamp_ms {
                                                    if ts > max_seen_ts_ms {
                                                        max_seen_ts_ms = ts;
                                                    }
                                                }
                                                let key = item.message_id.clone().unwrap_or_else(|| {
                                                    format!(
                                                        "{}:{}:{}",
                                                        item.thread_id.as_deref().unwrap_or(""),
                                                        item.timestamp_ms.unwrap_or(0) / 1000,
                                                        item.text
                                                    )
                                                });
                                                let _ = dedup.is_new(key);
                                            }
                                            last_seq_id = seq;
                                            baseline_ready = true;
                                            let seq_str = seq.map(|s| s.to_string()).unwrap_or_else(|| "?".to_string());
                                            let unread_cnt = unread_opt.unwrap_or(0);
                                            log_line(&format!(
                                                "Đồng bộ ban đầu OK (seq={}, {} chưa đọc). Sẵn sàng báo gõ mõ tin nhắn mới!",
                                                seq_str, unread_cnt
                                            ));
                                            if unread_opt.is_none() {
                                                gui::set_tray_state(
                                                    TrayState::Ok,
                                                    &format!("RustInbox — Đang theo dõi Page {}", pid_label),
                                                );
                                            }
                                            gui::update_status(&format!(
                                                "Đang chạy ngầm — Page {} ({} chưa đọc)",
                                                pid_label, unread_cnt
                                            ));
                                            if cfg.debug_frames {
                                                log_line(&format!("[DEBUG] Snapshot sp={:?}", m.sp));
                                            }
                                        } else if seq.is_some() && seq != last_seq_id {
                                            let prev_seq = last_seq_id.unwrap_or(0);
                                            let curr_seq = seq.unwrap_or(0);
                                            last_seq_id = seq;
                                            if curr_seq > prev_seq {
                                                if cfg.debug_frames {
                                                    log_line(&format!(
                                                        "[SYNC] Phát hiện thay đổi hộp thư: seq {} -> {}",
                                                        prev_seq, curr_seq
                                                    ));
                                                }
                                                let items = parse_ls_resp_with_mode(&payload, true);
                                                let mut notified = 0usize;
                                                for item in items {
                                                    let is_recent = item
                                                        .timestamp_ms
                                                        .map(|ts| ts >= max_seen_ts_ms)
                                                        .unwrap_or(true);
                                                    if !is_recent {
                                                        continue;
                                                    }
                                                    if let Some(ts) = item.timestamp_ms {
                                                        if ts > max_seen_ts_ms {
                                                            max_seen_ts_ms = ts;
                                                        }
                                                    }
                                                    handle_incoming_message(
                                                        item,
                                                        ignored_senders,
                                                        dedup,
                                                        cfg,
                                                        custom_wav.clone(),
                                                    );
                                                    notified += 1;
                                                }
                                                if cfg.debug_frames && notified == 0 {
                                                    log_line(&format!("[DEBUG] seq tăng nhưng không có tin nhắn mới (sp={:?})", m.sp));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            Ok(MqttPacket::PingResp) => {
                                if cfg.debug_frames {
                                    log_line("[RX] MQTT PINGRESP (2 B)");
                                }
                            }
                            Ok(MqttPacket::PubAck { packet_id }) => {
                                if cfg.debug_frames {
                                    log_line(&format!("[RX] MQTT PUBACK pid={}", packet_id));
                                }
                            }
                            Ok(MqttPacket::SubAck { packet_id }) => {
                                if cfg.debug_frames {
                                    log_line(&format!("[RX] MQTT SUBACK pid={}", packet_id));
                                }
                            }
                            Ok(MqttPacket::Other { packet_type, raw_len }) => {
                                if cfg.debug_frames {
                                    log_line(&format!("[RX] MQTT type={} len={} B", packet_type, raw_len));
                                }
                            }
                            Err(e) => {
                                if cfg.debug_frames {
                                    log_line(&format!("[RX] Không giải mã được gói MQTT: {}", e));
                                }
                            }
                        }
                    }
                    Message::Ping(v) => {
                        write.send(Message::Pong(v)).await?;
                    }
                    Message::Close(frame) => {
                        log_line(&format!("Máy chủ đóng WebSocket: {:?}", frame));
                        return Ok(());
                    }
                    _ => {}
                }
            }
        }
    }
}

pub fn handle_incoming_message(
    msg: IncomingMessage,
    ignored_senders: &HashSet<String>,
    dedup: &mut Deduplicator,
    cfg: &AppConfig,
    custom_wav: Option<PathBuf>,
) {
    // Bỏ qua nếu tin do chính Page hoặc tài khoản quản trị gửi đi
    if let Some(ref sid) = msg.sender_id {
        if ignored_senders.contains(sid) {
            log_line(&format!("[Bỏ qua] Tin từ sender={} (trùng Page/ID loại trừ): {}", sid, truncate_chars(&msg.text, 60)));
            return;
        }
    }

    let dedup_key = msg.message_id.clone().unwrap_or_else(|| {
        format!(
            "{}:{}:{}",
            msg.thread_id.as_deref().unwrap_or(""),
            msg.timestamp_ms.unwrap_or(0) / 1000,
            msg.text
        )
    });

    if !dedup.is_new(dedup_key) {
        return;
    }

    log_line(&format!(
        "TIN NHẮN MỚI | thread={} | mid={} | nội dung: {}",
        msg.thread_id.as_deref().unwrap_or("?"),
        msg.message_id.as_deref().unwrap_or("?"),
        msg.text
    ));
    gui::set_last_thread_id(msg.thread_id.clone());
    gui::set_tray_state(
        TrayState::Unread,
        &format!("RustInbox — CÓ TIN CHƯA ĐỌC: {}", truncate_chars(&msg.text, 60)),
    );
    gui::update_status(&format!("Tin mới (chưa đọc): {}", truncate_chars(&msg.text, 60)));

    let repeats = cfg.bell_repeats;
    let show_toast = cfg.show_toast;
    let preview = truncate_chars(&msg.text, 140);

    // Chạy chuông và thông báo ở luồng riêng để không chặn WebSocket
    tokio::task::spawn_blocking(move || {
        if show_toast {
            if let Err(e) = show_windows_toast("Tin nhắn mới tới Fanpage", &preview) {
                eprintln!("Không hiển thị được Toast: {}", e);
            }
        }
        if let Err(e) = ring_bell(custom_wav.as_deref(), repeats) {
            eprintln!("Không phát được chuông: {}", e);
        }
    });
}

fn current_epoch_id() -> i64 {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    ms << 22
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}...", collected)
    } else {
        collected
    }
}

pub fn log_line(msg: &str) {
    let ts = Local::now().format("%H:%M:%S");
    println!("[{}] {}", ts, msg);
}
