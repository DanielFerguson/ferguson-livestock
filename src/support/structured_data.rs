use serde_json::{Value, json};

use crate::config::shop::{self, ShopConfig};
use crate::support::catalogue::{Catalogue, FaqItem};

pub struct StructuredData;

impl StructuredData {
    pub fn web_page(path: &str, title: &str, description: &str) -> Value {
        Self::web_page_with_type(path, title, description, "WebPage")
    }

    pub fn web_page_with_type(path: &str, title: &str, description: &str, page_type: &str) -> Value {
        let url = Self::url(path);

        json!({
            "@context": "https://schema.org",
            "@type": page_type,
            "@id": format!("{url}#webpage"),
            "url": url,
            "name": title,
            "description": description,
            "isPartOf": { "@id": format!("{}#website", Self::url("/")) },
            "about": { "@id": Self::business_id() },
            "primaryImageOfPage": {
                "@type": "ImageObject",
                "url": Self::url(shop::OG_IMAGE_PATH),
            },
            "inLanguage": "en-AU",
        })
    }

    pub fn home(title: &str, description: &str) -> Value {
        let home = Self::url("/");
        let image = Self::url(shop::OG_IMAGE_PATH);

        let mut home_page = Self::web_page("/", title, description);
        if let Some(obj) = home_page.as_object_mut() {
            obj.remove("@context");
        }

        json!({
            "@context": "https://schema.org",
            "@graph": [
                {
                    "@type": "LocalBusiness",
                    "@id": Self::business_id(),
                    "name": shop::NAME,
                    "description": description,
                    "url": home,
                    "logo": {
                        "@type": "ImageObject",
                        "url": Self::url("/android-chrome-512x512.png"),
                        "width": 512,
                        "height": 512,
                    },
                    "image": image,
                    "telephone": shop::PHONE_INTERNATIONAL,
                    "email": shop::EMAIL,
                    "sameAs": [shop::SOCIAL_FACEBOOK],
                    "address": {
                        "@type": "PostalAddress",
                        "addressLocality": shop::LOCATION_LOCALITY,
                        "addressRegion": shop::LOCATION_REGION,
                        "postalCode": shop::LOCATION_POSTAL_CODE,
                        "addressCountry": shop::LOCATION_COUNTRY,
                    },
                    "areaServed": [
                        { "@type": "City", "name": shop::LOCATION_NEARBY_CITY },
                        { "@type": "Place", "name": shop::LOCATION_LOCALITY },
                        { "@type": "Place", "name": "Smythesdale" },
                        { "@type": "Place", "name": "Buninyong" },
                        { "@type": "Place", "name": "Creswick" },
                        { "@type": "Place", "name": "Clunes" },
                        { "@type": "Place", "name": "Beaufort" },
                        { "@type": "Place", "name": "Linton" },
                        { "@type": "Place", "name": "Miners Rest" },
                    ],
                    "contactPoint": {
                        "@type": "ContactPoint",
                        "telephone": shop::PHONE_INTERNATIONAL,
                        "contactType": "sales",
                        "areaServed": "AU-VIC",
                        "availableLanguage": "en-AU",
                    },
                    "priceRange": "$$",
                    "currenciesAccepted": "AUD",
                    "paymentAccepted": "Credit Card, Debit Card, Apple Pay, Google Pay",
                },
                {
                    "@type": "WebSite",
                    "@id": format!("{home}#website"),
                    "url": home,
                    "name": shop::NAME,
                    "description": description,
                    "publisher": { "@id": Self::business_id() },
                    "inLanguage": "en-AU",
                },
                home_page,
            ]
        })
    }

    pub fn beef_boxes(title: &str, description: &str, catalogue: &Catalogue, image_url: &str) -> Vec<Value> {
        let page_url = Self::url("/beef-boxes");
        let order_url = Self::url("/order");

        let products: Vec<Value> = catalogue
            .boxes()
            .into_iter()
            .filter_map(|box_entry| {
                let price = box_entry.price?;
                Some(json!({
                    "@type": "Product",
                    "@id": format!("{page_url}#{}", box_entry.slug),
                    "name": box_entry.name,
                    "description": box_entry.description,
                    "image": image_url,
                    "brand": { "@type": "Brand", "name": shop::NAME },
                    "offers": {
                        "@type": "Offer",
                        "url": order_url,
                        "priceCurrency": "AUD",
                        "price": format!("{:.2}", f64::from(price) / 100.0),
                        "seller": { "@id": Self::business_id() },
                    },
                }))
            })
            .collect();

        let page = Self::web_page("/beef-boxes", title, description);

        if products.is_empty() {
            vec![page]
        } else {
            vec![
                page,
                json!({
                    "@context": "https://schema.org",
                    "@graph": products,
                }),
            ]
        }
    }

    pub fn faq(faqs: &[FaqItem]) -> Value {
        let entities: Vec<Value> = faqs
            .iter()
            .map(|faq| {
                json!({
                    "@type": "Question",
                    "name": faq.question,
                    "acceptedAnswer": {
                        "@type": "Answer",
                        "text": faq.answer,
                    },
                })
            })
            .collect();

        json!({
            "@context": "https://schema.org",
            "@type": "FAQPage",
            "mainEntity": entities,
        })
    }

    pub fn business_id() -> String {
        format!("{}#organization", Self::url("/"))
    }

    pub fn url(path: &str) -> String {
        let base = laravel::config().section::<ShopConfig>().canonical_url().to_owned();
        if path == "/" {
            format!("{base}/")
        } else {
            format!("{base}/{}", path.trim_start_matches('/'))
        }
    }
}
