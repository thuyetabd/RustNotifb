use crate::cookies::CookieBundle;
use anyhow::{anyhow, Context, Result};
use rand::Rng;
use regex::Regex;
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT, ACCEPT_LANGUAGE, COOKIE, UPGRADE_INSECURE_REQUESTS,
    USER_AGENT,
};
use std::time::Duration;
use url::Url;
use uuid::Uuid;

pub const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const DEFAULT_APP_ID: u64 = 514771569228061;

#[derive(Debug, Clone)]
pub struct SessionBootstrap {
    pub ws_url: String,
    pub session_id: u64,
    pub device_id: String,
    pub app_id: u64,
    pub user_id: String,
    pub page_id: Option<String>,
    pub business_id: Option<String>,
    pub ig_account_id: Option<String>,
    pub fb_dtsg: Option<String>,
    pub ls_version: String,
    pub region: String,
}

fn build_browser_headers(cookie_header: &str) -> Result<HeaderMap> {
    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static(DEFAULT_USER_AGENT));
    headers.insert(
        ACCEPT,
        HeaderValue::from_static(
            "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,image/apng,*/*;q=0.8",
        ),
    );
    headers.insert(
        ACCEPT_LANGUAGE,
        HeaderValue::from_static("vi-VN,vi;q=0.9,en-US;q=0.8,en;q=0.7"),
    );
    headers.insert(UPGRADE_INSECURE_REQUESTS, HeaderValue::from_static("1"));
    headers.insert(
        HeaderName::from_static("sec-ch-ua"),
        HeaderValue::from_static(r#""Google Chrome";v="131", "Chromium";v="131", "Not_A Brand";v="24""#),
    );
    headers.insert(
        HeaderName::from_static("sec-ch-ua-mobile"),
        HeaderValue::from_static("?0"),
    );
    headers.insert(
        HeaderName::from_static("sec-ch-ua-platform"),
        HeaderValue::from_static(r#""Windows""#),
    );
    headers.insert(
        HeaderName::from_static("sec-fetch-dest"),
        HeaderValue::from_static("document"),
    );
    headers.insert(
        HeaderName::from_static("sec-fetch-mode"),
        HeaderValue::from_static("navigate"),
    );
    headers.insert(
        HeaderName::from_static("sec-fetch-site"),
        HeaderValue::from_static("none"),
    );
    headers.insert(
        HeaderName::from_static("sec-fetch-user"),
        HeaderValue::from_static("?1"),
    );
    headers.insert(
        COOKIE,
        HeaderValue::from_str(cookie_header).context("Header Cookie chứa ký tự không hợp lệ")?,
    );
    Ok(headers)
}

pub async fn fetch_business_suite_bootstrap(
    cookies: &CookieBundle,
    configured_page_id: Option<&str>,
) -> Result<SessionBootstrap> {
    let headers = build_browser_headers(&cookies.header_value)?;

    let client = reqwest::Client::builder()
        .default_headers(headers)
        .timeout(Duration::from_secs(25))
        .build()
        .context("Không thể khởi tạo HTTP client")?;

    let primary_url = match configured_page_id {
        Some(pid) if !pid.trim().is_empty() => format!(
            "https://business.facebook.com/latest/inbox/all?asset_id={}",
            pid.trim()
        ),
        _ => "https://business.facebook.com/latest/inbox/all".to_string(),
    };

    let candidate_urls = [
        primary_url,
        "https://www.facebook.com/messages/".to_string(),
        "https://www.facebook.com/".to_string(),
    ];

    let mut last_http_err: Option<String> = None;
    let mut fetched_body: Option<String> = None;

    for target_url in &candidate_urls {
        let resp = match client.get(target_url).send().await {
            Ok(r) => r,
            Err(e) => {
                last_http_err = Some(format!("Lỗi kết nối tới {}: {}", target_url, e));
                continue;
            }
        };

        let final_url = resp.url().to_string();
        let status = resp.status();
        let body = resp
            .text()
            .await
            .unwrap_or_default();

        if final_url.contains("/login")
            || final_url.contains("checkpoint")
            || body.contains("login_form")
        {
            return Err(anyhow!(
                "Cookie Facebook đã hết hạn hoặc bị yêu cầu xác minh (URL đích: {}). Hãy đăng nhập lại trên trình duyệt và xuất file cookies.json mới.",
                final_url
            ));
        }

        if status.is_success() {
            fetched_body = Some(body);
            break;
        }

        last_http_err = Some(format!(
            "Meta trả về HTTP {} tại {}",
            status, final_url
        ));
    }

    let body = fetched_body.unwrap_or_else(|| {
        if let Some(ref err) = last_http_err {
            eprintln!(
                "[Cảnh báo] Không lấy được HTML bootstrap ({}). Chuyển sang kết nối WebSocket trực tiếp với cấu hình mặc định...",
                err
            );
        }
        String::new()
    });

    let fb_dtsg = extract_first(&body, r#""DTSGInitialData",\[\],\{"token":"([^"]+)""#)
        .or_else(|| extract_first(&body, r#""dtsg":\{"token":"([^"]+)""#));

    // Meta Business Suite MQTT sử dụng app_id 514771569228061 (tránh lấy nhầm appID của tiện ích khác trong HTML)
    let app_id = extract_first(&body, r#""mqttAppID":(\d+)"#)
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(DEFAULT_APP_ID);

    let detected_page_id = configured_page_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| extract_first(&body, r#""asset_id":"(\d+)""#))
        .or_else(|| extract_first(&body, r#""pageID":"(\d+)""#))
        .or_else(|| extract_first(&body, r#""page_id":"(\d+)""#));

    let raw_endpoint = extract_first(&body, r#""endpoint":"(wss:\\/\\/[^"]+)""#)
        .or_else(|| extract_first(&body, r#""endpoint":"(wss://[^"]+)""#))
        .map(|s| {
            s.replace("\\/", "/")
                .replace("\\u0026", "&")
                .replace("\\u0025", "%")
        });

    let business_id = extract_first(&body, r#""business_id":"(\d+)""#)
        .or_else(|| extract_first(&body, r#""businessID":"(\d+)""#));

    let ig_account_id = extract_first(&body, r#""INSTAGRAM_ACCOUNT_V2":"(\d+)""#)
        .or_else(|| extract_first(&body, r#""igAssetID":"(\d+)""#));

    let ls_version = extract_first(&body, r#""ls_sv":"(\d+)""#)
        .or_else(|| extract_first(&body, r#""version_id":"(\d+)""#))
        .or_else(|| extract_first(&body, r#""schemaVersion":"(\d+)""#))
        .unwrap_or_else(|| "30131748273097659".to_string());

    let device_id = Uuid::new_v4().to_string();
    let session_id: u64 = rand::thread_rng().gen_range(100_000_000_000_000..9_000_000_000_000_000);

    let (ws_url, region) = build_ws_url(raw_endpoint.as_deref(), session_id, &device_id);

    Ok(SessionBootstrap {
        ws_url,
        session_id,
        device_id,
        app_id,
        user_id: cookies.active_actor_id().to_string(),
        page_id: detected_page_id,
        business_id,
        ig_account_id,
        fb_dtsg,
        ls_version,
        region,
    })
}

fn extract_first(haystack: &str, pattern: &str) -> Option<String> {
    let re = Regex::new(pattern).ok()?;
    re.captures(haystack)
        .and_then(|caps| caps.get(1))
        .map(|m| m.as_str().to_string())
}

fn build_ws_url(raw_endpoint: Option<&str>, sid: u64, cid: &str) -> (String, String) {
    let base = raw_endpoint.unwrap_or("wss://edge-chat.facebook.com/chat?region=ash");
    if let Ok(mut parsed) = Url::parse(base) {
        let mut has_sid = false;
        let mut has_cid = false;
        let mut region = "ash".to_string();

        for (k, v) in parsed.query_pairs() {
            if k == "sid" {
                has_sid = true;
            } else if k == "cid" {
                has_cid = true;
            } else if k == "region" {
                region = v.to_string();
            }
        }

        {
            let mut pairs = parsed.query_pairs_mut();
            if !has_sid {
                pairs.append_pair("sid", &sid.to_string());
            }
            if !has_cid {
                pairs.append_pair("cid", cid);
            }
        }

        (parsed.to_string(), region)
    } else {
        let fallback = format!(
            "wss://edge-chat.facebook.com/chat?region=ash&sid={}&cid={}",
            sid, cid
        );
        (fallback, "ash".to_string())
    }
}
