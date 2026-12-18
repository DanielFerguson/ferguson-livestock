use laravel::db;
use laravel::http::Redirect;
use laravel::inertia::{self, Page, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::http::middleware::marketing_response_cache;
use crate::models::{Award, AwardCategory};
use crate::support::melbourne;

#[laravel::input(fills = Award)]
#[validate(authenticated)]
pub struct AwardInput {
    pub category: AwardCategory,
    #[validate(max_length(100))]
    pub animal: Option<String>,
    #[validate(required, max_length(120))]
    pub event: String,
    #[validate(required, min_value(1900))]
    pub year: i16,
    #[validate(required, max_length(160))]
    pub title: String,
    #[serde(default)]
    pub featured: bool,
}

pub async fn index() -> laravel::Result<Page> {
    let awards = Award::results().await?;
    Ok(inertia::render(
        "admin/Awards/Index",
        props! {
            awards,
            currentYear => melbourne::current_year(),
        },
    ))
}

pub async fn store(Valid(input): Valid<AwardInput>) -> laravel::Result<Redirect> {
    let input = input.prepare(None).await?;
    create!(Award { ..input }).await?;
    saved("Award published").await
}

pub async fn update(mut award: Award, Valid(input): Valid<AwardInput>) -> laravel::Result<Redirect> {
    let input = input.prepare(Some(award.id)).await?;
    update!(award { ..input }).await?;
    saved("Award updated").await
}

pub async fn destroy(award: Award) -> laravel::Result<Redirect> {
    award.delete().await?;
    saved("Award removed").await
}

async fn saved(message: &'static str) -> laravel::Result<Redirect> {
    marketing_response_cache::clear().await?;
    inertia::flash("toast", message)?;
    Ok(redirect!(index))
}

impl AwardInput {
    async fn prepare(mut self, editing: Option<i64>) -> laravel::Result<Self> {
        if self.year > melbourne::current_year() {
            invalid!(year => "Choose this year or an earlier year.");
        }
        if self.category == AwardCategory::Animal {
            let Some(name) = self.animal.as_deref() else {
                invalid!(animal => "Enter the animal’s registered name.");
            };
            if let Some(previous) = Award::query()
                .filter(db::raw!("lower(animal) = lower({name})"))
                .order_by(Award::id)
                .first()
                .await?
            {
                self.animal = previous.animal;
            }
        } else {
            self.animal = None;
            self.featured = false;
        }

        let mut duplicate = Award::query()
            .filter(Award::category.eq(self.category) & Award::year.eq(self.year))
            .filter(db::raw!(
                "lower(event) = lower({self.event}) AND lower(title) = lower({self.title})"
            ));
        if let Some(name) = &self.animal {
            duplicate = duplicate.filter(Award::animal.eq(name));
        }
        if let Some(id) = editing {
            duplicate = duplicate.filter(Award::id.ne(id));
        }
        if duplicate.exists().await? {
            invalid!(title => "This result is already listed for that show and year.");
        }
        Ok(self)
    }
}
