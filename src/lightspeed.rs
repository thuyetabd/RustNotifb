use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Clone)]
pub struct IncomingMessage {
    pub message_id: Option<String>,
    pub text: String,
    pub thread_id: Option<String>,
    pub sender_id: Option<String>,
    pub timestamp_ms: Option<i64>,
    pub operations: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct OuterLsResp {
    #[allow(dead_code)]
    request_id: Option<Value>,
    payload: Option<Value>,
    #[serde(default)]
    sp: Vec<String>,
    #[allow(dead_code)]
    target: Option<Value>,
}

/// Tạo payload `/ls_req` đồng bộ cơ sở dữ liệu LightSpeed (type = 1) ngay sau khi MQTT CONNACK
pub fn build_ls_database_sync_request(
    app_id: u64,
    database: u64,
    request_id: u64,
    epoch_id: i64,
    ls_version: &str,
    last_applied_cursor: Option<&str>,
    sync_params: Option<&str>,
) -> Vec<u8> {
    let version_num = ls_version.parse::<u64>().unwrap_or(30131748273097659);
    let inner_payload = json!({
        "database": database,
        "epoch_id": epoch_id,
        "failure_count": null,
        "last_applied_cursor": last_applied_cursor,
        "sync_params": sync_params,
        "version": version_num
    });

    let outer = json!({
        "app_id": app_id.to_string(),
        "payload": inner_payload.to_string(),
        "request_id": request_id,
        "type": 1
    });

    serde_json::to_vec(&outer).unwrap_or_default()
}

/// Tạo payload `/ls_app_settings` báo trạng thái hoạt động
pub fn build_ls_app_settings(ls_version: &str) -> Vec<u8> {
    let payload = json!({
        "ls_fdid": "",
        "ls_sv": ls_version
    });
    serde_json::to_vec(&payload).unwrap_or_default()
}

/// Phân tích khung `/ls_resp` từ Meta Business Suite để trích xuất tin nhắn mới
pub fn parse_ls_resp(raw: &[u8]) -> Vec<IncomingMessage> {
    parse_ls_resp_with_mode(raw, false)
}

pub fn parse_ls_resp_with_mode(raw: &[u8], include_sync_reply: bool) -> Vec<IncomingMessage> {
    let text_str = match std::str::from_utf8(raw) {
        Ok(s) => s.trim(),
        Err(_) => return Vec::new(),
    };

    // Một số khung có thể có ký tự điều khiển dẫn đầu trước '{'
    let json_start = match text_str.find('{') {
        Some(idx) => &text_str[idx..],
        None => return Vec::new(),
    };

    let outer: OuterLsResp = match serde_json::from_str(json_start) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };

    let is_reply = matches!(outer.request_id, Some(ref v) if !v.is_null());
    if is_reply && !include_sync_reply {
        return Vec::new();
    }

    // Nếu danh sách sp có dữ liệu nhưng không chứa thao tác tin nhắn/hội thoại nào thì bỏ qua
    if !outer.sp.is_empty()
        && !outer.sp.iter().any(|op| {
            matches!(
                op.as_str(),
                "insertMessage"
                    | "deleteThenInsertMessage"
                    | "updateThreadSnippet"
                    | "deleteThenInsertThread"
                    | "upsertMessage"
            )
        })
    {
        return Vec::new();
    }

    let inner_val: Value = match outer.payload {
        Some(Value::String(s)) => match serde_json::from_str(&s) {
            Ok(v) => v,
            Err(_) => return Vec::new(),
        },
        Some(v @ Value::Object(_)) => v,
        _ => return Vec::new(),
    };

    let mut insert_calls: Vec<Vec<Value>> = Vec::new();
    let mut snippet_calls: Vec<Vec<Value>> = Vec::new();

    if let Some(step) = inner_val.get("step") {
        collect_sp_calls(step, &mut insert_calls, &mut snippet_calls);
    } else {
        collect_sp_calls(&inner_val, &mut insert_calls, &mut snippet_calls);
    }

