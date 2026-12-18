use std::cmp::Reverse;
use std::collections::BTreeMap;

use serde::Serialize;

use crate::models::{Award, AwardCategory};

#[derive(Serialize)]
pub struct ShowResults {
    total: usize,
    years: String,
    animals: usize,
    individual: usize,
    groups: usize,
    handlers: usize,
    sections: Vec<Section>,
    highlights: Vec<Highlight>,
}

#[derive(Serialize)]
struct Section {
    name: String,
    awards: Vec<Award>,
}

#[derive(Serialize)]
struct Highlight {
    animal: String,
    event: String,
    title: String,
    years: Vec<i16>,
}

impl ShowResults {
    pub async fn load() -> laravel::Result<Self> {
        let awards = Award::results().await?;
        let total = awards.len();
        let years = match (awards.last(), awards.first()) {
            (Some(first), Some(last)) if first.year != last.year => format!("{}–{}", first.year, last.year),
            (Some(first), _) => first.year.to_string(),
            _ => String::new(),
        };

        let mut cattle = BTreeMap::<String, Vec<Award>>::new();
        let mut group = Vec::new();
        let mut handler = Vec::new();
        let highlights = highlights(&awards);

        for award in awards {
            match award.category {
                AwardCategory::Group => group.push(award),
                AwardCategory::Handler => handler.push(award),
                AwardCategory::Animal => {
                    let animal = award.animal.as_deref().expect("animal award requires a name");
                    cattle.entry(animal.to_owned()).or_default().push(award);
                }
            }
        }

        let groups = group.len();
        let handlers = handler.len();
        let animals = cattle.len();
        let mut sections: Vec<_> = cattle
            .into_iter()
            .map(|(name, awards)| Section { name, awards })
            .collect();
        sections.sort_by_key(|section| Reverse(section.awards.len()));
        for (name, awards) in [("Group awards", group), ("Handler awards", handler)] {
            if !awards.is_empty() {
                sections.push(Section {
                    name: name.to_owned(),
                    awards,
                });
            }
        }

        Ok(Self {
            total,
            years,
            animals,
            individual: total - groups - handlers,
            groups,
            handlers,
            sections,
            highlights,
        })
    }
}

fn highlights(awards: &[Award]) -> Vec<Highlight> {
    let mut featured: Vec<_> = awards.iter().filter(|award| award.featured).collect();
    featured.sort_by_key(|award| Reverse((award.year, award.id)));

    let mut highlights: Vec<Highlight> = Vec::new();
    for award in featured {
        let Some(animal) = &award.animal else { continue };
        if let Some(existing) = highlights.iter_mut().find(|h| {
            h.animal == *animal
                && h.event.eq_ignore_ascii_case(&award.event)
                && h.title.eq_ignore_ascii_case(&award.title)
        }) {
            existing.years.insert(0, award.year);
        } else if highlights.len() < 2 {
            highlights.push(Highlight {
                animal: animal.clone(),
                event: award.event.clone(),
                title: award.title.clone(),
                years: vec![award.year],
            });
        }
    }
    highlights.reverse();
    highlights
}
