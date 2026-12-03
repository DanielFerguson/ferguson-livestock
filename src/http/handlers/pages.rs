use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use laravel::http::{Redirect, Request, Response};
use laravel::prelude::*;
use laravel::view::View;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::services::{MetaConfig, TurnstileConfig};
use crate::config::shop::{self, ShopConfig};
use crate::models::DropStatus;
use crate::stock::snapshot::DropSnapshot;
use crate::support::catalogue::{Catalogue, CatalogueEntry};
use crate::support::faqs::Faqs;
use crate::support::money;
use crate::support::responsive_images::{ResponsiveImage, ResponsiveImages};
use crate::support::structured_data::StructuredData;
use crate::support::turnstile::Turnstile;

const VARIANT_NAMES: [&str; 8] = [
    "logo",
    "hero-cattle",
    "family-portrait",
    "family-landscape",
    "daniel-with-cattle-tall",
    "daniel-with-cattle",
    "murray-grey",
    "beef-box",
];

#[derive(Clone, Debug, Serialize)]
pub struct ViewBox {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub price: Option<i32>,
    pub price_formatted: Option<String>,
    pub best_for: String,
    pub contents: Vec<String>,
    pub freezer_guidance: String,
    pub per_kg_formatted: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ViewExtra {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub price: Option<i32>,
    pub price_formatted: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ViewCatalogue {
    pub boxes: Vec<ViewBox>,
    pub extras: Vec<ViewExtra>,
    pub delivery_fee: Option<i32>,
    pub delivery_fee_formatted: Option<String>,
    pub starting_box_price: Option<i32>,
    pub starting_box_price_formatted: Option<String>,
}

impl ViewCatalogue {
    pub fn from_catalogue(catalogue: &Catalogue) -> Self {
        let boxes = catalogue.boxes().into_iter().map(ViewBox::from_entry).collect();
        let extras = catalogue.extras().into_iter().map(ViewExtra::from_entry).collect();
        let delivery_fee = catalogue.delivery_fee();
        let starting_box_price = catalogue.starting_box_price();

        Self {
            boxes,
            extras,
            delivery_fee,
            delivery_fee_formatted: delivery_fee.map(money::format),
            starting_box_price,
            starting_box_price_formatted: starting_box_price.map(money::format),
        }
    }
}

impl ViewBox {
    fn from_entry(entry: &CatalogueEntry) -> Self {
        let details = entry.box_details.as_ref();
        Self {
            slug: entry.slug.clone(),
            name: entry.name.clone(),
            description: entry.description.clone(),
            price: entry.price,
            price_formatted: entry.price.map(money::format),
            best_for: details.map(|d| d.best_for.clone()).unwrap_or_default(),
            contents: details.map(|d| d.contents.clone()).unwrap_or_default(),
            freezer_guidance: details.map(|d| d.freezer_guidance.clone()).unwrap_or_default(),
            per_kg_formatted: details.and_then(|d| d.per_kg_price).map(money::per_kg),
        }
    }
}

impl ViewExtra {
    fn from_entry(entry: &CatalogueEntry) -> Self {
        Self {
            slug: entry.slug.clone(),
            name: entry.name.clone(),
            description: entry.description.clone(),
            price: entry.price,
            price_formatted: entry.price.map(money::format),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct LiveDropView {
    pub state: &'static str,
    pub opens_at_formatted: Option<String>,
    pub announced_label: Option<String>,
}

impl LiveDropView {
    pub async fn current() -> laravel::Result<Self> {
        let snapshot = DropSnapshot::current().await?;

        let (state, opens_at_formatted) = match snapshot.drop {
            Some(ref drop) => {
                let state = match drop.state {
                    DropStatus::Draft => "draft",
                    DropStatus::Announced => "announced",
                    DropStatus::Scheduled => "scheduled",
                    DropStatus::Live => "live",
                    DropStatus::SoldOut => "sold_out",
                    DropStatus::Closed => "closed",
                };
                let formatted = drop
                    .opens_at
                    .parse::<laravel::time::Timestamp>()
                    .ok()
                    .map(|ts| format_melbourne_datetime(&ts));
                (state, formatted)
            }
            None => ("none", None),
        };

        Ok(Self {
            state,
            opens_at_formatted,
            announced_label: snapshot.announced.map(|a| a.label),
        })
    }
}

pub(crate) fn format_melbourne_datetime(ts: &laravel::time::Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%A %-d %B at %-I:%M%P"))
        .unwrap_or_else(|_| ts.format("%A %-d %B at %-I:%M%P"))
}

pub fn shop_context() -> Value {
    let config = laravel::config();
    let shop_config = config.section::<ShopConfig>();

    json!({
        "name": shop::NAME,
        "timezone": shop::TIMEZONE,
        "email": shop::EMAIL,
        "url": shop_config.canonical_url(),
        "drop_poll_ms": shop_config.drop_poll_ms,
        "hold_minutes": shop_config.hold_minutes,
        "phone": {
            "international": shop::PHONE_INTERNATIONAL,
            "display": shop::PHONE_DISPLAY,
        },
        "location": {
            "street": shop::LOCATION_STREET,
            "map_url": shop::LOCATION_MAP_URL,
            "locality": shop::LOCATION_LOCALITY,
            "region": shop::LOCATION_REGION,
            "postal_code": shop::LOCATION_POSTAL_CODE,
            "nearby_city": shop::LOCATION_NEARBY_CITY,
            "proximity": shop::LOCATION_PROXIMITY,
        },
        "delivery": {
            "area_name": shop::DELIVERY_AREA_NAME,
            "description": shop::DELIVERY_DESCRIPTION,
        },
        "pickup": {
            "label": shop::PICKUP_LABEL,
            "description": shop::PICKUP_DESCRIPTION,
            "hours": shop::PICKUP_HOURS,
            "days": shop::PICKUP_DAYS,
        },
        "social": {
            "facebook": shop::SOCIAL_FACEBOOK,
        },
        "brand": {
            "eyebrow": shop::BRAND_EYEBROW,
            "tagline": shop::BRAND_TAGLINE,
            "hero_description": shop::BRAND_HERO_DESCRIPTION,
            "short_description": shop::BRAND_SHORT_DESCRIPTION,
            "promise": shop::BRAND_PROMISE,
        },
        "og_image": {
            "path": shop::OG_IMAGE_PATH,
            "alt": shop::OG_IMAGE_ALT,
            "width": shop::OG_IMAGE_WIDTH,
            "height": shop::OG_IMAGE_HEIGHT,
        },
        "primary_nav": shop::PRIMARY_NAV.iter().map(|n| json!({ "label": n.label, "path": n.path })).collect::<Vec<_>>(),
        "information_nav": shop::INFORMATION_NAV.iter().map(|n| json!({ "label": n.label, "path": n.path })).collect::<Vec<_>>(),
    })
}

pub(crate) async fn responsive_images_map() -> laravel::Result<BTreeMap<String, ResponsiveImage>> {
    let images = laravel::resolve::<ResponsiveImages>().await?;
    let mut map = BTreeMap::new();

    for name in VARIANT_NAMES {
        if let Some(image) = images.get(name) {
            map.insert(name.to_owned(), image.clone());
        }
    }

    Ok(map)
}

#[derive(Deserialize)]
struct ManifestChunk {
    file: String,
    #[serde(default)]
    integrity: String,
}

#[derive(Clone, Debug)]
struct FontAssets {
    fonts_css: Option<(String, String)>,
    source_sans_woff2: Option<String>,
    cormorant_woff2: Option<String>,
    caveat_woff2: Option<String>,
}

static FONT_ASSETS: OnceLock<FontAssets> = OnceLock::new();

fn load_font_assets(base_path: &Path) -> &'static FontAssets {
    FONT_ASSETS.get_or_init(|| {
        let manifest_path = base_path.join("public/build/manifest.json");
        let Ok(raw) = fs::read_to_string(&manifest_path) else {
            return FontAssets {
                fonts_css: None,
                source_sans_woff2: None,
                cormorant_woff2: None,
                caveat_woff2: None,
            };
        };

        let Ok(manifest) = serde_json::from_str::<HashMap<String, ManifestChunk>>(&raw) else {
            return FontAssets {
                fonts_css: None,
                source_sans_woff2: None,
                cormorant_woff2: None,
                caveat_woff2: None,
            };
        };

        let mut fonts_css = None;
        let mut source_sans_woff2 = None;
        let mut cormorant_woff2 = None;
        let mut caveat_woff2 = None;

        for (key, chunk) in manifest {
            if key.starts_with("_fonts-") && key.ends_with(".css") {
                fonts_css = Some((format!("/build/{}", chunk.file), chunk.integrity));
            } else if key.starts_with("_source-sans-3-") && key.ends_with(".woff2") {
                source_sans_woff2 = Some(format!("/build/{}", chunk.file));
            } else if key.starts_with("_cormorant-garamond-") && key.ends_with(".woff2") {
                cormorant_woff2 = Some(format!("/build/{}", chunk.file));
            } else if key.starts_with("_caveat-") && key.ends_with(".woff2") {
                caveat_woff2 = Some(format!("/build/{}", chunk.file));
            }
        }

        FontAssets {
            fonts_css,
            source_sans_woff2,
            cormorant_woff2,
            caveat_woff2,
        }
    })
}

pub(crate) fn font_tags(fonts: &[&str]) -> String {
    let base_path = &laravel::config().app.base_path;
    let hot_path = base_path.join("public/hot");
    if let Ok(hot_url) = fs::read_to_string(&hot_path) {
        let hot_url = hot_url.trim().trim_end_matches('/');
        if !hot_url.is_empty() {
            return format!(r#"<link rel="stylesheet" href="{hot_url}/@id/virtual:laravel-vite-plugin-fonts.css">"#);
        }
    }

    let assets = load_font_assets(base_path);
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

pub(crate) fn encode_json_ld(schema: &Value) -> laravel::Result<String> {
    let raw = serde_json::to_string(schema)?;
    Ok(raw
        .replace('<', r"\u003c")
        .replace('>', r"\u003e")
        .replace('&', r"\u0026"))
}

pub(crate) fn encode_json_ld_list(schemas: &[Value]) -> laravel::Result<Vec<String>> {
    schemas.iter().map(encode_json_ld).collect()
}

pub(crate) fn current_melbourne_year() -> i16 {
    let now = laravel::now();
    now.in_tz(shop::TIMEZONE)
        .map(|z| z.year())
        .unwrap_or_else(|_| now.year())
}

pub(crate) fn canonical_for(path: &str) -> String {
    let site_url = laravel::config().section::<ShopConfig>().canonical_url().to_owned();
    if path == "/" {
        format!("{site_url}/")
    } else {
        format!("{site_url}/{}", path.trim_start_matches('/'))
    }
}

pub(crate) fn meta_pixel_id() -> Option<String> {
    laravel::config()
        .section::<MetaConfig>()
        .pixel_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub(crate) fn turnstile_site_key() -> Option<String> {
    if !Turnstile::is_enabled() {
        return None;
    }

    laravel::config()
        .section::<TurnstileConfig>()
        .site_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub(crate) async fn base_layout_data(request: &Request, fonts: &[&str]) -> laravel::Result<Value> {
    let config = laravel::config();
    let shop_config = config.section::<ShopConfig>();
    let site_url = shop_config.canonical_url().to_owned();
    let path = request.path().to_owned();
    let images = responsive_images_map().await?;

    Ok(json!({
        "shop": shop_context(),
        "site_url": site_url,
        "request_path": path,
        "page_canonical": canonical_for(&path),
        "page_image": format!("{site_url}{}", shop::OG_IMAGE_PATH),
        "page_image_alt": shop::OG_IMAGE_ALT,
        "page_image_width": shop::OG_IMAGE_WIDTH,
        "page_image_height": shop::OG_IMAGE_HEIGHT,
        "page_robots": "index, follow",
        "ad_tracking": true,
        "meta_pixel_id": meta_pixel_id(),
        "meta_events": [],
        "turnstile_enabled": Turnstile::is_enabled(),
        "turnstile_site_key": turnstile_site_key(),
        "turnstile_field": Turnstile::FIELD,
        "consent_wording": crate::models::Subscriber::CONSENT_WORDING,
        "font_tags": font_tags(fonts),
        "images": images,
        "current_year": current_melbourne_year(),
        "extra_scripts": [],
        "structured_data_scripts": [],
        "drop_status_url": Value::Null,
        "drop_poll_ms": shop_config.drop_poll_ms,
    }))
}

pub async fn home(request: Request) -> laravel::Result<View> {
    let catalogue = Catalogue::from_database().await?;
    let faqs = Faqs::for_catalogue(&catalogue);
    let live_drop = LiveDropView::current().await?;

    let title = "Murray Grey Beef Boxes Ballarat | Ferguson Livestock";
    let description = shop::BRAND_SHORT_DESCRIPTION;
    let schema = encode_json_ld(&StructuredData::home(title, description))?;

    let mut base = base_layout_data(&request, &["source-sans", "cormorant"]).await?;
    if let Some(obj) = base.as_object_mut() {
        obj.insert("page_title".to_owned(), json!(title));
        obj.insert("page_description".to_owned(), json!(description));
        obj.insert("structured_data_scripts".to_owned(), json!([schema]));
        obj.insert(
            "catalogue".to_owned(),
            serde_json::to_value(ViewCatalogue::from_catalogue(&catalogue))?,
        );
        obj.insert("faqs".to_owned(), serde_json::to_value(&faqs)?);
        obj.insert("live_drop".to_owned(), serde_json::to_value(&live_drop)?);
    }

    Ok(view("pages.home", base))
}

pub async fn beef_boxes(request: Request) -> laravel::Result<View> {
    let catalogue = Catalogue::from_database().await?;
    let title = "Farm-Direct Murray Grey Beef Boxes | Ferguson Livestock";
    let description = "Compare Ferguson Livestock’s 5kg and 10kg Murray Grey beef boxes, current prices, typical contents, freezer guidance, delivery and pickup options.";

    let mut base = base_layout_data(&request, &["source-sans", "cormorant"]).await?;
    let beef_box_image_url = {
        let config = laravel::config();
        let site_url = config.section::<ShopConfig>().canonical_url();
        let fallback = base
            .get("images")
            .and_then(|imgs| imgs.get("beef-box"))
            .and_then(|img| img.get("fallback"))
            .and_then(Value::as_str)
            .unwrap_or(shop::OG_IMAGE_PATH);
        if fallback.starts_with("http") {
            fallback.to_owned()
        } else {
            format!("{site_url}{fallback}")
        }
    };
    let schemas = encode_json_ld_list(&StructuredData::beef_boxes(
        title,
        description,
        &catalogue,
        &beef_box_image_url,
    ))?;

    if let Some(obj) = base.as_object_mut() {
        obj.insert("page_title".to_owned(), json!(title));
        obj.insert("page_description".to_owned(), json!(description));
        obj.insert("structured_data_scripts".to_owned(), json!(schemas));
        obj.insert(
            "meta_events".to_owned(),
            json!([["ViewContent", { "content_name": "Beef boxes" }, null]]),
        );
        obj.insert(
            "catalogue".to_owned(),
            serde_json::to_value(ViewCatalogue::from_catalogue(&catalogue))?,
        );
    }

    Ok(view("pages.beef-boxes", base))
}

pub async fn our_story(request: Request) -> laravel::Result<View> {
    let title = "Meet Daniel and Tahlia Ferguson | Ferguson Livestock";
    let description = "Meet the young Snake Valley farmers behind Ferguson Livestock and learn why they are building their future around Murray Grey cattle and local customers.";
    let schema = encode_json_ld(&StructuredData::web_page_with_type(
        "/our-story",
        title,
        description,
        "AboutPage",
    ))?;

    let mut base = base_layout_data(&request, &["source-sans", "cormorant"]).await?;
    if let Some(obj) = base.as_object_mut() {
        obj.insert("page_title".to_owned(), json!(title));
        obj.insert("page_description".to_owned(), json!(description));
        obj.insert("structured_data_scripts".to_owned(), json!([schema]));
    }

    Ok(view("pages.our-story", base))
}

pub async fn delivery(request: Request) -> laravel::Result<View> {
    let catalogue = Catalogue::from_database().await?;
    let area = shop::DELIVERY_AREA_NAME;
    let title = "Beef Delivery and Farm Pickup Ballarat | Ferguson Livestock";
    let description = format!(
        "Personal Ferguson Livestock delivery across the {area}, plus free farm pickup in Snake Valley from 10am to 4pm, and what to do if something isn’t right."
    );
    let schema = encode_json_ld(&StructuredData::web_page("/delivery", title, &description))?;

    let mut base = base_layout_data(&request, &["source-sans", "cormorant"]).await?;
    if let Some(obj) = base.as_object_mut() {
        obj.insert("page_title".to_owned(), json!(title));
        obj.insert("page_description".to_owned(), json!(description));
        obj.insert("structured_data_scripts".to_owned(), json!([schema]));
        obj.insert(
            "catalogue".to_owned(),
            serde_json::to_value(ViewCatalogue::from_catalogue(&catalogue))?,
        );
        obj.insert(
            "pickup_hours_and".to_owned(),
            json!(shop::PICKUP_HOURS.replace(" to ", " and ")),
        );
    }

    Ok(view("pages.delivery", base))
}

pub async fn faq(request: Request) -> laravel::Result<View> {
    let catalogue = Catalogue::from_database().await?;
    let faqs = Faqs::for_catalogue(&catalogue);
    let title = "Beef Box Questions and Answers | Ferguson Livestock";
    let description = "Straight answers about Ferguson Livestock beef-box contents, prices, individual cuts, delivery, pickup, farming and sold-out drops.";
    let schemas = encode_json_ld_list(&[
        StructuredData::web_page("/faq", title, description),
        StructuredData::faq(&faqs),
    ])?;

    let mut base = base_layout_data(&request, &["source-sans", "cormorant"]).await?;
    if let Some(obj) = base.as_object_mut() {
        obj.insert("page_title".to_owned(), json!(title));
        obj.insert("page_description".to_owned(), json!(description));
        obj.insert("structured_data_scripts".to_owned(), json!(schemas));
        obj.insert("faqs".to_owned(), serde_json::to_value(&faqs)?);
    }

    Ok(view("pages.faq", base))
}

pub async fn contact(request: Request) -> laravel::Result<View> {
    let title = "Contact Daniel and Tahlia | Ferguson Livestock";
    let description = "Talk directly with Daniel and Tahlia Ferguson about Murray Grey beef boxes, Ballarat-region delivery or farm pickup in Snake Valley.";
    let schema = encode_json_ld(&StructuredData::web_page_with_type(
        "/contact",
        title,
        description,
        "ContactPage",
    ))?;

    let mut base = base_layout_data(&request, &["source-sans", "cormorant"]).await?;
    if let Some(obj) = base.as_object_mut() {
        obj.insert("page_title".to_owned(), json!(title));
        obj.insert("page_description".to_owned(), json!(description));
        obj.insert("structured_data_scripts".to_owned(), json!([schema]));
    }

    Ok(view("pages.contact", base))
}

pub async fn privacy(request: Request) -> laravel::Result<View> {
    let title = "Privacy | Ferguson Livestock";
    let description = "How Ferguson Livestock collects, uses and protects information provided through the wait list and ordering, and how we use Meta for advertising.";
    let schema = encode_json_ld(&StructuredData::web_page("/privacy", title, description))?;

    let mut base = base_layout_data(&request, &["source-sans", "cormorant"]).await?;
    if let Some(obj) = base.as_object_mut() {
        obj.insert("page_title".to_owned(), json!(title));
        obj.insert("page_description".to_owned(), json!(description));
        obj.insert("structured_data_scripts".to_owned(), json!([schema]));
    }

    Ok(view("pages.privacy", base))
}

pub async fn thank_you(request: Request) -> laravel::Result<View> {
    let session = request.session().ok();
    let first_name = session.and_then(|s| s.get::<String>("waitlist.first_name"));
    let lead_event_id = session.and_then(|s| s.get::<String>("waitlist.lead_event_id"));
    let confirmation_coming = session
        .and_then(|s| s.get::<bool>("waitlist.confirmation_coming"))
        .unwrap_or(false);

    let site_url = laravel::config().section::<ShopConfig>().url.clone();
    let share_text = format!(
        "I just joined the wait list for farm-fresh Murray Grey beef from Ferguson Livestock. Have a look: {site_url}"
    );
    let share_sms_url = format!("sms:?&body={}", urlencoding::encode(&share_text));
    let share_mailto_url = format!(
        "mailto:?subject={}&body={}",
        urlencoding::encode("Farm-fresh beef from Ferguson Livestock"),
        urlencoding::encode(&share_text),
    );
    let share_facebook_url = format!(
        "https://www.facebook.com/sharer/sharer.php?u={}",
        urlencoding::encode(&site_url),
    );

    let meta_events = match lead_event_id {
        Some(event_id) => json!([["Lead", {}, event_id]]),
        None => json!([]),
    };

    let mut base = base_layout_data(&request, &["source-sans", "cormorant", "caveat"]).await?;
    if let Some(obj) = base.as_object_mut() {
        obj.insert("page_title".to_owned(), json!("Thank You | Ferguson Livestock"));
        obj.insert(
            "page_description".to_owned(),
            json!("Thanks for joining our wait list! We'll be in touch when the next beef drop is ready."),
        );
        obj.insert("page_robots".to_owned(), json!("noindex, follow"));
        obj.insert("meta_events".to_owned(), meta_events);
        obj.insert("first_name".to_owned(), json!(first_name));
        obj.insert("confirmation_coming".to_owned(), json!(confirmation_coming));
        obj.insert("share_sms_url".to_owned(), json!(share_sms_url));
        obj.insert("share_mailto_url".to_owned(), json!(share_mailto_url));
        obj.insert("share_facebook_url".to_owned(), json!(share_facebook_url));
    }

    Ok(view("pages.thank-you", base))
}

pub async fn farm() -> Redirect {
    Redirect::to(shop::LOCATION_MAP_URL)
}

pub fn render_error_response(status: laravel::http::StatusCode, request: &Request) -> Option<Response> {
    let code = status.as_u16();
    let view_name = match code {
        404 => "errors.404",
        419 => "errors.419",
        429 => "errors.429",
        500 => "errors.500",
        503 => "errors.503",
        _ => return None,
    };

    let path = request.path().to_owned();
    let site_url = laravel::config().section::<ShopConfig>().canonical_url().to_owned();

    let mut data = json!({
        "status": code,
        "shop": shop_context(),
        "site_url": site_url,
        "request_path": path,
        "page_canonical": canonical_for(&path),
        "page_image": format!("{site_url}{}", shop::OG_IMAGE_PATH),
        "page_image_alt": shop::OG_IMAGE_ALT,
        "page_image_width": shop::OG_IMAGE_WIDTH,
        "page_image_height": shop::OG_IMAGE_HEIGHT,
        "page_robots": "noindex, follow",
        "ad_tracking": false,
        "meta_pixel_id": Value::Null,
        "meta_events": [],
        "font_tags": font_tags(&["source-sans", "cormorant"]),
        "current_year": current_melbourne_year(),
        "extra_scripts": [],
        "structured_data_scripts": [],
        "drop_status_url": Value::Null,
        "drop_poll_ms": laravel::config().section::<ShopConfig>().drop_poll_ms,
    });

    if let Ok(images) = futures_or_none_images()
        && let Some(obj) = data.as_object_mut()
    {
        obj.insert("images".to_owned(), serde_json::to_value(images).unwrap_or(Value::Null));
    }

    let rendered = view(view_name, data).with_status(status);
    Some(rendered.into_response())
}

fn futures_or_none_images() -> laravel::Result<BTreeMap<String, ResponsiveImage>> {
    let base_path = &laravel::config().app.base_path;
    let images = ResponsiveImages::from_manifest(base_path)?;
    let mut map = BTreeMap::new();
    for name in VARIANT_NAMES {
        if let Some(img) = images.get(name) {
            map.insert(name.to_owned(), img.clone());
        }
    }
    Ok(map)
}
