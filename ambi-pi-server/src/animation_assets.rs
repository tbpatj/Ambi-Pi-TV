//! PNG animation assets for `Effect::Image`, stored as `<name>.png` in an
//! `animations/` directory next to the config file. Decoded once into an
//! in-memory cache that the render tick reads; the cache is updated on
//! upload/delete. File I/O here never runs under the app state lock.

use crate::device::effects::DecodedImage;
use crate::error::{AppError, AppResult};
use image::Rgb;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub type AssetCache = HashMap<String, Arc<DecodedImage>>;

pub const MAX_ASSET_BYTES: usize = 1024 * 1024;
pub const MAX_ASSET_DIMENSION: u32 = 512;
const MAX_NAME_LEN: usize = 64;

/// Shipped with the old server; written on first run only.
const SEEDS: [(&str, &[u8]); 2] = [
    (
        "breathe",
        include_bytes!("../resources/animations/breathe.png"),
    ),
    (
        "pixels",
        include_bytes!("../resources/animations/pixels.png"),
    ),
];

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AssetInfo {
    pub name: String,
    pub width: u32,
    pub height: u32,
}

pub fn assets_dir_for(config_path: &Path) -> PathBuf {
    match config_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join("animations"),
        _ => PathBuf::from("animations"),
    }
}

/// Lowercase, keep `[a-z0-9_-]`, turn anything else into `-`; drops a
/// trailing `.png`. `None` if nothing usable is left.
pub fn sanitize_name(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let raw = raw
        .strip_suffix(".png")
        .or_else(|| raw.strip_suffix(".PNG"))
        .unwrap_or(raw);
    let mut name: String = raw
        .chars()
        .map(|c| c.to_ascii_lowercase())
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    name = name.trim_matches('-').to_string();
    name.truncate(MAX_NAME_LEN);
    (!name.is_empty()).then_some(name)
}

/// Lookup key for an `Effect::Image { asset }` value (tolerates a `.png` suffix).
pub fn lookup_key(asset: &str) -> &str {
    asset.strip_suffix(".png").unwrap_or(asset)
}

pub fn decode_png(bytes: &[u8]) -> AppResult<DecodedImage> {
    if bytes.len() > MAX_ASSET_BYTES {
        return Err(AppError::Invalid(format!(
            "animation is too large ({} bytes, max {MAX_ASSET_BYTES})",
            bytes.len()
        )));
    }
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|err| AppError::Invalid(format!("not a valid PNG: {err}")))?;
    let (width, height) = (img.width(), img.height());
    if width == 0 || height == 0 || width > MAX_ASSET_DIMENSION || height > MAX_ASSET_DIMENSION {
        return Err(AppError::Invalid(format!(
            "animation must be between 1x1 and {MAX_ASSET_DIMENSION}x{MAX_ASSET_DIMENSION} (got {width}x{height})"
        )));
    }
    let rgb = img.to_rgb8();
    Ok(DecodedImage {
        width,
        height,
        pixels: rgb.pixels().map(|p| Rgb(p.0)).collect(),
    })
}

fn asset_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.png"))
}

/// Create the directory (seeding the bundled assets the first time) and
/// decode every `*.png` in it. Unreadable files are skipped with a warning.
pub fn load_dir(dir: &Path) -> AppResult<AssetCache> {
    if !dir.exists() {
        std::fs::create_dir_all(dir)?;
        for (name, bytes) in SEEDS {
            write_atomic(&asset_path(dir, name), bytes)?;
        }
    }
    let mut cache = AssetCache::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("png") {
            continue;
        }
        let Some(name) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(sanitize_name)
        else {
            continue;
        };
        match std::fs::read(&path)
            .map_err(AppError::from)
            .and_then(|bytes| decode_png(&bytes))
        {
            Ok(img) => {
                cache.insert(name, Arc::new(img));
            }
            Err(err) => eprintln!("skipping animation {}: {err}", path.display()),
        }
    }
    Ok(cache)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> AppResult<()> {
    use std::io::Write;
    let tmp = path.with_extension("png.tmp");
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Write `<name>.png` (replacing any existing one).
pub fn write_asset(dir: &Path, name: &str, bytes: &[u8]) -> AppResult<()> {
    std::fs::create_dir_all(dir)?;
    write_atomic(&asset_path(dir, name), bytes)
}

pub fn delete_asset(dir: &Path, name: &str) -> AppResult<()> {
    match std::fs::remove_file(asset_path(dir, name)) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.into()),
    }
}

pub fn list(cache: &AssetCache) -> Vec<AssetInfo> {
    let mut list: Vec<_> = cache
        .iter()
        .map(|(name, img)| AssetInfo {
            name: name.clone(),
            width: img.width,
            height: img.height,
        })
        .collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_sanitized() {
        assert_eq!(sanitize_name("Sunset Glow.png").unwrap(), "sunset-glow");
        assert_eq!(sanitize_name("../etc/passwd").unwrap(), "etc-passwd");
        assert_eq!(sanitize_name("ok_name-1").unwrap(), "ok_name-1");
        assert!(sanitize_name("...").is_none());
        assert!(sanitize_name("").is_none());
    }

    #[test]
    fn bundled_seeds_decode() {
        let breathe = decode_png(SEEDS[0].1).unwrap();
        assert_eq!((breathe.width, breathe.height), (1, 10));
        let pixels = decode_png(SEEDS[1].1).unwrap();
        assert_eq!((pixels.width, pixels.height), (10, 10));
        assert!(decode_png(b"not a png").is_err());
    }

    #[test]
    fn load_dir_seeds_once() {
        let dir = std::env::temp_dir().join(format!(
            "ambi-pi-assets-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let cache = load_dir(&dir).unwrap();
        assert_eq!(
            list(&cache)
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>(),
            ["breathe", "pixels"]
        );
        delete_asset(&dir, "pixels").unwrap();
        // The directory exists now, so deleted seeds stay deleted.
        assert_eq!(load_dir(&dir).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
