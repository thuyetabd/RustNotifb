use anyhow::{anyhow, Result};
use flate2::read::ZlibDecoder;
use serde_json::json;
use std::io::Read;

#[derive(Debug, Clone)]
pub enum MqttPacket {
    ConnAck {
        return_code: u8,
    },
    Publish {
        topic: String,
        qos: u8,
        packet_id: Option<u16>,
        payload: Vec<u8>,
    },
    PubAck {
        packet_id: u16,
    },
    SubAck {
        packet_id: u16,
    },
    PingResp,
    Other {
        packet_type: u8,
        raw_len: usize,
    },
}

pub fn encode_remaining_length(mut len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(4);
    loop {
        let mut byte = (len % 128) as u8;
        len /= 128;
        if len > 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if len == 0 {
            break;
        }
    }
    out
}

pub fn decode_remaining_length(buf: &[u8]) -> Result<(usize, usize)> {
    let mut multiplier: usize = 1;
    let mut value: usize = 0;
    let mut index: usize = 0;

    loop {
        if index >= buf.len() {
            return Err(anyhow!("Gói MQTT bị cắt cụt khi đọc remaining length"));
        }
        if index >= 4 {
            return Err(anyhow!("Remaining length MQTT vượt quá 4 byte"));
        }
        let encoded = buf[index];
        value += ((encoded & 0x7F) as usize) * multiplier;
        index += 1;
        if (encoded & 0x80) == 0 {
            break;
        }
        multiplier *= 128;
    }

    Ok((value, index))
}

fn push_mqtt_bytes(buf: &mut Vec<u8>, data: &[u8]) {
    let len = data.len() as u16;
    buf.extend_from_slice(&len.to_be_bytes());
    buf.extend_from_slice(data);
}

/// Tạo payload JSON chuẩn Meta Business Suite cho trường Username trong gói MQTT CONNECT (MQIsdp)
pub fn build_connect_username_zlib(
    user_id: &str,
    page_id: Option<&str>,
    ig_account_id: Option<&str>,
    session_id: u64,
    device_id: &str,
    app_id: u64,
    user_agent: &str,
) -> Result<Vec<u8>> {
    let mut aids_map = serde_json::Map::new();
    if let Some(pid) = page_id {
        aids_map.insert("PAGE".to_string(), json!(pid));
    }
    if let Some(ig) = ig_account_id {
        aids_map.insert("INSTAGRAM_ACCOUNT_V2".to_string(), json!(ig));
    }
    let aids_val = if aids_map.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::Value::Object(aids_map)
    };

    let mut root = serde_json::Map::new();
    root.insert("a".to_string(), json!(user_agent));
    root.insert("asi".to_string(), serde_json::Value::Null);
    root.insert("aid".to_string(), json!(app_id));
    root.insert("aids".to_string(), aids_val);
    root.insert("chat_on".to_string(), json!(false));
    root.insert("cp".to_string(), json!(3));
    root.insert("ct".to_string(), json!("websocket"));
    root.insert("d".to_string(), json!(device_id));
    root.insert("dc".to_string(), json!(""));
    root.insert("ecp".to_string(), json!(10));
    root.insert("fg".to_string(), json!(false));
    root.insert("gas".to_string(), serde_json::Value::Null);
    root.insert("mqtt_sid".to_string(), json!(""));
    root.insert("no_auto_fg".to_string(), json!(true));
    if let Some(pid) = page_id {
        root.insert("p".to_string(), json!(pid));
    }
    root.insert("pack".to_string(), json!([]));
    root.insert("php_override".to_string(), json!(""));
    root.insert("pm".to_string(), json!([]));
    root.insert("s".to_string(), json!(session_id));
    root.insert("st".to_string(), json!([]));
    root.insert("u".to_string(), json!(user_id));

    let raw_json = serde_json::to_vec(&serde_json::Value::Object(root))?;
    Ok(raw_json)
}

/// Gói MQTT 3.1 (MQIsdp) CONNECT
pub fn build_connect_packet(
    client_id: &str,
    username_bytes: &[u8],
    keep_alive_secs: u16,
) -> Vec<u8> {
    let mut body = Vec::new();
    // Protocol Name: "MQIsdp"
    push_mqtt_bytes(&mut body, b"MQIsdp");
    // Protocol Version: 3
    body.push(0x03);
    // Connect Flags: Username (0x80) | CleanSession (0x02) = 0x82
    body.push(0x82);
    // Keep Alive
    body.extend_from_slice(&keep_alive_secs.to_be_bytes());
    // Client ID
    push_mqtt_bytes(&mut body, client_id.as_bytes());
    // Username (zlib-compressed LightSpeed JSON)
    push_mqtt_bytes(&mut body, username_bytes);

    let mut packet = Vec::with_capacity(1 + 4 + body.len());
    packet.push(0x10); // CONNECT
    packet.extend_from_slice(&encode_remaining_length(body.len()));
    packet.extend_from_slice(&body);
    packet
}

pub fn build_subscribe_packet(packet_id: u16, topics: &[(&str, u8)]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&packet_id.to_be_bytes());
    for (topic, qos) in topics {
        push_mqtt_bytes(&mut body, topic.as_bytes());
        body.push(*qos);
    }

    let mut packet = Vec::with_capacity(1 + 4 + body.len());
    packet.push(0x82); // SUBSCRIBE (flags = 0010)
    packet.extend_from_slice(&encode_remaining_length(body.len()));
    packet.extend_from_slice(&body);
    packet
}

