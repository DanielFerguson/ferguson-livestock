pub use crate::support::catalogue::{FaqItem, faqs_for};

use crate::support::catalogue::Catalogue;

pub struct Faqs;

impl Faqs {
    pub fn for_catalogue(catalogue: &Catalogue) -> Vec<FaqItem> {
        faqs_for(catalogue)
    }
}
