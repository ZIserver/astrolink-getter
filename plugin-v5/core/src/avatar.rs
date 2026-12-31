//! Avatar preparation and the RingChat `ringchat.avatar` interconnect protocol.
//!
//! The plugin re-encodes every chosen picture to a small 64×64 JPEG so the avatar
//! can travel over the AstroLink relay in chunks. RingChat owns the receiving side
//! of this protocol; keep these field names and ordering intact.

use std::io::Cursor;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};

use crate::sha256_hex;

pub const AVATAR_PROTOCOL: &str = "ringchat.avatar";
pub const AVATAR_CHUNK_BYTES: usize = 2048;
pub const AVATAR_SIZE: u32 = 64;

/// Resize/crop an arbitrary PNG or JPEG to 64×64 and encode it as JPEG.
///
/// Quality steps mirror the v4 plugin: prefer 82, then 72, then 60. Only quality 60
/// is accepted above 1800 bytes, which keeps relay-synced avatars small even for
/// detailed photos.
pub fn prepare_avatar_jpeg(input: &[u8]) -> Result<Vec<u8>, String> {
    if input.is_empty() {
        return Err("图片内容为空".to_string());
    }
    if input.len() > 24 * 1024 * 1024 {
        return Err("图片过大，请选择 24 MB 以内的图片".to_string());
    }
    let source = image::load_from_memory(input)
        .map_err(|_| "无法读取图片，仅支持 PNG 或 JPEG".to_string())?;
    let resized = source
        .resize_to_fill(
            AVATAR_SIZE,
            AVATAR_SIZE,
            image::imageops::FilterType::Lanczos3,
        )
        .to_rgb8();
    let image = image::DynamicImage::ImageRgb8(resized);
    for quality in [82u8, 72, 60] {
        let mut output = Cursor::new(Vec::new());
        let mut encoder =
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, quality);
        encoder
            .encode_image(&image)
            .map_err(|error| format!("头像编码失败：{error}"))?;
        let bytes = output.into_inner();
        if bytes.len() <= 1800 || quality == 60 {
            return Ok(bytes);
        }
    }
    Err("头像编码失败".to_string())
}

/// Build the ordered interconnect messages for an encoded avatar.
pub fn avatar_messages(image_bytes: &[u8]) -> Result<Vec<String>, String> {
    if image_bytes.is_empty() {
        return Err("头像内容为空".to_string());
    }
    let digest = sha256_hex(image_bytes);
    let transfer_id: String = digest.chars().take(16).collect();
    let chunks = image_bytes.chunks(AVATAR_CHUNK_BYTES).count();
    let mut messages = Vec::with_capacity(chunks + 2);
    messages.push(
        json!({
            "t": AVATAR_PROTOCOL,
            "v": 1,
            "type": "header",
            "id": transfer_id,
            "name": "avatar.jpg",
            "size": image_bytes.len(),
            "chunkSize": AVATAR_CHUNK_BYTES,
            "chunks": chunks,
            "sha256": digest,
        })
        .to_string(),
    );
    for (index, chunk) in image_bytes.chunks(AVATAR_CHUNK_BYTES).enumerate() {
        messages.push(
            json!({
                "t": AVATAR_PROTOCOL,
                "v": 1,
                "type": "data",
                "id": transfer_id,
                "index": index,
                "data": BASE64.encode(chunk),
            })
            .to_string(),
        );
    }
    messages.push(
        json!({
            "t": AVATAR_PROTOCOL,
            "v": 1,
            "type": "end",
            "id": transfer_id,
            "chunks": chunks,
            "sha256": digest,
        })
        .to_string(),
    );
    Ok(messages)
}

fn parse_control_value(value: &Value) -> Option<(String, i64, String)> {
    if value.get("t").and_then(Value::as_str) != Some(AVATAR_PROTOCOL)
        || value.get("v").and_then(Value::as_u64) != Some(1)
    {
        return None;
    }
    let kind = value.get("type").and_then(Value::as_str)?.to_string();
    let n = value.get("n").and_then(Value::as_i64).unwrap_or(-1);
    let id = value
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Some((kind, n, id))
}

