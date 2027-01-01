//! Built-in download mirrors, URL validation, and persisted mirror settings.

use serde_json::{Value, json};

pub const MIRROR_STORAGE_KEY: &str = "mirror_settings_v1";
pub const MAX_CUSTOM_URL_LEN: usize = 512;
pub const RAW_REPO_URL: &str =
    "https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MirrorPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub note: &'static str,
    pub url: &'static str,
}

pub const MIRROR_PRESETS: [MirrorPreset; 9] = [
    MirrorPreset {
        id: "github-pages",
        label: "GitHub Pages",
        note: "默认源",
        url: "https://ziserver.github.io/astrolink-getter/",
    },
    MirrorPreset {
        id: "gh-proxy-org",
        label: "GH-Proxy.org",
        note: "AstroBox 同款",
        url: "https://gh-proxy.org/https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/",
    },
    MirrorPreset {
        id: "gh-proxy-com",
        label: "GH-Proxy.com",
        note: "AstroBox 同款",
        url: "https://gh-proxy.com/https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/",
    },
    MirrorPreset {
        id: "gh-proxy-cdn",
        label: "GH-Proxy CDN",
        note: "高速节点",
        url: "https://cdn.gh-proxy.org/https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/",
    },
    MirrorPreset {
        id: "jsdelivr-quantil",
        label: "jsDelivr Quantil",
        note: "国内 CDN",
        url: "https://quantil.jsdelivr.net/gh/ZIserver/astrolink-getter@main/",
    },
    MirrorPreset {
        id: "jsdelivr-fastly",
        label: "jsDelivr Fastly",
        note: "CDN 加速",
        url: "https://fastly.jsdelivr.net/gh/ZIserver/astrolink-getter@main/",
    },
    MirrorPreset {
        id: "jsdelivr-gcore",
        label: "jsDelivr GCore",
        note: "CDN 备用",
        url: "https://gcore.jsdelivr.net/gh/ZIserver/astrolink-getter@main/",
    },
    MirrorPreset {
        id: "ghproxy",
        label: "GHProxy.net",
        note: "GitHub 代理",
        url: "https://ghproxy.net/https://raw.githubusercontent.com/ZIserver/astrolink-getter/main/",
    },
    MirrorPreset {
        id: "github-raw",
        label: "GitHub Raw",
        note: "直连仓库",
        url: RAW_REPO_URL,
    },
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MirrorEndpoint {
    pub id: String,
    pub label: String,
    pub url: String,
}

impl MirrorEndpoint {
    fn from_preset(preset: MirrorPreset) -> Self {
        Self {
            id: preset.id.to_string(),
            label: preset.label.to_string(),
            url: preset.url.to_string(),
        }
    }

    fn custom(url: String) -> Self {
        Self {
            id: "custom".to_string(),
            label: "自定义镜像源".to_string(),
            url,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MirrorSettings {
    /// `"auto"`, one of `MIRROR_PRESETS[].id`, or `"custom"`.
    pub selected: String,
    /// Normalized trailing-slash base URL when configured.
    pub custom_url: String,
    /// When a specific mirror is selected, fall back to built-in mirrors on failure.
    pub fallback: bool,
}

impl Default for MirrorSettings {
    fn default() -> Self {
        Self {
            selected: "auto".to_string(),
            custom_url: String::new(),
            fallback: true,
        }
    }
}

/// Validate and normalize a custom mirror address.
///
/// If only a proxy root is given (for example `https://gh-proxy.org` or
/// `hk.gh-proxy.org/`), automatically append the repository's raw GitHub URL.
/// Full URLs with a non-root path are preserved as-is (with a trailing slash).
pub fn normalize_mirror_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("请输入自定义镜像源地址".to_string());
    }
    if trimmed.len() > MAX_CUSTOM_URL_LEN {
        return Err("镜像源地址过长".to_string());
    }
    if trimmed
        .chars()
        .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("镜像源地址不能包含空格或控制字符".to_string());
    }
    if trimmed.contains(['?', '#']) {
        return Err("镜像源地址不能包含查询参数或锚点".to_string());
    }
    let (scheme, rest) = if let Some(rest) = trimmed
        .get(..8)
        .filter(|prefix| prefix.eq_ignore_ascii_case("https://"))
        .and_then(|_| trimmed.get(8..))
    {
        ("https://", rest)
    } else if let Some(rest) = trimmed
        .get(..7)
        .filter(|prefix| prefix.eq_ignore_ascii_case("http://"))
        .and_then(|_| trimmed.get(7..))
    {
        ("http://", rest)
    } else if trimmed.contains("://") {
        return Err("镜像源地址必须以 https:// 或 http:// 开头".to_string());
    } else {
        let host_part = trimmed.split('/').next().unwrap_or("");
        let host_only = host_part.split(':').next().unwrap_or("");
        if !host_only.contains('.') && !host_only.eq_ignore_ascii_case("localhost") {
            return Err("镜像源地址必须以 https:// 或 http:// 开头，或填写有效域名".to_string());
        }
        ("https://", trimmed)
    };
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, path),
        None => (rest, ""),
    };
    if authority.is_empty() {
        return Err("镜像源地址缺少域名".to_string());
    }
    if authority.contains('@') {
        return Err("镜像源地址不能包含账号密码".to_string());
    }
    let path_trimmed = path.trim_matches('/');
    if path_trimmed.is_empty() {
        return Ok(format!("{scheme}{authority}/{RAW_REPO_URL}"));
    }
    let mut normalized = format!("{scheme}{authority}/{path}");
    if !normalized.ends_with('/') {
        normalized.push('/');
    }
    Ok(normalized)
}

