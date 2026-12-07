use anyhow::{anyhow, Context, Result};
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserCookie {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub expiration_date: Option<f64>,
    #[serde(default)]
    pub secure: Option<bool>,
    #[serde(default)]
    pub http_only: Option<bool>,
    #[serde(default)]
    pub same_site: Option<serde_json::Value>,
    #[serde(default)]
    pub host_only: Option<bool>,
    #[serde(default)]
    pub session: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct WrappedCookies {
    cookies: Vec<BrowserCookie>,
}

#[derive(Debug, Clone)]
pub struct CookieBundle {
    pub header_value: String,
    pub c_user: String,
    pub i_user: Option<String>,
    pub datr: Option<String>,
    pub count: usize,
    pub expired_names: Vec<String>,
}

impl CookieBundle {
    pub fn load_from_file(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Không tìm thấy hoặc không đọc được file cookie: {}", path.display()))?;
        Self::parse_json(&raw)
    }

    pub fn parse_json(raw: &str) -> Result<Self> {
        let cookies: Vec<BrowserCookie> = if let Ok(list) = serde_json::from_str::<Vec<BrowserCookie>>(raw) {
            list
        } else if let Ok(wrapped) = serde_json::from_str::<WrappedCookies>(raw) {
            wrapped.cookies
        } else {
            return Err(anyhow!(
                "Định dạng cookie JSON không hợp lệ. Cần mảng JSON xuất từ trình duyệt (ví dụ Cookie-Editor)."
            ));
        };

        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64();

        let mut map: HashMap<String, String> = HashMap::new();
        let mut ordered_names: Vec<String> = Vec::new();
        let mut expired_names: Vec<String> = Vec::new();

        for c in cookies {
            if let Some(ref dom) = c.domain {
                let d = dom.to_ascii_lowercase();
                if !d.contains("facebook.com") && !d.contains("messenger.com") {
                    continue;
                }
            }
            if let Some(exp) = c.expiration_date {
                if exp > 0.0 && exp < now_secs {
                    expired_names.push(c.name.clone());
                    continue;
                }
            }
            if !map.contains_key(&c.name) {
                ordered_names.push(c.name.clone());
            }
            map.insert(c.name, c.value);
        }

        let c_user = map
            .get("c_user")
            .cloned()
            .ok_or_else(|| anyhow!("Thiếu cookie 'c_user' (hoặc đã hết hạn). Hãy xuất lại cookie Facebook khi đang đăng nhập."))?;

        if !map.contains_key("xs") {
            return Err(anyhow!(
                "Thiếu cookie 'xs' (hoặc đã hết hạn). Phiên đăng nhập không hợp lệ."
            ));
        }

        let i_user = map.get("i_user").cloned();
        let datr = map.get("datr").cloned();

        let header_value = ordered_names
            .iter()
            .filter_map(|name| map.get(name).map(|val| format!("{}={}", name, val)))
            .collect::<Vec<_>>()
            .join("; ");

        Ok(Self {
            header_value,
            c_user,
            i_user,
            datr,
            count: map.len(),
            expired_names,
        })
    }

    /// Trả về ID tài khoản đang hoạt động (ưu tiên i_user nếu cookie đang ở ngữ cảnh Page)
    pub fn active_actor_id(&self) -> &str {
        self.i_user.as_deref().unwrap_or(&self.c_user)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_browser_cookie_array() {
        let sample = r#"[
            {
                "name": "c_user",
                "value": "100012345678901",
                "domain": ".facebook.com",
                "path": "/",
                "expirationDate": 2524608000,
                "secure": true,
                "httpOnly": false,
                "sameSite": "no_restriction",
                "hostOnly": false,
                "session": false
            },
            {
                "name": "xs",
                "value": "42%3Aabc%3A2%3A1700000000",
                "domain": ".facebook.com",
                "path": "/",
                "secure": true,
                "httpOnly": true,
                "session": true
            }
        ]"#;
        let bundle = CookieBundle::parse_json(sample).unwrap();
        assert_eq!(bundle.c_user, "100012345678901");
        assert!(bundle.header_value.contains("c_user=100012345678901"));
        assert!(bundle.header_value.contains("xs=42%3Aabc%3A2%3A1700000000"));
    }
}
