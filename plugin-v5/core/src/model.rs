//! Index schema 2 parsing and target matching.
//!
//! The online source is the user-controlled ZIserver/astrolink-getter index. Treat
//! every field as untrusted input: missing fields fall back to an empty value and a
//! malformed root fails with an actionable error.

use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Model {
    #[default]
    Unknown,
    Band9,
    Band9Pro,
    Band10,
    Band10Pro,
    Band11,
    RedmiWatch6,
}

impl Model {
    /// The `models` key used by index.json schema 2.
    pub fn key(self) -> Option<&'static str> {
        match self {
            Model::Band9 => Some("xiaomi-band-9"),
            Model::Band9Pro => Some("xiaomi-band-9-pro"),
            Model::Band10 => Some("xiaomi-band-10"),
            Model::Band10Pro => Some("xiaomi-band-10-pro"),
            Model::Band11 => Some("xiaomi-band-11"),
            Model::RedmiWatch6 => Some("redmi-watch-6"),
            Model::Unknown => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Model::Band9 => "小米手环 9 / NFC",
            Model::Band9Pro => "小米手环 9 Pro",
            Model::Band10 => "小米手环 10",
            Model::Band10Pro => "小米手环 10 Pro",
            Model::Band11 => "小米手环 11",
            Model::RedmiWatch6 => "REDMI Watch 6",
            Model::Unknown => "未知机型",
        }
    }
}

/// Best-effort model detection from a device display name. The Vela DeviceInfo
/// request later refines this with the real model string.
pub fn detect_model(name: &str) -> Model {
    let compact: String = name
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '_')
        .collect::<String>()
        .to_lowercase();
    if compact.contains("redmiwatch")
        || compact.contains("p65")
        || compact.contains("m2523")
    {
        Model::RedmiWatch6
    } else if compact.contains("9pro") || compact.contains("n67") {
        Model::Band9Pro
    } else if compact.contains("10pro") || compact.contains("p67") {
        Model::Band10Pro
    } else if compact.contains("11") || compact.contains("q66") {
        Model::Band11
    } else if compact.contains("10") || compact.contains("o66") {
        Model::Band10
    } else if compact.contains("band9")
        || compact.contains("手环9")
        || compact.contains("9nfc")
        || compact.contains("n66")
    {
        Model::Band9
    } else {
        Model::Unknown
    }
}

/// Firmware-only fallback for devices whose DeviceInfo model string is a
/// hardware SKU (for example `M2523W1` on REDMI Watch 6) rather than a
/// human-readable model name. Only versions with a known model mapping belong
/// here; a version string alone must never upgrade an unrelated device.
pub fn detect_firmware_model(firmware: &str) -> Model {
    let firmware = firmware.trim().trim_start_matches('v');
    match firmware {
        "3.1.32" | "3.1.35" => Model::Band9,
        "3.1.190" => Model::Band9Pro,
        "3.1.28" | "3.1.33" => Model::Band10,
        "3.101.036" | "3.101.043" | "4.103.053" | "4.103.060" => Model::Band10Pro,
        "4.100.139" | "4.100.155" | "4.100.179" | "4.100.188" | "4.100.211" | "4.100.230" => {
            Model::Band11
        }
        _ if firmware.starts_with("3.100.") => Model::RedmiWatch6,
        _ => Model::Unknown,
    }
}