    let fallback_snippet = snippet_calls
        .iter()
        .find_map(|args| extract_first_readable_text(args));

    let mut results = Vec::new();

    for args in insert_calls {
        let message_id = extract_message_id(&args);
        let text = extract_first_readable_text(&args)
            .or_else(|| fallback_snippet.clone())
            .unwrap_or_else(|| "[Tệp đính kèm / Hình ảnh / Nhãn dán]".to_string());

        let i64_values = extract_lightspeed_i64s(&args);
        let timestamp_ms = i64_values
            .iter()
            .copied()
            .find(|&n| (1_600_000_000_000..=2_100_000_000_000).contains(&n));

        let id_candidates: Vec<String> = i64_values
            .iter()
            .copied()
            .filter(|&n| n > 100_000 && !(1_600_000_000_000..=2_100_000_000_000).contains(&n))
            .map(|n| n.to_string())
            .collect();

        let thread_id = id_candidates.first().cloned();
        let sender_id = if id_candidates.len() >= 2 {
            Some(id_candidates[1].clone())
        } else {
            None
        };

        results.push(IncomingMessage {
            message_id,
            text,
            thread_id,
            sender_id,
            timestamp_ms,
            operations: outer.sp.clone(),
        });
    }

    // Nếu không có insertMessage nhưng có updateThreadSnippet / deleteThenInsertThread
    if results.is_empty() && !snippet_calls.is_empty() {
        for args in &snippet_calls {
            if let Some(text) = extract_first_readable_text(args) {
                let i64_values = extract_lightspeed_i64s(args);
                let timestamp_ms = i64_values
                    .iter()
                    .copied()
                    .filter(|&n| (1_600_000_000_000..=2_100_000_000_000).contains(&n))
                    .max();
                let id_candidates: Vec<String> = i64_values
                    .iter()
                    .copied()
                    .filter(|&n| n > 100_000 && !(1_600_000_000_000..=2_100_000_000_000).contains(&n))
                    .map(|n| n.to_string())
                    .collect();
                let thread_id = id_candidates.first().cloned();
                let sender_id = if id_candidates.len() >= 2 {
                    Some(id_candidates[1].clone())
                } else {
                    None
                };

                results.push(IncomingMessage {
                    message_id: None,
                    text,
                    thread_id,
                    sender_id,
                    timestamp_ms,
                    operations: outer.sp.clone(),
                });
            }
        }
    }

    results
}

fn collect_sp_calls(
    node: &Value,
    insert_calls: &mut Vec<Vec<Value>>,
    snippet_calls: &mut Vec<Vec<Value>>,
) {
    if let Value::Array(arr) = node {
        // Mẫu lệnh LightSpeed: [5, "insertMessage", arg0, arg1, ...]
        if arr.len() >= 2 {
            if let Some(op_name) = arr[1].as_str() {
                if matches!(op_name, "insertMessage" | "deleteThenInsertMessage" | "upsertMessage") {
                    insert_calls.push(arr[2..].to_vec());
                    return;
                } else if matches!(op_name, "updateThreadSnippet" | "deleteThenInsertThread") {
                    snippet_calls.push(arr[2..].to_vec());
                    return;
                }
            }
        }
        // Trường hợp tên thao tác ở vị trí 0
        if let Some(op_name) = arr.first().and_then(|v| v.as_str()) {
            if matches!(op_name, "insertMessage" | "deleteThenInsertMessage" | "upsertMessage") {
                insert_calls.push(arr[1..].to_vec());
                return;
            } else if matches!(op_name, "updateThreadSnippet" | "deleteThenInsertThread") {
                snippet_calls.push(arr[1..].to_vec());
                return;
            }
        }
        for item in arr {
            collect_sp_calls(item, insert_calls, snippet_calls);
        }
    } else if let Value::Object(map) = node {
        for v in map.values() {
            collect_sp_calls(v, insert_calls, snippet_calls);
        }
    }
}

