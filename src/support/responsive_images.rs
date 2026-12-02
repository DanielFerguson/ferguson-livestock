use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const GENERATED_DIRECTORY: &str = "resources/images/generated";

#[derive(Clone, Debug, Deserialize)]
pub struct VariantConfig {
    pub source: String,
    pub widths: Vec<u32>,
    pub aspect: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ResponsiveImage {
    pub width: u32,
    pub height: u32,
    pub avif_srcset: String,
    pub webp_srcset: String,
    pub fallback: String,
}

#[derive(Clone, Debug)]
pub struct ResponsiveImages {
    images: BTreeMap<String, ResponsiveImage>,
}

impl ResponsiveImages {
    pub fn load_from_disk(
        variants_path: &Path,
        source_directory: &Path,
        url_resolver: impl Fn(&str) -> String,
    ) -> laravel::Result<Self> {
        let raw = fs::read_to_string(variants_path)?;
        let variants: BTreeMap<String, VariantConfig> = serde_json::from_str(&raw)?;
        let mut images = BTreeMap::new();

        for (name, config) in variants {
            let mut widths = config.widths.clone();
            widths.sort_unstable();
            let largest = *widths
                .last()
                .ok_or_else(|| laravel::Error::msg(format!("Image variant {name} has no widths")))?;

            let (ratio_w, ratio_h) = match config.aspect.as_deref() {
                Some(aspect) => parse_aspect(aspect)?,
                None => webp_dimensions(&source_directory.join(&config.source))?,
            };

            let avif_srcset = widths
                .iter()
                .map(|w| {
                    let url = url_resolver(&format!("{GENERATED_DIRECTORY}/{name}-{w}.avif"));
                    format!("{url} {w}w")
                })
                .collect::<Vec<_>>()
                .join(", ");

            let webp_srcset = widths
                .iter()
                .map(|w| {
                    let url = url_resolver(&format!("{GENERATED_DIRECTORY}/{name}-{w}.webp"));
                    format!("{url} {w}w")
                })
                .collect::<Vec<_>>()
                .join(", ");

            let fallback = url_resolver(&format!("{GENERATED_DIRECTORY}/{name}-{largest}.webp"));
            let height = ((f64::from(largest) * f64::from(ratio_h)) / f64::from(ratio_w)).round() as u32;

            images.insert(
                name,
                ResponsiveImage {
                    width: largest,
                    height,
                    avif_srcset,
                    webp_srcset,
                    fallback,
                },
            );
        }

        Ok(Self { images })
    }

    pub fn from_manifest(base_path: &Path) -> laravel::Result<Self> {
        let variants_path = base_path.join("resources/images/variants.json");
        let source_dir = base_path.join("resources/images");
        let manifest_path = base_path.join("public/build/manifest.json");
        let manifest = load_vite_manifest(&manifest_path);

        Self::load_from_disk(&variants_path, &source_dir, |asset_path| {
            manifest
                .get(asset_path)
                .map(|file| format!("/build/{}", file.trim_start_matches('/')))
                .unwrap_or_else(|| format!("/{}", asset_path.trim_start_matches('/')))
        })
    }

    pub fn get(&self, name: &str) -> Option<&ResponsiveImage> {
        self.images.get(name)
    }
}

#[derive(Deserialize)]
struct ManifestEntry {
    file: String,
}

fn load_vite_manifest(path: &PathBuf) -> BTreeMap<String, String> {
    let Ok(raw) = fs::read_to_string(path) else {
        return BTreeMap::new();
    };

    serde_json::from_str::<BTreeMap<String, ManifestEntry>>(&raw)
        .map(|entries| entries.into_iter().map(|(k, v)| (k, v.file)).collect())
        .unwrap_or_default()
}

fn parse_aspect(aspect: &str) -> laravel::Result<(u32, u32)> {
    let (w, h) = aspect
        .split_once(':')
        .ok_or_else(|| laravel::Error::msg(format!("Invalid aspect ratio: {aspect}")))?;
    let w: u32 = w
        .parse()
        .map_err(|_| laravel::Error::msg(format!("Invalid aspect width: {aspect}")))?;
    let h: u32 = h
        .parse()
        .map_err(|_| laravel::Error::msg(format!("Invalid aspect height: {aspect}")))?;

    if w == 0 || h == 0 {
        return Err(laravel::Error::msg(format!(
            "Aspect ratio dimensions must be non-zero: {aspect}"
        )));
    }

    Ok((w, h))
}

/// Read dimensions directly from a WebP RIFF container (VP8, VP8L, or VP8X).
pub fn webp_dimensions(path: &Path) -> laravel::Result<(u32, u32)> {
    let data = fs::read(path)?;

    if data.len() < 30 || &data[0..4] != b"RIFF" || &data[8..12] != b"WEBP" {
        return Err(laravel::Error::msg(format!(
            "Unsupported image format for {}",
            path.display()
        )));
    }

    match &data[12..16] {
        b"VP8X" => {
            let w = 1 + (u32::from(data[24]) | (u32::from(data[25]) << 8) | (u32::from(data[26]) << 16));
            let h = 1 + (u32::from(data[27]) | (u32::from(data[28]) << 8) | (u32::from(data[29]) << 16));
            Ok((w, h))
        }
        b"VP8 " => {
            let w = u32::from(u16::from_le_bytes([data[26], data[27]]) & 0x3FFF);
            let h = u32::from(u16::from_le_bytes([data[28], data[29]]) & 0x3FFF);
            Ok((w, h))
        }
        b"VP8L" => {
            let bits = u32::from_le_bytes([data[21], data[22], data[23], data[24]]);
            let w = (bits & 0x3FFF) + 1;
            let h = ((bits >> 14) & 0x3FFF) + 1;
            Ok((w, h))
        }
        _ => Err(laravel::Error::msg(format!("Unknown WebP chunk in {}", path.display()))),
    }
}