pub fn preset_by_id(id: &str) -> Option<MirrorPreset> {
    MIRROR_PRESETS.iter().copied().find(|preset| preset.id == id)
}

impl MirrorSettings {
    /// Validate an incoming user update and return normalized settings.
    pub fn from_input(selected: &str, custom_url: &str, fallback: bool) -> Result<Self, String> {
        let selected = selected.trim();
        let custom_trimmed = custom_url.trim();
        let normalized_custom = if custom_trimmed.is_empty() {
            String::new()
        } else {
            normalize_mirror_url(custom_trimmed)?
        };
        if selected == "custom" && normalized_custom.is_empty() {
            return Err("选择自定义镜像源时必须填写地址".to_string());
        }
        if selected != "auto" && selected != "custom" && preset_by_id(selected).is_none() {
            return Err("未知的镜像源选项".to_string());
        }
        Ok(Self {
            selected: selected.to_string(),
            custom_url: normalized_custom,
            fallback,
        })
    }

    /// Parse stored JSON gracefully; malformed or outdated values fall back to default.
    pub fn from_stored(raw: &str) -> Self {
        let Ok(value) = serde_json::from_str::<Value>(raw) else {
            return Self::default();
        };
        let fallback = value
            .get("fallback")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let custom_url = value
            .get("customUrl")
            .and_then(Value::as_str)
            .and_then(|url| normalize_mirror_url(url).ok())
            .unwrap_or_default();
        let selected = value
            .get("selected")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("auto");
        match selected {
            "custom" if !custom_url.is_empty() => Self {
                selected: "custom".to_string(),
                custom_url,
                fallback,
            },
            id if preset_by_id(id).is_some() => Self {
                selected: id.to_string(),
                custom_url,
                fallback,
            },
            _ => Self {
                selected: "auto".to_string(),
                custom_url,
                fallback,
            },
        }
    }

    pub fn to_json(&self) -> String {
        json!({
            "selected": self.selected,
            "customUrl": self.custom_url,
            "fallback": self.fallback,
        })
        .to_string()
    }

    /// Build the ordered list of mirrors to try for fetches and downloads.
    pub fn ordered_candidates(&self) -> Vec<MirrorEndpoint> {
        if self.selected == "custom" {
            if let Ok(url) = normalize_mirror_url(&self.custom_url) {
                let mut list = vec![MirrorEndpoint::custom(url)];
                if self.fallback {
                    list.extend(MIRROR_PRESETS.into_iter().map(MirrorEndpoint::from_preset));
                }
                return list;
            }
        } else if let Some(primary) = preset_by_id(&self.selected) {
            let mut list = vec![MirrorEndpoint::from_preset(primary)];
            if self.fallback {
                list.extend(
                    MIRROR_PRESETS
                        .into_iter()
                        .filter(|preset| preset.id != primary.id)
                        .map(MirrorEndpoint::from_preset),
                );
            }
            return list;
        }
        MIRROR_PRESETS
            .into_iter()
            .map(MirrorEndpoint::from_preset)
            .collect()
    }

