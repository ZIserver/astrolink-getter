//! Pure logic shared by the AstroLink getter v5 component and its native tests.
//!
//! This crate deliberately has no dependency on the plugin ABI, so index parsing,
//! device/target matching and avatar preparation can be tested on the host.

pub mod avatar;
pub mod mirrors;
pub mod model;

use sha2::{Digest, Sha256};

/// Lower-case hexadecimal SHA-256, used for index verification and transfer IDs.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

pub use avatar::{
    AVATAR_CHUNK_BYTES, AVATAR_SIZE, avatar_messages, parse_avatar_control,
    prepare_avatar_jpeg,
};
pub use mirrors::{
    MIRROR_PRESETS, MIRROR_STORAGE_KEY, MirrorEndpoint, MirrorPreset, MirrorSettings,
    normalize_mirror_url, preset_by_id,
};
pub use model::{
    FaceVariant, Index, Item, Model, detect_firmware_model, detect_model, parse_index,
    refine_model,
};
