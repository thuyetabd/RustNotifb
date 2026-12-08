#![cfg_attr(windows, windows_subsystem = "windows")]

mod autostart;
mod bootstrap;
mod config;
mod cookies;
mod gui;
mod lightspeed;
mod mqtt;
mod notify;
mod sound;
mod ws_client;

use anyhow::{Context, Result};
use clap::Parser;
use config::AppConfig;
use lightspeed::parse_ls_resp;
use mqtt::{parse_packet, MqttPacket};
use notify::show_windows_toast;
use sound::ring_bell;
use std::fs;
use std::path::PathBuf;
use tokio::sync::watch;
use ws_client::log_line;

#[derive(Parser, Debug)]
#[command(
    name = "rustnotifb",
    version,
    about = "RustNotifb — Báo gõ mõ & thông báo khi có tin nhắn đến Fanpage Facebook bằng cookie"
)]
struct Cli {
    /// Đường dẫn file cấu hình JSON (mặc định: config.json cạnh file .exe)
    #[arg(short, long)]
    config: Option<PathBuf>,

    /// Khởi động ẩn trực tiếp xuống khay hệ thống (dùng cho tự khởi động cùng Windows)
    #[arg(long, alias = "background")]
    tray: bool,

    /// Kiểm tra ngay tiếng gõ mõ và thông báo
    #[arg(long)]
    test_bell: bool,

    /// Bật chế độ tự khởi động cùng Windows
    #[arg(long)]
    install_autostart: bool,

    /// Tắt chế độ tự khởi động cùng Windows
    #[arg(long)]
    remove_autostart: bool,

    /// Kiểm tra giải mã một khung hex MQTT (ví dụ 33 CC 14 ...) từ file text
    #[arg(long)]
    replay_hex: Option<PathBuf>,

    /// Bật cửa sổ log chi tiết các khung WebSocket/MQTT
    #[arg(long)]
    debug: bool,
}

#[cfg(windows)]
fn attach_or_alloc_console() {
    use windows_sys::Win32::System::Console::{
        AllocConsole, AttachConsole, ATTACH_PARENT_PROCESS,
    };
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            AllocConsole();
        }
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    #[cfg(windows)]
    if cli.debug || cli.replay_hex.is_some() || cli.test_bell {
        attach_or_alloc_console();
    }

    if cli.install_autostart {
        let cmd = autostart::install_autostart()?;
        println!("Đã bật tự khởi động cùng Windows: {}", cmd);
        return Ok(());
    }

    if cli.remove_autostart {
        autostart::remove_autostart()?;
        println!("Đã tắt tự khởi động cùng Windows.");
        return Ok(());
    }

    let base_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));

    let cfg_path = cli.config.unwrap_or_else(|| base_dir.join("config.json"));
    let mut cfg = AppConfig::load_or_default(&cfg_path)?;
    if cli.debug {
        cfg.debug_frames = true;
    }
    sound::set_current_volume(cfg.bell_volume);

    let custom_wav = cfg
        .bell_wav_path
        .as_deref()
        .map(|p| cfg.resolve_relative(&base_dir, p));

    if cli.test_bell {
        log_line("Đang thử phát tiếng gõ mõ...");
        let _ = show_windows_toast(
            "RustNotifb — Kiểm tra tiếng mõ",
            "Nhấp vào thông báo để mở Meta Business Suite!",
        );
        ring_bell(custom_wav.as_deref(), cfg.bell_repeats)?;
        log_line("Hoàn tất kiểm tra.");
        return Ok(());
    }

    if let Some(hex_file) = cli.replay_hex {
        run_replay_hex(&hex_file, custom_wav.as_deref(), &cfg)?;
        return Ok(());
    }

    let cookies_path = cfg.resolve_relative(&base_dir, &cfg.cookies_path);
    let (reload_tx, reload_rx) = watch::channel(0u64);

    let bg_cfg = cfg.clone();
    let bg_cookies = cookies_path.clone();
    let bg_wav = custom_wav.clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("Không khởi tạo được Tokio runtime");
        rt.block_on(ws_client::run_forever_with_reload(
            bg_cfg, bg_cookies, bg_wav, reload_rx,
        ));
    });

    #[cfg(windows)]
    {
        gui::run_gui(cfg, cfg_path, cookies_path, custom_wav, cli.tray, reload_tx);
    }

    #[cfg(not(windows))]
    {
        let _ = (reload_tx, cfg_path);
        loop {
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
    }

    Ok(())
}

fn run_replay_hex(
    hex_file: &PathBuf,
    custom_wav: Option<&std::path::Path>,
    cfg: &AppConfig,
) -> Result<()> {
    let raw_text = fs::read_to_string(hex_file)
        .with_context(|| format!("Không đọc được file hex: {}", hex_file.display()))?;
    let hex_only: String = raw_text
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect();
    if hex_only.len() % 2 != 0 {
        anyhow::bail!("Chuỗi hex có số ký tự lẻ ({})", hex_only.len());
    }
    let mut bytes = Vec::with_capacity(hex_only.len() / 2);
    for i in (0..hex_only.len()).step_by(2) {
        let b = u8::from_str_radix(&hex_only[i..i + 2], 16)?;
        bytes.push(b);
    }

    match parse_packet(&bytes)? {
        MqttPacket::Publish { topic, payload, .. } => {
            let msgs = parse_ls_resp(&payload);
            log_line(&format!(
                "Giải mã thành công {} tin nhắn trên topic {}.",
                msgs.len(),
                topic
            ));
            for m in msgs {
                log_line(&format!("-> {}", m.text));
                ring_bell(custom_wav, cfg.bell_repeats)?;
            }
        }
        other => log_line(&format!("Khung MQTT không phải PUBLISH: {:?}", other)),
    }
    Ok(())
}
