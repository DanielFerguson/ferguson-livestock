use std::collections::BTreeMap;
use std::pin::pin;
use std::task::{Context as TaskContext, Poll, Waker};

use laravel::config::Config;
use laravel::head::schema::Schema;
use laravel::head::{self, Head, Robots};
use laravel::http::{Redirect, Request, Response};
use laravel::prelude::*;
use laravel::view::View;
use serde::Serialize;
use serde_json::{Value, json};

use crate::config::shop::{self, ShopConfig};
use crate::models::{Award, DropStatus};
use crate::stock::snapshot::DropSnapshot;
use crate::support::catalogue::{Catalogue, CatalogueEntry};
use crate::support::faqs::Faqs;
use crate::support::fonts::FontAssets;
use crate::support::melbourne;
use crate::support::money;
use crate::support::responsive_images::{ResponsiveImage, ResponsiveImages};
use crate::support::show_results::ShowResults;
use crate::support::structured_data::StructuredData;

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
                    .map(melbourne::long_datetime);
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

struct JsonLdSchema {
    schema_type: String,
    document: Value,
}

impl Serialize for JsonLdSchema {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.document.serialize(serializer)
    }
}

impl Schema for JsonLdSchema {
    fn schema_type(&self) -> &str {
        &self.schema_type
    }
}

pub(crate) fn page_head(request: &Request, title: &str, description: &str) -> Head {
    let canonical = StructuredData::url(request.path());

    Head::new()
        .title(title)
        .description(description)
        .canonical_url(&canonical)
        .meta("og:url", canonical)
}

fn with_structured_data(mut head: Head, doc: Value) -> Head {
    if let Some(graph) = doc.get("@graph").and_then(Value::as_array) {
        for node in graph {
            if let Some(schema_type) = node.get("@type").and_then(Value::as_str) {
                head = head.schema(JsonLdSchema {
                    schema_type: schema_type.to_owned(),
                    document: node.clone(),
                });
            }
        }
    } else if let Some(schema_type) = doc.get("@type").and_then(Value::as_str) {
        head = head.schema(JsonLdSchema {
            schema_type: schema_type.to_owned(),
            document: doc,
        });
    }

    head
}

