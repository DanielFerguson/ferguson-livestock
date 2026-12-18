use laravel::config::Section;

pub const NAME: &str = "Ferguson Livestock";
pub const TIMEZONE: &str = "Australia/Melbourne";
pub const OWNERS: [&str; 2] = ["Dan Ferguson", "Tahlia Ferguson"];
pub const EMAIL: &str = "ferguson.livestock.mg@outlook.com";

pub const PHONE_INTERNATIONAL: &str = "+61412144625";
pub const PHONE_DISPLAY: &str = "0412 144 625";

pub const LOCATION_STREET: &str = "306 Snake Valley-Chepstowe Rd";
pub const LOCATION_MAP_URL: &str = "https://www.google.com/maps/search/?api=1&query=306%20Snake%20Valley-Chepstowe%20Rd%2C%20Snake%20Valley%20VIC%203351";
pub const LOCATION_LOCALITY: &str = "Snake Valley";
pub const LOCATION_REGION: &str = "VIC";
pub const LOCATION_POSTAL_CODE: &str = "3351";
pub const LOCATION_COUNTRY: &str = "AU";
pub const LOCATION_NEARBY_CITY: &str = "Ballarat";
pub const LOCATION_PROXIMITY: &str = "about 30 minutes from Ballarat";

pub const DELIVERY_AREA_NAME: &str = "Ballarat region";
pub const DELIVERY_DESCRIPTION: &str =
    "Flat-fee personal evening delivery (after 4pm) within 60km of Ballarat town centre.";

pub const PICKUP_LABEL: &str = "Free farm pickup";
pub const PICKUP_DESCRIPTION: &str = "Free farm pickup in Snake Valley, Saturday or Sunday, 10am to 4pm.";
pub const PICKUP_HOURS: &str = "10am to 4pm";
pub const PICKUP_DAYS: &str = "Saturday or Sunday";

pub const SOCIAL_FACEBOOK: &str = "https://www.facebook.com/FergusonLivestockMG";

pub const BRAND_POSITION: &str = "Premium without pretence";
pub const BRAND_TAGLINE: &str = "Raised here. Delivered by us.";
pub const BRAND_EYEBROW: &str = "Murray Grey breeders · Snake Valley, Victoria";
pub const BRAND_HERO_DESCRIPTION: &str = "We’re Dan and Tahlia Ferguson. We raise Murray Grey cattle on our farm in Snake Valley and deliver our beef straight to locals across the Ballarat region.";
pub const BRAND_SHORT_DESCRIPTION: &str = "Farm-direct Murray Grey beef from Dan and Tahlia Ferguson’s Snake Valley farm, available for farm pickup or delivery across the Ballarat region.";
pub const BRAND_PROMISE: &str =
    "Pasture-raised Murray Grey beef from our family farm, delivered by the people who raised the cattle.";

pub const OG_IMAGE_PATH: &str = "/og-image.jpg";
pub const OG_IMAGE_ALT: &str = "Ferguson Livestock Murray Grey cattle in Snake Valley, Victoria";
pub const OG_IMAGE_WIDTH: u32 = 1200;
pub const OG_IMAGE_HEIGHT: u32 = 630;

#[derive(Debug, Clone, Copy)]
pub struct NavLink {
    pub label: &'static str,
    pub path: &'static str,
}

pub const PRIMARY_NAV: &[NavLink] = &[
    NavLink {
        label: "Beef boxes",
        path: "/beef-boxes",
    },
    NavLink {
        label: "Our story",
        path: "/our-story",
    },
    NavLink {
        label: "Delivery",
        path: "/delivery",
    },
    NavLink {
        label: "FAQ",
        path: "/faq",
    },
    NavLink {
        label: "Contact",
        path: "/contact",
    },
];

pub const INFORMATION_NAV: &[NavLink] = &[
    NavLink {
        label: "Show results",
        path: "/show-results",
    },
    NavLink {
        label: "Privacy",
        path: "/privacy",
    },
    NavLink {
        label: "Refunds",
        path: "/delivery#refunds",
    },
];

#[derive(Debug, Clone, Section)]
pub struct ShopConfig {
    #[env("SHOP_URL", default = "https://fergusonlivestock.com.au")]
    pub url: String,

    #[env("SHOP_SHORT_DOMAIN")]
    pub raw_short_domain: Option<String>,

    #[env("SHOP_ADMIN_EMAIL")]
    pub admin_email: Option<String>,

    #[env("SHOP_ADMIN_PASSWORD")]
    pub admin_password: Option<String>,

    #[env("SHOP_ADMIN_PHONE")]
    pub admin_phone: Option<String>,

    #[env("SHOP_HOLD_MINUTES", default = 15)]
    pub hold_minutes: i64,

    #[env("SHOP_DROP_POLL_MS", default = 2000)]
    pub drop_poll_ms: u64,
}

impl ShopConfig {
    pub fn canonical_url(&self) -> &str {
        self.url.trim_end_matches('/')
    }

    pub fn short_domain(&self) -> Option<String> {
        let raw = self.raw_short_domain.as_deref()?.trim();
        let stripped = raw
            .strip_prefix("https://")
            .or_else(|| raw.strip_prefix("http://"))
            .or_else(|| raw.strip_prefix("HTTPS://"))
            .or_else(|| raw.strip_prefix("HTTP://"))
            .unwrap_or(raw)
            .trim_matches('/')
            .to_ascii_lowercase();

        if stripped.is_empty() { None } else { Some(stripped) }
    }

    pub fn is_admin_email(&self, email: &str) -> bool {
        self.admin_email
            .as_deref()
            .filter(|e| !e.trim().is_empty())
            .is_some_and(|admin| admin.eq_ignore_ascii_case(email.trim()))
    }

    pub fn email(&self) -> &'static str {
        EMAIL
    }

    pub fn timezone(&self) -> &'static str {
        TIMEZONE
    }
}