/// Parse a `ringchat.avatar` control message (`ready`, `ack`, `cancel`).
///
/// The v4/v5 component event delivered the quick-app payload directly. Newer v5
/// script-style envelopes wrap the same payload in `payloadText`; accept both so
/// the plugin keeps working across host builds.
pub fn parse_avatar_control(payload: &str) -> Option<(String, i64, String)> {
    // The host limits quick-app messages well below this. A larger accidental
    // payload is not a control message and should not be parsed.
    if payload.len() > 4096 {
        return None;
    }
    let value: Value = serde_json::from_str(payload).ok()?;
    if value.get("t").is_some() {
        return parse_control_value(&value);
    }
    let text = value.get("payloadText").and_then(Value::as_str)?;
    let inner: Value = serde_json::from_str(text).ok()?;
    parse_control_value(&inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, Rgb, RgbImage};

    fn png_icon(width: u32, height: u32, colour: [u8; 3]) -> Vec<u8> {
        let image = DynamicImage::ImageRgb8(RgbImage::from_pixel(width, height, Rgb(colour)));
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn avatar_is_resized_cropped_and_small() {
        let png = png_icon(96, 96, [240, 90, 70]);
        let jpeg = prepare_avatar_jpeg(&png).expect("icon converts");
        assert!(jpeg.len() <= 1800, "avatar is {} bytes", jpeg.len());
        let decoded = image::load_from_memory(&jpeg).unwrap();
        assert_eq!(decoded.width(), 64);
        assert_eq!(decoded.height(), 64);
    }

    #[test]
    fn avatar_rejects_empty_and_non_image_data() {
        assert!(prepare_avatar_jpeg(&[]).unwrap_err().contains("为空"));
        assert!(prepare_avatar_jpeg(b"not an image").unwrap_err().contains("无法读取"));
    }

    #[test]
    fn avatar_protocol_has_header_data_and_end() {
        let jpeg = prepare_avatar_jpeg(&png_icon(80, 80, [10, 120, 220])).unwrap();
        let messages: Vec<Value> = avatar_messages(&jpeg)
            .unwrap()
            .iter()
            .map(|text| serde_json::from_str(text).unwrap())
            .collect();
        let chunks = jpeg.chunks(AVATAR_CHUNK_BYTES).count();
        assert_eq!(messages.len(), chunks + 2);
        assert_eq!(messages[0]["type"], "header");
        assert_eq!(messages[0]["t"], AVATAR_PROTOCOL);
        assert_eq!(messages[0]["v"], 1);
        assert_eq!(messages[0]["size"], jpeg.len());
        assert_eq!(messages[0]["chunks"], chunks);
        assert_eq!(messages[0]["chunkSize"], AVATAR_CHUNK_BYTES);
        let id = messages[0]["id"].as_str().unwrap();
        assert_eq!(id.len(), 16);
        let mut rebuilt = Vec::new();
        for (index, message) in messages[1..chunks + 1].iter().enumerate() {
            assert_eq!(message["type"], "data");
            assert_eq!(message["index"], index);
            assert_eq!(message["id"], id);
            let chunk = BASE64
                .decode(message["data"].as_str().unwrap())
                .unwrap();
            rebuilt.extend_from_slice(&chunk);
        }
        assert_eq!(rebuilt, jpeg);
        let end = messages.last().unwrap();
        assert_eq!(end["type"], "end");
        assert_eq!(end["id"], id);
        assert_eq!(end["chunks"], chunks);
        assert_eq!(end["sha256"], messages[0]["sha256"]);
        assert_eq!(end["sha256"].as_str().unwrap().len(), 64);
    }

    #[test]
    fn control_parser_accepts_direct_and_wrapped_payloads() {
        let direct = r#"{"t":"ringchat.avatar","v":1,"type":"ack","n":3,"id":"abc"}"#;
        assert_eq!(
            parse_avatar_control(direct),
            Some(("ack".to_string(), 3, "abc".to_string()))
        );
        let wrapped = json!({
            "addr": "AA:BB",
            "pkgName": "top.zhsdev.ringchat",
            "payloadText": direct,
            "payloadHex": "",
        })
        .to_string();
        assert_eq!(
            parse_avatar_control(&wrapped),
            Some(("ack".to_string(), 3, "abc".to_string()))
        );
        assert_eq!(parse_avatar_control("not json"), None);
        assert_eq!(parse_avatar_control(r#"{"t":"other","v":1,"type":"ack"}"#), None);
        assert_eq!(parse_avatar_control(r#"{"t":"ringchat.avatar","v":2,"type":"ack"}"#), None);
        assert_eq!(parse_avatar_control(&"x".repeat(4097)), None);
    }
}
