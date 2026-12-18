use std::collections::HashMap;

use serde::Serialize;

use crate::config::shop::{self, ShopConfig};
use crate::models::{BoxDetails, Drop, DropItem, Product, ProductType};
use crate::support::money;
use crate::support::spreadsheet::SpreadsheetCell;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CatalogueBox {
    pub weight_kg: u16,
    pub contents: Vec<String>,
    pub best_for: String,
    pub freezer_guidance: String,
    pub per_kg_price: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CatalogueEntry {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub product_type: ProductType,
    pub price: Option<i32>,
    pub box_details: Option<CatalogueBox>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Catalogue {
    entries: Vec<CatalogueEntry>,
}

impl Catalogue {
    pub fn new(entries: Vec<CatalogueEntry>) -> Self {
        Self { entries }
    }

    pub async fn from_database() -> laravel::Result<Self> {
        let prices: HashMap<i64, i32> = match Drop::featured().await? {
            Some(drop) => DropItem::query()
                .filter(DropItem::drop_id.eq(drop.id))
                .get()
                .await?
                .into_iter()
                .map(|item| (item.product_id, item.price))
                .collect(),
            None => HashMap::new(),
        };

        let products = Product::query()
            .order_by(Product::sort)
            .order_by(Product::id)
            .get()
            .await?;

        let entries = products
            .into_iter()
            .map(|product| {
                let price = prices.get(&product.id).copied();
                let box_details = product.box_details.map(|details: BoxDetails| {
                    let per_kg_price = price.and_then(|p| {
                        let weight = i32::from(details.weight_kg);
                        (weight > 0).then(|| p / weight)
                    });

                    CatalogueBox {
                        weight_kg: details.weight_kg,
                        contents: details.contents,
                        best_for: details.best_for,
                        freezer_guidance: details.freezer_guidance,
                        per_kg_price,
                    }
                });

                CatalogueEntry {
                    slug: product.slug,
                    name: product.name,
                    description: product.description,
                    product_type: product.product_type,
                    price,
                    box_details,
                }
            })
            .collect();

        Ok(Self { entries })
    }

    pub fn find(&self, slug: &str) -> Option<&CatalogueEntry> {
        self.entries.iter().find(|e| e.slug == slug)
    }

    pub fn boxes(&self) -> Vec<&CatalogueEntry> {
        self.of_type(ProductType::Box)
    }

    pub fn extras(&self) -> Vec<&CatalogueEntry> {
        self.of_type(ProductType::Extra)
    }

    pub fn delivery_fee(&self) -> Option<i32> {
        self.of_type(ProductType::Delivery).first().and_then(|e| e.price)
    }

    pub fn starting_box_price(&self) -> Option<i32> {
        self.boxes().into_iter().filter_map(|b| b.price).min()
    }

    fn of_type(&self, product_type: ProductType) -> Vec<&CatalogueEntry> {
        self.entries.iter().filter(|e| e.product_type == product_type).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FaqItem {
    pub question: String,
    pub answer: String,
}

pub fn faqs_for(catalogue: &Catalogue) -> Vec<FaqItem> {
    let delivery_fee_text = catalogue
        .delivery_fee()
        .map(money::format)
        .unwrap_or_else(|| "a flat fee".to_owned());

    vec![
        FaqItem {
            question: "How does ordering work?".to_owned(),
            answer: "When a drop opens, choose a 5kg or 10kg box, add any available individual cuts, select delivery or farm pickup, and complete payment securely through Stripe. If boxes are sold out, you can still order any individual cuts showing as available.".to_owned(),
        },
        FaqItem {
            question: "How much do the beef boxes cost?".to_owned(),
            answer: box_prices_answer(catalogue),
        },
        FaqItem {
            question: "What cuts are included?".to_owned(),
            answer: "Each box contains a balanced mix of primary steaks, secondary and slow-cook cuts, roast, sausages and mince. Because each animal is different, the exact cuts and individual pack weights vary while the total box weight remains the same.".to_owned(),
        },
        FaqItem {
            question: "Can I buy individual cuts?".to_owned(),
            answer: "Yes. Mince, bones, sausages, rump, porterhouse and diced chuck may be offered individually when stock is available. The order page always shows the current range and quantity remaining.".to_owned(),
        },
        FaqItem {
            question: "Where do you deliver?".to_owned(),
            answer: format!(
                "We personally deliver on {} evening (after 4pm) within about 60km of Ballarat town centre, including Ballarat and surrounding towns like Smythesdale, Buninyong, Creswick, Clunes, Beaufort, Linton and Miners Rest. Delivery is {} per order. {} is also available in {}, {}, {}.",
                shop::PICKUP_DAYS,
                delivery_fee_text,
                shop::PICKUP_LABEL,
                shop::LOCATION_LOCALITY,
                shop::PICKUP_DAYS,
                shop::PICKUP_HOURS,
            ),
        },
        FaqItem {
            question: "How is the beef raised?".to_owned(),
            answer: "Most of our Murray Grey cattle are born, raised and finished on our farm in Snake Valley. They’re raised on grass and pasture hay, and finished on hay and grain using Reid Stockfeeds’ Beef ’Em Up (sometimes with a little molasses). All of our cattle are hormone- and HGP-free.".to_owned(),
        },
        FaqItem {
            question: "How is the beef processed and packed?".to_owned(),
            answer: "We use MeatCrew in Colac, where carcases are hung and aged for 7 to 10 days before cutting. Every cut is individually vacuum-sealed, labelled and date-stamped fresh, never frozen before pickup or delivery. Check the use-by date on each pack: sealed steaks and roasts generally keep in the fridge for 7 to 14 days, mince and sausages are best cooked or frozen within 3 to 5 days, and anything you freeze straight away keeps for months.".to_owned(),
        },
        FaqItem {
            question: "What happens when a drop sells out?".to_owned(),
            answer: "We run small drops every few months when cattle are ready. Join the wait list and we’ll text you when the next drop opens. If boxes sell out while individual cuts remain, the order page stays open for those cuts until everything is gone.".to_owned(),
        },
    ]
}

fn box_prices_answer(catalogue: &Catalogue) -> String {
    let prices: Vec<String> = catalogue
        .boxes()
        .into_iter()
        .filter_map(|entry| {
            let price = entry.price?;
            let details = entry.box_details.as_ref()?;
            let per_kg = details.per_kg_price.unwrap_or(0);
            Some(format!(
                "{}kg beef boxes are {} ({})",
                details.weight_kg,
                money::format(price),
                money::per_kg(per_kg)
            ))
        })
        .collect();

    match prices.len() {
        0 => "Prices are set for each drop and shown on the order page before you pay.".to_owned(),
        1 => format!("{}.", prices[0]),
        _ => {
            let (last, head) = prices.split_last().unwrap();
            format!("{}, and {last}.", head.join(", "))
        }
    }
}

pub struct PublicPages;

impl PublicPages {
    pub const INDEXABLE: &'static [&'static str] = &[
        "/",
        "/beef-boxes",
        "/contact",
        "/delivery",
        "/faq",
        "/our-story",
        "/privacy",
        "/show-results",
    ];

    pub const NOINDEX: &'static [&'static str] = &["/order", "/thank-you"];

    pub fn sitemap_url(path: &str) -> String {
        let base = laravel::config().section::<ShopConfig>().canonical_url().to_owned();
        if path == "/" { base } else { format!("{base}{path}") }
    }
}

pub fn spreadsheet_cell_safe(value: Option<&str>) -> Option<String> {
    SpreadsheetCell::safe(value)
}

pub fn escape_markdown_text(text: Option<&str>) -> String {
    let raw = text.unwrap_or_default();
    let mut out = String::with_capacity(raw.len());

    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#039;"),
            '\\' | '`' | '*' | '_' | '{' | '}' | '[' | ']' | '(' | ')' | '+' | '-' | '.' | '!' | '|' | '~' => {
                out.push_str(&format!("&#{};", ch as u32));
            }
            other => out.push(other),
        }
    }

    out
}