    /// Build the list of mirrors probed by the "测试全部镜像" action.
    pub fn test_targets(&self) -> Vec<MirrorEndpoint> {
        let mut targets: Vec<MirrorEndpoint> = MIRROR_PRESETS
            .into_iter()
            .map(MirrorEndpoint::from_preset)
            .collect();
        if let Ok(url) = normalize_mirror_url(&self.custom_url) {
            targets.push(MirrorEndpoint::custom(url));
        }
        targets
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_valid_mirror_urls_and_rejects_bad_ones() {
        assert_eq!(
            normalize_mirror_url("https://gh-proxy.org"),
            Ok(format!("https://gh-proxy.org/{RAW_REPO_URL}"))
        );
        assert_eq!(
            normalize_mirror_url("https://gh-proxy.org/"),
            Ok(format!("https://gh-proxy.org/{RAW_REPO_URL}"))
        );
        assert_eq!(
            normalize_mirror_url("hk.gh-proxy.org"),
            Ok(format!("https://hk.gh-proxy.org/{RAW_REPO_URL}"))
        );
        assert_eq!(
            normalize_mirror_url("http://127.0.0.1:8080"),
            Ok(format!("http://127.0.0.1:8080/{RAW_REPO_URL}"))
        );
        assert_eq!(
            normalize_mirror_url(" https://mirror.example.com/astrolink "),
            Ok("https://mirror.example.com/astrolink/".to_string())
        );
        assert_eq!(
            normalize_mirror_url("HTTP://127.0.0.1:8080/mirror/"),
            Ok("http://127.0.0.1:8080/mirror/".to_string())
        );
        assert_eq!(
            normalize_mirror_url("https://gh-proxy.org/https://raw.githubusercontent.com/ZIserver/astrolink-getter/main"),
            Ok(format!("https://gh-proxy.org/{RAW_REPO_URL}"))
        );
        assert!(normalize_mirror_url("").is_err());
        assert!(normalize_mirror_url("bad-url").is_err());
        assert!(normalize_mirror_url("ftp://example.com/").is_err());
        assert!(normalize_mirror_url("https://").is_err());
        assert!(normalize_mirror_url("https://user:pw@example.com/").is_err());
        assert!(normalize_mirror_url("https://example.com/?a=1").is_err());
        assert!(normalize_mirror_url("https://example.com/a b/").is_err());
        assert!(normalize_mirror_url("https://example.com/#frag").is_err());
    }

    #[test]
    fn builds_ordered_candidates_with_and_without_fallback() {
        let count = MIRROR_PRESETS.len();
        let default = MirrorSettings::default();
        assert_eq!(default.ordered_candidates().len(), count);
        assert_eq!(default.ordered_candidates()[0].id, "github-pages");

        let pinned = MirrorSettings::from_input("ghproxy", "", true).unwrap();
        let ordered = pinned.ordered_candidates();
        assert_eq!(ordered.len(), count);
        assert_eq!(ordered[0].id, "ghproxy");
        assert_eq!(ordered[1].id, "github-pages");

        let strict = MirrorSettings::from_input("jsdelivr-gcore", "", false).unwrap();
        let ordered = strict.ordered_candidates();
        assert_eq!(ordered.len(), 1);
        assert_eq!(ordered[0].id, "jsdelivr-gcore");

        let custom = MirrorSettings::from_input(
            "custom",
            "https://cdn.example.com/astrolink",
            true,
        )
        .unwrap();
        let ordered = custom.ordered_candidates();
        assert_eq!(ordered.len(), count + 1);
        assert_eq!(ordered[0].id, "custom");
        assert_eq!(ordered[0].url, "https://cdn.example.com/astrolink/");
        assert_eq!(ordered[1].id, "github-pages");

        let custom_root = MirrorSettings::from_input("custom", "https://edgeone.gh-proxy.com", false)
            .unwrap();
        assert_eq!(
            custom_root.ordered_candidates()[0].url,
            format!("https://edgeone.gh-proxy.com/{RAW_REPO_URL}")
        );

        let custom_strict = MirrorSettings::from_input(
            "custom",
            "https://cdn.example.com/astrolink/",
            false,
        )
        .unwrap();
        assert_eq!(custom_strict.ordered_candidates().len(), 1);
        assert_eq!(custom_strict.test_targets().len(), count + 1);
    }

    #[test]
    fn validates_input_and_recovers_from_bad_stored_json() {
        assert!(MirrorSettings::from_input("custom", "", true).is_err());
        assert!(MirrorSettings::from_input("unknown", "", true).is_err());
        assert!(MirrorSettings::from_input("auto", "bad-url", true).is_err());

        let saved = MirrorSettings::from_input("jsdelivr-fastly", "https://a.example/x", false)
            .unwrap();
        let restored = MirrorSettings::from_stored(&saved.to_json());
        assert_eq!(restored, saved);

        assert_eq!(MirrorSettings::from_stored("not json"), MirrorSettings::default());
        let dropped_custom = MirrorSettings::from_stored(r#"{"selected":"custom","customUrl":""}"#);
        assert_eq!(dropped_custom.selected, "auto");
        assert!(dropped_custom.fallback);
    }
}