pub fn shop_context(config: &Config) -> Value {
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

fn images_map_from(images: &ResponsiveImages) -> BTreeMap<String, ResponsiveImage> {
    let mut map = BTreeMap::new();

    for name in VARIANT_NAMES {
        if let Some(image) = images.get(name) {
            map.insert(name.to_owned(), image.clone());
        }
    }

    map
}

pub(crate) fn font_tags(fonts: &[&str]) -> String {
    FontAssets::resolve_sync().tags(fonts)
}

pub(crate) fn base_layout_data(
    request: &Request,
    fonts: &FontAssets,
    images: &ResponsiveImages,
    font_aliases: &[&str],
) -> Value {
    json!({
        "request_path": request.path(),
        "font_tags": fonts.tags(font_aliases),
        "images": images_map_from(images),
        "current_year": melbourne::current_year(),
    })
}

pub async fn home(
    fonts: Inject<FontAssets>,
    images: Inject<ResponsiveImages>,
    request: Request,
) -> laravel::Result<View> {
    let catalogue = Catalogue::from_database().await?;
    let faqs = Faqs::for_catalogue(&catalogue);
    let live_drop = LiveDropView::current().await?;

    let title = "Murray Grey Beef Boxes Ballarat";
    let full_title = format!("{title} | {}", shop::NAME);
    let description = shop::BRAND_SHORT_DESCRIPTION;

    head::merge(with_structured_data(
        page_head(&request, title, description),
        StructuredData::home(&full_title, description),
    ));

    let mut base = base_layout_data(&request, &fonts, &images, &["source-sans", "cormorant", "caveat"]);
    base["award_count"] = json!(Award::query().count().await?);
    base["hovea"] = json!(
        Award::query()
            .filter(Award::animal.eq("Wattledene Hovea"))
            .order_by(Award::year.desc())
            .order_by(Award::id.desc())
            .first()
            .await?
    );
    if let Some(obj) = base.as_object_mut() {
        obj.insert(
            "catalogue".to_owned(),
            serde_json::to_value(ViewCatalogue::from_catalogue(&catalogue))?,
        );
        obj.insert("faqs".to_owned(), serde_json::to_value(&faqs)?);
        obj.insert("live_drop".to_owned(), serde_json::to_value(&live_drop)?);
    }

    Ok(view("pages.home", base))
}

pub async fn beef_boxes(
    fonts: Inject<FontAssets>,
    images: Inject<ResponsiveImages>,
    request: Request,
) -> laravel::Result<View> {
    let catalogue = Catalogue::from_database().await?;
    let title = "Farm-Direct Murray Grey Beef Boxes";
    let full_title = format!("{title} | {}", shop::NAME);
    let description = "Compare Ferguson Livestock’s 5kg and 10kg Murray Grey beef boxes, current prices, typical contents, freezer guidance, delivery and pickup options.";

    let beef_box_image_url = {
        let site_url = laravel::config().section::<ShopConfig>().canonical_url().to_owned();
        let fallback = images
            .get("beef-box")
            .map(|img| img.fallback.as_str())
            .unwrap_or(shop::OG_IMAGE_PATH);
        if fallback.starts_with("http") {
            fallback.to_owned()
        } else {
            format!("{site_url}{fallback}")
        }
    };

    let head = StructuredData::beef_boxes(&full_title, description, &catalogue, &beef_box_image_url)
        .into_iter()
        .fold(page_head(&request, title, description), with_structured_data);
    head::merge(head);

    let mut base = base_layout_data(&request, &fonts, &images, &["source-sans", "cormorant"]);
    if let Some(obj) = base.as_object_mut() {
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

pub async fn show_results(
    fonts: Inject<FontAssets>,
    images: Inject<ResponsiveImages>,
    request: Request,
) -> laravel::Result<View> {
    let title = "Murray Grey Show Results";
    let description = "Meet our Murray Grey show team and explore Ferguson Livestock’s cattle, group and handler awards at Victorian agricultural shows.";
    head::merge(with_structured_data(
        page_head(&request, title, description),
        StructuredData::web_page_with_type(
            "/show-results",
            &format!("{title} | {}", shop::NAME),
            description,
            "CollectionPage",
        ),
    ));
    let mut base = base_layout_data(&request, &fonts, &images, &["source-sans", "cormorant", "caveat"]);
    base["results"] = serde_json::to_value(ShowResults::load().await?)?;
    Ok(view("pages.show-results", base))
}

pub async fn our_story(
    fonts: Inject<FontAssets>,
    images: Inject<ResponsiveImages>,
    request: Request,
) -> laravel::Result<View> {
    let title = "Meet Dan and Tahlia Ferguson";
    let full_title = format!("{title} | {}", shop::NAME);
    let description = "We’re Dan and Tahlia Ferguson. Read how we started our Murray Grey stud in Snake Valley and sell farm-direct beef across the Ballarat region.";

    head::merge(with_structured_data(
        page_head(&request, title, description),
        StructuredData::web_page_with_type("/our-story", &full_title, description, "AboutPage"),
    ));

    let base = base_layout_data(&request, &fonts, &images, &["source-sans", "cormorant"]);
    Ok(view("pages.our-story", base))
}

pub async fn delivery(
    fonts: Inject<FontAssets>,
    images: Inject<ResponsiveImages>,
    request: Request,
) -> laravel::Result<View> {
    let catalogue = Catalogue::from_database().await?;
    let title = "Beef Delivery and Farm Pickup Ballarat";
    let full_title = format!("{title} | {}", shop::NAME);
    let description = "Personal evening delivery (after 4pm) within 60km of Ballarat town centre, free farm pickup in Snake Valley from 10am to 4pm, and what to do if something isn’t right.";

    head::merge(with_structured_data(
        page_head(&request, title, description),
        StructuredData::web_page("/delivery", &full_title, description),
    ));

    let mut base = base_layout_data(&request, &fonts, &images, &["source-sans", "cormorant"]);
    if let Some(obj) = base.as_object_mut() {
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

pub async fn faq(
    fonts: Inject<FontAssets>,
    images: Inject<ResponsiveImages>,
    request: Request,
) -> laravel::Result<View> {
    let catalogue = Catalogue::from_database().await?;
    let faqs = Faqs::for_catalogue(&catalogue);
    let title = "Beef Box Questions and Answers";
    let full_title = format!("{title} | {}", shop::NAME);
    let description = "Straight answers about Ferguson Livestock beef-box contents, prices, individual cuts, delivery, pickup, farming and sold-out drops.";

    let head = [
        StructuredData::web_page("/faq", &full_title, description),
        StructuredData::faq(&faqs),
    ]
    .into_iter()
    .fold(page_head(&request, title, description), with_structured_data);
    head::merge(head);

    let mut base = base_layout_data(&request, &fonts, &images, &["source-sans", "cormorant"]);
    if let Some(obj) = base.as_object_mut() {
        obj.insert("faqs".to_owned(), serde_json::to_value(&faqs)?);
    }

    Ok(view("pages.faq", base))
}

pub async fn contact(
    fonts: Inject<FontAssets>,
    images: Inject<ResponsiveImages>,
    request: Request,
) -> laravel::Result<View> {
    let title = "Contact Dan and Tahlia";
    let full_title = format!("{title} | {}", shop::NAME);
    let description = "Talk directly with Dan and Tahlia Ferguson about Murray Grey beef boxes, Ballarat-region delivery or farm pickup in Snake Valley.";

    head::merge(with_structured_data(
        page_head(&request, title, description),
        StructuredData::web_page_with_type("/contact", &full_title, description, "ContactPage"),
    ));

    let base = base_layout_data(&request, &fonts, &images, &["source-sans", "cormorant"]);
    Ok(view("pages.contact", base))
}

pub async fn privacy(
    fonts: Inject<FontAssets>,
    images: Inject<ResponsiveImages>,
    request: Request,
) -> laravel::Result<View> {
    let title = "Privacy";
    let full_title = format!("{title} | {}", shop::NAME);
    let description = "How Ferguson Livestock collects, uses and protects information provided through the wait list and ordering, and how we use Meta for advertising.";

    head::merge(with_structured_data(
        page_head(&request, title, description),
        StructuredData::web_page("/privacy", &full_title, description),
    ));

    let base = base_layout_data(&request, &fonts, &images, &["source-sans", "cormorant"]);
    Ok(view("pages.privacy", base))
}

pub async fn thank_you(
    fonts: Inject<FontAssets>,
    images: Inject<ResponsiveImages>,
    request: Request,
) -> laravel::Result<View> {
    let session = request.session().ok();
    let first_name = session.and_then(|s| s.get::<String>("waitlist.first_name"));
    let lead_event_id = session.and_then(|s| s.get::<String>("waitlist.lead_event_id"));
    let confirmation_coming = session
        .and_then(|s| s.get::<bool>("waitlist.confirmation_coming"))
        .unwrap_or(false);

    let site_url = laravel::config().section::<ShopConfig>().url.clone();
    let share_text = format!(
        "I just joined the wait list for Murray Grey beef from Ferguson Livestock in Snake Valley. Have a look: {site_url}"
    );
    let share_sms_url = format!("sms:?&body={}", urlencoding::encode(&share_text));
    let share_mailto_url = format!(
        "mailto:?subject={}&body={}",
        urlencoding::encode("Murray Grey beef from Ferguson Livestock"),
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

    head::merge(
        page_head(
            &request,
            "Thank You",
            "Thanks for joining our wait list. We’ll text you when the next beef drop opens.",
        )
        .robots([Robots::NoIndex, Robots::Follow]),
    );

    let mut base = base_layout_data(&request, &fonts, &images, &["source-sans", "cormorant", "caveat"]);
    if let Some(obj) = base.as_object_mut() {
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

    let mut data = json!({
        "status": code,
        "request_path": request.path(),
        "ad_tracking": false,
        "meta_pixel_id": Value::Null,
        "font_tags": font_tags(&["source-sans", "cormorant"]),
        "current_year": melbourne::current_year(),
    });

    if let Ok(images) = resolve_error_images()
        && let Some(obj) = data.as_object_mut()
    {
        obj.insert("images".to_owned(), serde_json::to_value(images).unwrap_or(Value::Null));
    }

    let rendered = view(view_name, data).with_status(status);
    Some(rendered.into_response())
}

fn resolve_error_images() -> laravel::Result<BTreeMap<String, ResponsiveImage>> {
    let mut cx = TaskContext::from_waker(Waker::noop());
    if let Poll::Ready(Ok(images)) = pin!(laravel::resolve::<ResponsiveImages>()).poll(&mut cx) {
        return Ok(images_map_from(&images));
    }

    let base_path = &laravel::config().app.base_path;
    let images = ResponsiveImages::from_manifest(base_path)?;
    Ok(images_map_from(&images))
}