fn extract_message_id(args: &[Value]) -> Option<String> {
    for arg in args {
        if let Some(s) = arg.as_str() {
            if s.starts_with("mid.") || s.starts_with("m_") {
                return Some(s.to_string());
            }
        }
    }
    None
}

fn extract_first_readable_text(args: &[Value]) -> Option<String> {
    for arg in args {
        if let Some(s) = arg.as_str() {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.starts_with("mid.")
                || trimmed.starts_with("m_")
                || trimmed.starts_with("http://")
                || trimmed.starts_with("https://")
                || trimmed.chars().all(|c| c.is_ascii_digit())
                || matches!(
                    trimmed,
                    "inbox"
                        | "archived"
                        | "pending"
                        | "other"
                        | "spam"
                        | "folder"
                        | "ONE_TO_ONE"
                        | "GROUP"
                        | "MARKETPLACE"
                )
            {
                continue;
            }
            return Some(trimmed.to_string());
        }
    }
    None
}

/// Giải mã các số nguyên 64-bit biểu diễn dưới dạng mảng [19, "1733550000000"] trong LightSpeed
fn extract_lightspeed_i64s(args: &[Value]) -> Vec<i64> {
    let mut out = Vec::new();
    for arg in args {
        match arg {
            Value::Array(pair) if pair.len() == 2 && pair[0].as_i64() == Some(19) => {
                if let Some(s) = pair[1].as_str() {
                    if let Ok(n) = s.parse::<i64>() {
                        out.push(n);
                    }
                } else if let Some(n) = pair[1].as_i64() {
                    out.push(n);
                }
            }
            Value::Number(num) => {
                if let Some(n) = num.as_i64() {
                    out.push(n);
                }
            }
            _ => {}
        }
    }
    out
}


#[derive(Debug, Clone)]
pub struct LsRespMeta {
    pub is_reply: bool,
    pub db_id: Option<u64>,
    pub seq_id: Option<i64>,
    pub sp: Vec<String>,
    pub is_typing_stop: bool,
}

pub fn inspect_ls_resp(raw: &[u8]) -> Option<LsRespMeta> {
    let text_str = std::str::from_utf8(raw).ok()?.trim();
    let json_start = &text_str[text_str.find('{')?..];
    let outer: OuterLsResp = serde_json::from_str(json_start).ok()?;
    let is_reply = matches!(outer.request_id, Some(ref v) if !v.is_null());
    let is_typing_stop = outer.sp.iter().any(|s| s == "updateTypingIndicator")
        && text_str.contains(",false,");

    let mut db_id = None;
    let mut seq_id = None;
    if let Some(inner_val) = match outer.payload {
        Some(Value::String(s)) => serde_json::from_str::<Value>(&s).ok(),
        Some(v @ Value::Object(_)) => Some(v),
        _ => None,
    } {
        find_sync_v4(&inner_val, &mut db_id, &mut seq_id);
    }

    Some(LsRespMeta {
        is_reply,
        db_id,
        seq_id,
        sp: outer.sp,
        is_typing_stop,
    })
}

fn find_sync_v4(node: &Value, db_out: &mut Option<u64>, seq_out: &mut Option<i64>) {
    if db_out.is_some() {
        return;
    }
    if let Value::Array(arr) = node {
        if arr.len() >= 7 && arr[1].as_str() == Some("executeFirstBlockForSyncTransactionV4") {
            let db_id = extract_lightspeed_i64s(&arr[2..3]).first().copied().unwrap_or(0) as u64;
            let seq_id = extract_lightspeed_i64s(&arr[6..7]).first().copied();
            if db_id > 0 {
                *db_out = Some(db_id);
                *seq_out = seq_id;
                return;
            }
        }
        for item in arr {
            find_sync_v4(item, db_out, seq_out);
        }
    } else if let Value::Object(map) = node {
        for v in map.values() {
            find_sync_v4(v, db_out, seq_out);
        }
    }
}