/// Use a stronger identity string when it identifies a model; otherwise keep the
/// previously detected value (for example the display name was more specific).
pub fn refine_model(current: Model, raw: &str) -> Model {
    let detected = detect_model(raw);
    if detected != Model::Unknown {
        detected
    } else {
        current
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceVariant {
    pub firmware: String,
    pub target: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub name: String,
    /// `canopus` means a `.canopus` module package; `watchface` is the
    /// Canopus installer/activation watchface.
    pub kind: String,
    pub description: String,
    pub version: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
    pub faces: Vec<FaceVariant>,
    pub models: Vec<String>,
    pub targets: Vec<String>,
}

impl Item {
    pub fn matches(&self, model: Model) -> bool {
        self.models.is_empty()
            || model
                .key()
                .is_some_and(|key| self.models.iter().any(|candidate| candidate == key))
    }

    /// Whether this item advertises the connected device + firmware target.
    ///
    /// `None` means there is not enough information yet (no firmware, or an older
    /// index item without `targets`). `Some(false)` is a definite mismatch. The
    /// caller can keep the old model-only fallback for items with no targets.
    pub fn target_supported(&self, model: Model, firmware: &str) -> Option<bool> {
        let firmware = firmware.trim().trim_start_matches('v');
        if firmware.is_empty() {
            return None;
        }
        // The current index (0.1.28) added the newest firmware only to
        // `faces[].target`, leaving the top-level `targets` array one entry
        // behind for Band 10 Pro and Band 11. Accept the union of both so v5's
        // direct-install pre-check agrees with v4's per-face selection.
        let has_targets = !self.targets.is_empty()
            || self.faces.iter().any(|face| !face.target.is_empty());
        if !has_targets {
            return None;
        }
        let Some(key) = model.key() else {
            return Some(false);
        };
        let prefix = format!("{key}-");
        let top_level_matches = self.targets.iter().any(|target| {
            target
                .strip_prefix(&prefix)
                .is_some_and(|candidate| candidate == firmware)
        });
        let face_matches = self.faces.iter().any(|face| {
            face.target
                .strip_prefix(&prefix)
                .is_some_and(|candidate| candidate == firmware)
        });
        Some(top_level_matches || face_matches)
    }

    /// True when this is the install-watchface that boots the Canopus manager.
    pub fn is_manager(&self) -> bool {
        self.id == "canopus_manager"
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    pub name: String,
    pub updated_at: String,
    pub items: Vec<Item>,
}

fn text(item: &Value, key: &str) -> String {
    item.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn strings(item: &Value, key: &str) -> Vec<String> {
    item.get(key)
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

/// Parse index.json schema 2 into items. Unknown fields are ignored; malformed
/// fields are treated as absent so one bad optional field cannot break the list.
pub fn parse_index(bytes: &[u8]) -> Result<Index, String> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|error| format!("index.json 解析失败：{error}"))?;
    let array = value
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| "index.json 缺少 items".to_string())?;
    let mut items = Vec::with_capacity(array.len());
    for item in array {
        let faces = item
            .get("faces")
            .and_then(Value::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(|face| {
                        let firmware = face.get("firmware")?.as_str()?.to_string();
                        let file = face.get("file")?.as_str()?.to_string();
                        if firmware.is_empty() || file.is_empty() {
                            return None;
                        }
                        Some(FaceVariant {
                            firmware,
                            target: face
                                .get("target")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            file,
                            size: face.get("size").and_then(Value::as_u64).unwrap_or(0),
                            sha256: face
                                .get("sha256")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_ascii_lowercase(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        items.push(Item {
            id: text(item, "id"),
            name: text(item, "name"),
            kind: text(item, "type"),
            description: text(item, "description"),
            version: text(item, "version"),
            file: text(item, "file"),
            size: item.get("size").and_then(Value::as_u64).unwrap_or(0),
            sha256: text(item, "sha256").to_ascii_lowercase(),
            faces,
            models: strings(item, "models"),
            targets: strings(item, "targets"),
        });
    }
    Ok(Index {
        name: text(&value, "name"),
        updated_at: text(&value, "updatedAt"),
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../tests/fixtures/index.json");

    #[test]
    fn detects_models_without_swallowing_other_numbers() {
        assert_eq!(detect_model("Xiaomi Smart Band 9"), Model::Band9);
        assert_eq!(detect_model("小米手环9 NFC"), Model::Band9);
        assert_eq!(detect_model("Xiaomi Smart Band 9 Pro"), Model::Band9Pro);
        assert_eq!(detect_model("Xiaomi Smart Band 10"), Model::Band10);
        assert_eq!(detect_model("Xiaomi Smart Band 10 Pro"), Model::Band10Pro);
        assert_eq!(detect_model("Xiaomi Smart Band 11"), Model::Band11);
        assert_eq!(detect_model("REDMI Watch 6"), Model::RedmiWatch6);
        assert_eq!(detect_model("Redmi Watch6"), Model::RedmiWatch6);
        assert_eq!(detect_model("M2523W1"), Model::RedmiWatch6);
        assert_eq!(detect_model("M2523W2"), Model::RedmiWatch6);
        assert_eq!(detect_model("n66"), Model::Band9);
        assert_eq!(detect_model("p65"), Model::RedmiWatch6);
        assert_eq!(detect_model("something else"), Model::Unknown);
    }

    #[test]
    fn stronger_identity_can_refine_but_not_downgrade() {
        assert_eq!(refine_model(Model::Unknown, "n66"), Model::Band9);
        assert_eq!(refine_model(Model::Band9, "n66"), Model::Band9);
        assert_eq!(refine_model(Model::Band9, "unknown raw model"), Model::Band9);
        assert_eq!(refine_model(Model::Unknown, "p65"), Model::RedmiWatch6);
        assert_eq!(detect_firmware_model("3.100.031"), Model::RedmiWatch6);
        assert_eq!(detect_firmware_model("v3.100.031"), Model::RedmiWatch6);
        assert_eq!(detect_firmware_model("3.100.043"), Model::RedmiWatch6);
        assert_eq!(detect_firmware_model("3.100.099"), Model::RedmiWatch6);
        assert_eq!(detect_firmware_model("9.9.9"), Model::Unknown);
        assert_eq!(detect_firmware_model("3.1.35"), Model::Band9);
        assert_eq!(detect_firmware_model("v3.1.32"), Model::Band9);
        assert_eq!(detect_firmware_model("3.1.190"), Model::Band9Pro);
        assert_eq!(detect_firmware_model("3.1.33"), Model::Band10);
        assert_eq!(detect_firmware_model("4.103.060"), Model::Band10Pro);
        assert_eq!(detect_firmware_model("4.100.230"), Model::Band11);
    }

    #[test]
    fn parses_live_schema_fixture() {
        let index = parse_index(FIXTURE.as_bytes()).expect("fixture parses");
        assert_eq!(index.items.len(), 6);
        assert!(index.updated_at.contains("2026-12-29"));
        let manager = index
            .items
            .iter()
            .find(|item| item.is_manager())
            .expect("manager item");
        assert_eq!(manager.kind, "watchface");
        assert_eq!(manager.version, "0.3.15");
        assert_eq!(manager.targets, vec!["xiaomi-band-9-3.1.35"]);
        let band9 = index
            .items
            .iter()
            .find(|item| item.id == "astrolink_xiaomi_band_9")
            .expect("band 9 item");
        assert_eq!(band9.kind, "canopus");
        assert!(band9.file.ends_with(".canopus"));
        assert_eq!(band9.version, "0.1.28");
        assert_eq!(band9.sha256.len(), 64);
        assert_eq!(band9.size, 294_912);
        assert!(band9.faces.len() == 2);

        let band10_pro = index
            .items
            .iter()
            .find(|item| item.id == "astrolink_xiaomi_band_10_pro")
            .expect("band 10 pro item");
        assert_eq!(band10_pro.version, "0.1.28");
        assert_eq!(band10_pro.faces.len(), 4);
        assert_eq!(
            band10_pro.target_supported(Model::Band10Pro, "4.103.060"),
            Some(true)
        );

        let band11 = index
            .items
            .iter()
            .find(|item| item.id == "astrolink_xiaomi_band_11")
            .expect("band 11 item");
        assert_eq!(band11.version, "0.1.28");
        assert_eq!(band11.size, 688_640);
        assert_eq!(band11.faces.len(), 5);
        assert_eq!(
            band11.target_supported(Model::Band11, "4.100.230"),
            Some(true)
        );
    }

    #[test]
    fn matches_models_and_exact_targets() {
        let index = parse_index(FIXTURE.as_bytes()).unwrap();
        let band9 = index
            .items
            .iter()
            .find(|item| item.id == "astrolink_xiaomi_band_9")
            .unwrap();
        assert!(band9.matches(Model::Band9));
        assert!(!band9.matches(Model::Band9Pro));
        assert_eq!(band9.target_supported(Model::Band9, "3.1.35"), Some(true));
        assert_eq!(band9.target_supported(Model::Band9, "v3.1.35"), Some(true));
        assert_eq!(band9.target_supported(Model::Band9, "3.1.32"), Some(true));
        assert_eq!(band9.target_supported(Model::Band9, "3.1.36"), Some(false));
        assert_eq!(band9.target_supported(Model::Band9, ""), None);
        assert_eq!(band9.target_supported(Model::Band10, "3.1.35"), Some(false));
        let manager = index
            .items
            .iter()
            .find(|item| item.is_manager())
            .unwrap();
        assert_eq!(
            manager.target_supported(Model::Band9, "3.1.35"),
            Some(true)
        );
        assert_eq!(
            manager.target_supported(Model::Band9, "3.1.32"),
            Some(false)
        );
    }

    #[test]
    fn rejects_missing_items_and_tolerates_bad_optional_fields() {
        assert!(parse_index(br#"{}"#).unwrap_err().contains("items"));
        assert!(parse_index(b"not json").unwrap_err().contains("解析失败"));
        let index = parse_index(
            br#"{"items":[{"id":"x","models":["xiaomi-band-9",4],"size":"bad","sha256":42}]}"#,
        )
        .unwrap();
        assert_eq!(index.items[0].models, vec!["xiaomi-band-9"]);
        assert_eq!(index.items[0].size, 0);
        assert_eq!(index.items[0].sha256, "");
        assert!(index.items[0].targets.is_empty());
        assert_eq!(
            index.items[0].target_supported(Model::Band9, "3.1.35"),
            None
        );
    }
}
