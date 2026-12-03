use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::task::{Context as TaskContext, Poll, Waker};

use serde::Deserialize;

#[derive(Deserialize)]
struct ManifestChunk {
    file: String,
    #[serde(default)]
    integrity: String,
}

#[derive(Clone, Debug, Default)]
struct ParsedFontManifest {
    fonts_css: Option<(String, String)>,
    source_sans_woff2: Option<String>,
    cormorant_woff2: Option<String>,
    caveat_woff2: Option<String>,
}

impl ParsedFontManifest {
    fn load(base_path: &Path) -> Self {
        let manifest_path = base_path.join("public/build/manifest.json");
        let Ok(raw) = fs::read_to_string(&manifest_path) else {
            return Self::default();
        };

        let Ok(manifest) = serde_json::from_str::<HashMap<String, ManifestChunk>>(&raw) else {
            return Self::default();
        };

        let mut parsed = Self::default();

        for (key, chunk) in manifest {
            if key.starts_with("_fonts-") && key.ends_with(".css") {
                parsed.fonts_css = Some((format!("/build/{}", chunk.file), chunk.integrity));
            } else if key.starts_with("_source-sans-3-") && key.ends_with(".woff2") {
                parsed.source_sans_woff2 = Some(format!("/build/{}", chunk.file));
            } else if key.starts_with("_cormorant-garamond-") && key.ends_with(".woff2") {
                parsed.cormorant_woff2 = Some(format!("/build/{}", chunk.file));
            } else if key.starts_with("_caveat-") && key.ends_with(".woff2") {
                parsed.caveat_woff2 = Some(format!("/build/{}", chunk.file));
            }
        }

        parsed
    }
}

#[derive(Clone, Debug)]
pub struct FontAssets {
    base_path: PathBuf,
    debug: bool,
    manifest: ParsedFontManifest,
}

impl FontAssets {
    pub fn from_manifest(base_path: &Path, debug: bool) -> Self {
        let manifest = ParsedFontManifest::load(base_path);

        Self {
            base_path: base_path.to_path_buf(),
            debug,
            manifest,
        }
    }

    pub fn resolve_sync() -> Self {
        let mut cx = TaskContext::from_waker(Waker::noop());
        if let Poll::Ready(Ok(assets)) = pin!(laravel::resolve::<Self>()).poll(&mut cx) {
            return (*assets).clone();
        }

        let config = laravel::config();
        Self::from_manifest(&config.app.base_path, config.app.debug)
    }

    pub fn tags(&self, fonts: &[&str]) -> String {
        let hot_path = self.base_path.join("public/hot");
        if let Ok(hot_url) = fs::read_to_string(&hot_path) {
            let hot_url = hot_url.trim().trim_end_matches('/');
            if !hot_url.is_empty() {
                return format!(
                    r#"<link rel="stylesheet" href="{hot_url}/@id/virtual:laravel-vite-plugin-fonts.css">"#
                );
            }
        }

        let reloaded;
        let assets = if self.debug {
            reloaded = ParsedFontManifest::load(&self.base_path);
            &reloaded
        } else {
            &self.manifest
        };

        let mut tags = Vec::new();

        for alias in fonts {
            let href = match *alias {
                "source-sans" => assets.source_sans_woff2.as_deref(),
                "cormorant" => assets.cormorant_woff2.as_deref(),
                "caveat" => assets.caveat_woff2.as_deref(),
                _ => None,
            };
            if let Some(href) = href {
                tags.push(format!(
                    r#"<link rel="preload" as="font" type="font/woff2" href="{href}" crossorigin>"#
                ));
            }
        }

        if let Some((css_href, integrity)) = &assets.fonts_css {
            if integrity.is_empty() {
                tags.push(format!(r#"<link rel="stylesheet" href="{css_href}">"#));
            } else {
                tags.push(format!(
                    r#"<link rel="stylesheet" href="{css_href}" integrity="{integrity}">"#
                ));
            }
        }

        tags.join("\n    ")
    }
}