/// Đếm số hội thoại chưa đọc thực tế từ các lệnh `deleteThenInsertThread` trong snapshot hộp thư.
/// Theo cấu trúc LightSpeed (`LSDeleteThenInsertThread`):
/// - args[0] = LastActivityTimestampMs
/// - args[1] = LastReadWatermarkTimestampMs
/// Hội thoại chưa đọc khi `LastActivityTimestampMs > LastReadWatermarkTimestampMs`.
pub fn count_unread_threads(raw: &[u8]) -> Option<usize> {
    let text_str = std::str::from_utf8(raw).ok()?.trim();
    let json_start = &text_str[text_str.find('{')?..];
    let outer: OuterLsResp = serde_json::from_str(json_start).ok()?;

    if !outer.sp.is_empty() && !outer.sp.iter().any(|op| op == "deleteThenInsertThread") {
        return None;
    }

    let inner_val: Value = match outer.payload {
        Some(Value::String(s)) => serde_json::from_str(&s).ok()?,
        Some(v @ Value::Object(_)) => v,
        _ => return None,
    };

    let mut total_threads = 0usize;
    let mut unread_threads = 0usize;
    collect_unread_from_threads(&inner_val, &mut total_threads, &mut unread_threads);

    if total_threads > 0 {
        Some(unread_threads)
    } else {
        None
    }
}

fn parse_ls_i64(val: &Value) -> Option<i64> {
    match val {
        Value::Array(pair) if pair.len() == 2 && pair[0].as_i64() == Some(19) => {
            pair[1]
                .as_str()
                .and_then(|s| s.parse::<i64>().ok())
                .or_else(|| pair[1].as_i64())
        }
        Value::Number(num) => num.as_i64(),
        _ => None,
    }
}

fn collect_unread_from_threads(node: &Value, total: &mut usize, unread: &mut usize) {
    if let Value::Array(arr) = node {
        if arr.len() >= 4 && arr[1].as_str() == Some("deleteThenInsertThread") {
            let args = &arr[2..];
            // Chỉ tính các hội thoại thuộc inbox (bỏ qua archived/spam nếu có gắn nhãn)
            let is_ignored_folder = args.iter().any(|v| {
                matches!(
                    v.as_str(),
                    Some("archived") | Some("spam") | Some("other")
                )
            });
            if !is_ignored_folder {
                if let (Some(last_activity), Some(last_read)) =
                    (parse_ls_i64(&args[0]), parse_ls_i64(&args[1]))
                {
                    if last_activity > 1_600_000_000_000 {
                        *total += 1;
                        if last_activity > last_read {
                            *unread += 1;
                        }
                    }
                }
            }
            return;
        }
        for item in arr {
            collect_unread_from_threads(item, total, unread);
        }
    } else if let Value::Object(map) = node {
        for v in map.values() {
            collect_unread_from_threads(v, total, unread);
        }
    }
}


#[derive(Debug, Clone)]
pub struct ThreadSummary {
    pub thread_id: String,
    pub last_activity_ms: i64,
    pub last_read_ms: i64,
    pub snippet: String,
    pub thread_name: Option<String>,
    pub is_unread: bool,
}

/// Trích xuất danh sách toàn bộ hội thoại hộp thư từ các lệnh `deleteThenInsertThread`.
/// Dùng chung một nguồn dữ liệu duy nhất cho cả chấm đỏ chưa đọc lẫn chuông & popup,
/// đảm bảo không bao giờ xảy ra tình trạng hiện chấm đỏ mà không kêu chuông/popup.
pub fn extract_threads_snapshot(raw: &[u8]) -> Vec<ThreadSummary> {
    let Ok(text_str) = std::str::from_utf8(raw) else {
        return Vec::new();
    };
    let trimmed = text_str.trim();
    let Some(idx) = trimmed.find('{') else {
        return Vec::new();
    };
    let Ok(outer) = serde_json::from_str::<OuterLsResp>(&trimmed[idx..]) else {
        return Vec::new();
    };

    if !outer.sp.is_empty() && !outer.sp.iter().any(|op| op == "deleteThenInsertThread") {
        return Vec::new();
    }

    let inner_val: Value = match outer.payload {
        Some(Value::String(s)) => match serde_json::from_str(&s) {
            Ok(v) => v,
            Err(_) => return Vec::new(),
        },
        Some(v @ Value::Object(_)) => v,
        _ => return Vec::new(),
    };

    let mut threads = Vec::new();
    collect_thread_summaries(&inner_val, &mut threads);
    threads
}

