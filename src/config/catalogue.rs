use crate::models::{BoxDetails, ProductType};

#[derive(Debug, Clone, Copy)]
pub struct BundleSeed {
    pub component_slug: &'static str,
    pub units: i16,
}

#[derive(Debug, Clone, Copy)]
pub struct BoxSeed {
    pub weight_kg: u16,
    pub contents: &'static [&'static str],
    pub best_for: &'static str,
    pub freezer_guidance: &'static str,
}

impl BoxSeed {
    pub fn to_box_details(self) -> BoxDetails {
        BoxDetails {
            weight_kg: self.weight_kg,
            contents: self.contents.iter().map(|s| (*s).to_owned()).collect(),
            best_for: self.best_for.to_owned(),
            freezer_guidance: self.freezer_guidance.to_owned(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ProductSeed {
    pub slug: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub product_type: ProductType,
    pub suggested_price_cents: i32,
    pub bundle: Option<BundleSeed>,
    pub box_details: Option<BoxSeed>,
}

pub const PRODUCTS: &[ProductSeed] = &[
    ProductSeed {
        slug: "beef-box-5kg",
        name: "5kg Beef Box",
        description: "A balanced mix of steaks, slow-cook cuts, roast, sausages and mince.",
        product_type: ProductType::Box,
        suggested_price_cents: 16000,
        bundle: None,
        box_details: Some(BoxSeed {
            weight_kg: 5,
            contents: &[
                "Approximately 750g primary cuts: scotch, porterhouse, eye fillet or T-bone",
                "Approximately 1.5kg secondary cuts: rump, osso buco, schnitzel, diced beef, ribs or oyster blade",
                "Approximately 1.5kg roast",
                "Approximately 500g sausages",
                "Approximately 1kg mince",
            ],
            best_for: "Couples and smaller households",
            freezer_guidance: "Allow roughly one standard freezer drawer.",
        }),
    },
    ProductSeed {
        slug: "beef-box-10kg",
        name: "10kg Beef Box",
        description: "A larger balanced mix of steaks, slow-cook cuts, roasts, sausages and mince.",
        product_type: ProductType::Box,
        suggested_price_cents: 27500,
        bundle: Some(BundleSeed {
            component_slug: "beef-box-5kg",
            units: 2,
        }),
        box_details: Some(BoxSeed {
            weight_kg: 10,
            contents: &[
                "Approximately 1.5kg primary cuts: scotch, porterhouse, eye fillet or T-bone",
                "Approximately 3kg secondary cuts: rump, osso buco, schnitzel, diced beef, ribs or oyster blade",
                "Approximately 3kg roast",
                "Approximately 1kg sausages",
                "Approximately 2kg mince",
            ],
            best_for: "Families and regular beef eaters",
            freezer_guidance: "Allow roughly two standard freezer drawers.",
        }),
    },
    ProductSeed {
        slug: "beef-mince-500g",
        name: "500g Beef Mince",
        description: "500g pack of Murray Grey beef mince.",
        product_type: ProductType::Extra,
        suggested_price_cents: 1200,
        bundle: None,
        box_details: None,
    },
    ProductSeed {
        slug: "beef-mince-5kg",
        name: "5kg Mince Pack",
        description: "Ten 500g packs of Murray Grey beef mince, at a bulk discount.",
        product_type: ProductType::Extra,
        suggested_price_cents: 11000,
        bundle: Some(BundleSeed {
            component_slug: "beef-mince-500g",
            units: 10,
        }),
        box_details: None,
    },
    ProductSeed {
        slug: "beef-mince-10kg",
        name: "10kg Mince Pack",
        description: "Twenty 500g packs of Murray Grey beef mince, at a bulk discount.",
        product_type: ProductType::Extra,
        suggested_price_cents: 22000,
        bundle: Some(BundleSeed {
            component_slug: "beef-mince-500g",
            units: 20,
        }),
        box_details: None,
    },
    ProductSeed {
        slug: "beef-bones-2kg",
        name: "2kg Beef Bones",
        description: "Great for stock, broth or pet bones.",
        product_type: ProductType::Extra,
        suggested_price_cents: 1000,
        bundle: None,
        box_details: None,
    },
    ProductSeed {
        slug: "sausage-packs-6",
        name: "Sausage Pack (6)",
        description: "Six Murray Grey beef sausages.",
        product_type: ProductType::Extra,
        suggested_price_cents: 1200,
        bundle: None,
        box_details: None,
    },
    ProductSeed {
        slug: "rump-steak-2",
        name: "Rump Steak Pack (2)",
        description: "Two Murray Grey rump steaks.",
        product_type: ProductType::Extra,
        suggested_price_cents: 2000,
        bundle: None,
        box_details: None,
    },
    ProductSeed {
        slug: "porterhouse",
        name: "Porterhouse Steak",
        description: "Murray Grey porterhouse steak.",
        product_type: ProductType::Extra,
        suggested_price_cents: 1800,
        bundle: None,
        box_details: None,
    },
    ProductSeed {
        slug: "diced-chuck",
        name: "500g Diced Chuck",
        description: "Diced chuck steak, great for slow cooking.",
        product_type: ProductType::Extra,
        suggested_price_cents: 1300,
        bundle: None,
        box_details: None,
    },
    ProductSeed {
        slug: "delivery-fee",
        name: "Delivery",
        description: "Flat-fee evening delivery within 60km of Ballarat.",
        product_type: ProductType::Delivery,
        suggested_price_cents: 1500,
        bundle: None,
        box_details: None,
    },
];

pub fn find_seed(slug: &str) -> Option<&'static ProductSeed> {
    PRODUCTS.iter().find(|p| p.slug == slug)
}