pub fn build_publish_packet(
    topic: &str,
    payload: &[u8],
    qos: u8,
    packet_id: Option<u16>,
) -> Vec<u8> {
    let mut body = Vec::new();
    push_mqtt_bytes(&mut body, topic.as_bytes());
    if qos > 0 {
        let pid = packet_id.unwrap_or(1);
        body.extend_from_slice(&pid.to_be_bytes());
    }
    body.extend_from_slice(payload);

    let mut packet = Vec::with_capacity(1 + 4 + body.len());
    let header = 0x30 | ((qos & 0x03) << 1);
    packet.push(header);
    packet.extend_from_slice(&encode_remaining_length(body.len()));
    packet.extend_from_slice(&body);
    packet
}

/// Khung 4 byte PUBACK gửi trả ngay sau mỗi khung PUBLISH QoS 1
pub fn build_puback_packet(packet_id: u16) -> [u8; 4] {
    [0x40, 0x02, (packet_id >> 8) as u8, (packet_id & 0xFF) as u8]
}

/// Khung 2 byte PINGREQ giữ kết nối WebSocket
pub fn build_pingreq_packet() -> [u8; 2] {
    [0xC0, 0x00]
}

/// Phân tách gói MQTT nhận được từ WebSocket binary frame
pub fn parse_packet(data: &[u8]) -> Result<MqttPacket> {
    if data.is_empty() {
        return Err(anyhow!("Khung MQTT rỗng"));
    }

    let first_byte = data[0];
    let packet_type = first_byte >> 4;
    let (rem_len, len_bytes) = decode_remaining_length(&data[1..])?;
    let body_start = 1 + len_bytes;
    let body_end = (body_start + rem_len).min(data.len());
    let body = &data[body_start..body_end];

    match packet_type {
        2 => {
            // CONNACK
            let return_code = if body.len() >= 2 { body[1] } else { 255 };
            Ok(MqttPacket::ConnAck { return_code })
        }
        3 => {
            // PUBLISH (ví dụ 33 CC 14 ... -> type 3, QoS 1, len 2636)
            let qos = (first_byte >> 1) & 0x03;
            if body.len() < 2 {
                return Err(anyhow!("Gói PUBLISH thiếu độ dài topic"));
            }
            let topic_len = u16::from_be_bytes([body[0], body[1]]) as usize;
            let topic_end = 2 + topic_len;
            if body.len() < topic_end {
                return Err(anyhow!("Gói PUBLISH bị cắt cụt ở phần topic"));
            }
            let topic = String::from_utf8_lossy(&body[2..topic_end]).to_string();

            let (packet_id, payload_start) = if qos > 0 {
                if body.len() < topic_end + 2 {
                    return Err(anyhow!("Gói PUBLISH QoS {} thiếu packet_id", qos));
                }
                let pid = u16::from_be_bytes([body[topic_end], body[topic_end + 1]]);
                (Some(pid), topic_end + 2)
            } else {
                (None, topic_end)
            };

            let raw_payload = &body[payload_start..];
            let payload = maybe_decompress_zlib(raw_payload);

            Ok(MqttPacket::Publish {
                topic,
                qos,
                packet_id,
                payload,
            })
        }
        4 => {
            // PUBACK
            let packet_id = if body.len() >= 2 {
                u16::from_be_bytes([body[0], body[1]])
            } else {
                0
            };
            Ok(MqttPacket::PubAck { packet_id })
        }
        9 => {
            // SUBACK
            let packet_id = if body.len() >= 2 {
                u16::from_be_bytes([body[0], body[1]])
            } else {
                0
            };
            Ok(MqttPacket::SubAck { packet_id })
        }
        13 => Ok(MqttPacket::PingResp),
        _ => Ok(MqttPacket::Other {
            packet_type,
            raw_len: data.len(),
        }),
    }
}

fn maybe_decompress_zlib(data: &[u8]) -> Vec<u8> {
    if data.len() >= 2 && data[0] == 0x78 && matches!(data[1], 0x01 | 0x5E | 0x9C | 0xDA) {
        let mut decoder = ZlibDecoder::new(data);
        let mut out = Vec::new();
        if decoder.read_to_end(&mut out).is_ok() && !out.is_empty() {
            return out;
        }
    }
    data.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_observed_33_cc_14_header() {
        // 33 CC 14 tương ứng PUBLISH QoS 1, remaining length = 2636 bytes (~2.6 kB)
        let (rem_len, used) = decode_remaining_length(&[0xCC, 0x14]).unwrap();
        assert_eq!(rem_len, 2636);
        assert_eq!(used, 2);
    }

    #[test]
    fn roundtrip_publish_and_puback() {
        let payload = br#"{"request_id":null,"sp":["insertMessage"],"payload":"{}"}"#;
        let pkt = build_publish_packet("/ls_resp", payload, 1, Some(42));
        match parse_packet(&pkt).unwrap() {
            MqttPacket::Publish {
                topic,
                qos,
                packet_id,
                payload: parsed,
            } => {
                assert_eq!(topic, "/ls_resp");
                assert_eq!(qos, 1);
                assert_eq!(packet_id, Some(42));
                assert_eq!(parsed, payload);
            }
            other => panic!("Expected Publish, got {:?}", other),
        }

        let ack = build_puback_packet(42);
        assert_eq!(ack, [0x40, 0x02, 0x00, 0x2A]);
    }
}