fn collect_thread_summaries(node: &Value, out: &mut Vec<ThreadSummary>) {
    if let Value::Array(arr) = node {
        if arr.len() >= 10 && arr[1].as_str() == Some("deleteThenInsertThread") {
            let args = &arr[2..];
            let is_ignored_folder = args.iter().any(|v| {
                matches!(
                    v.as_str(),
                    Some("archived") | Some("spam") | Some("other")
                )
            });
            if !is_ignored_folder {
                if let (Some(last_activity), Some(last_read)) =
                    (parse_ls_i64(&args[0]), parse_ls_i64(&args[1]))
                {
                    if last_activity > 1_600_000_000_000 {
                        // index 7 = ThreadKey theo cấu trúc LSDeleteThenInsertThread
                        let thread_key = args
                            .get(7)
                            .and_then(parse_ls_i64)
                            .filter(|&n| n > 100_000)
                            .or_else(|| {
                                args.iter()
                                    .skip(2)
                                    .filter_map(parse_ls_i64)
                                    .find(|&n| {
                                        n > 100_000
                                            && !(1_600_000_000_000..=2_100_000_000_000)
                                                .contains(&n)
                                    })
                            });

                        if let Some(tid) = thread_key {
                            let snippet = args
                                .get(2)
                                .and_then(|v| v.as_str())
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                                .unwrap_or_else(|| "[Tin nhắn / Hình ảnh mới]".to_string());

                            let thread_name = args
                                .get(3)
                                .and_then(|v| v.as_str())
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string);

                            out.push(ThreadSummary {
                                thread_id: tid.to_string(),
                                last_activity_ms: last_activity,
                                last_read_ms: last_read,
                                snippet,
                                thread_name,
                                is_unread: last_activity > last_read,
                            });
                        }
                    }
                }
            }
            return;
        }
        for item in arr {
            collect_thread_summaries(item, out);
        }
    } else if let Value::Object(map) = node {
        for v in map.values() {
            collect_thread_summaries(v, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_observed_rust_test_01_frame() {
        let inner = json!({
            "name": null,
            "step": [
                1,
                [5, "bumpThread", [19, "99887766554433"]],
                [5, "updateThreadSnippet", [19, "99887766554433"], "RUST-TEST-01", [19, "1733550000000"]],
                [5, "insertMessage", "RUST-TEST-01", [19, "99887766554433"], [19, "1733550000000"], "mid.$cAABa12345", [19, "1000555666777"]]
            ]
        });

        let outer = json!({
            "request_id": null,
            "payload": inner.to_string(),
            "sp": [
                "executeFirstBlockForSyncTransactionV4",
                "bumpThread",
                "updateThreadSnippet",
                "insertMessage",
                "setMessageDisplayedContentTypes",
                "executeFinallyBlockForSyncTransaction"
            ],
            "target": 3
        });

        let raw = serde_json::to_vec(&outer).unwrap();
        let msgs = parse_ls_resp(&raw);
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].text, "RUST-TEST-01");
        assert_eq!(msgs[0].message_id.as_deref(), Some("mid.$cAABa12345"));
        assert_eq!(msgs[0].thread_id.as_deref(), Some("99887766554433"));
        assert_eq!(msgs[0].sender_id.as_deref(), Some("1000555666777"));
        assert_eq!(msgs[0].timestamp_ms, Some(1733550000000));
    }
}
