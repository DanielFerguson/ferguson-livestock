use laravel::db;
use laravel::model::{BelongsTo, Draft, Faker, HasMany, Hooks, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use crate::models::{Bundle, Drop, OrderItem, Product};
use crate::support::errors::DomainError;

#[model(hooks)]
pub struct DropItem {
    pub id: i64,
    pub drop_id: i64,
    pub product_id: i64,
    pub price: i32,
    pub stripe_price_id: String,
    pub quantity: Option<i32>,
    pub available: Option<i32>,
    #[default]
    pub max_per_order: i16,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to]
    pub drop: BelongsTo<Drop>,
    #[belongs_to]
    pub product: BelongsTo<Product>,
    #[has_many]
    pub order_items: HasMany<OrderItem>,
}

impl Hooks for DropItem {
    async fn creating(draft: &mut Draft<Self>) -> laravel::Result<()> {
        if draft.get(DropItem::available).is_none()
            && let Some(Some(qty)) = draft.get(DropItem::quantity).copied()
        {
            draft.set(DropItem::available, Some(qty));
        }

        Ok(())
    }
}

impl DropItem {
    pub fn has_own_stock(&self) -> bool {
        self.quantity.is_some()
    }

    pub fn committed(&self) -> i32 {
        self.quantity.unwrap_or(0) - self.available.unwrap_or(0)
    }

    pub async fn why_it_cant_be_removed(&self) -> laravel::Result<Option<String>> {
        let committed = self.committed();

        if committed > 0 {
            return Ok(Some(format!(
                "{committed} units are held or sold. Set its stock to that number instead."
            )));
        }

        if self.order_items().exists().await?
            || OrderItem::query()
                .filter(OrderItem::stock_drop_item_id.eq(self.id))
                .exists()
                .await?
        {
            return Ok(Some(
                "It’s on past orders, so it stays on this drop. To stop selling it, set its stock to 0.".to_owned(),
            ));
        }

        let dependent_bundle_products: Vec<i64> = Bundle::query()
            .filter(Bundle::component_product_id.eq(self.product_id))
            .pluck(Bundle::product_id)
            .await?;

        if !dependent_bundle_products.is_empty()
            && let Some(dependent) = Self::query()
                .filter(Self::drop_id.eq(self.drop_id) & Self::product_id.is_in(dependent_bundle_products))
                .with(Self::product)
                .first()
                .await?
        {
            return Ok(Some(format!(
                "{} is sold from its stock. Remove {} from this drop first.",
                dependent.product.name, dependent.product.name
            )));
        }

        Ok(None)
    }

    pub async fn adjust_quantity_to(&mut self, quantity: i32) -> laravel::Result<()> {
        let item_id = self.id;

        let updated = db::transaction(async |_| {
            let current = Self::query()
                .filter(Self::id.eq(item_id))
                .lock_for_update()
                .first_or_fail()
                .await?;

            let difference = quantity - current.quantity.unwrap_or(0);

            if difference == 0 {
                return Ok(true);
            }

            let min_available = -difference;
            let now = laravel::now().timestamp();

            let rows = db::query!(
                "UPDATE drop_items SET quantity = quantity + {difference}, available = available + {difference}, updated_at = {now} WHERE id = {item_id} AND available >= {min_available}"
            )
            .update()
            .await?;

            Ok(rows == 1)
        })
        .await?;

        if !updated {
            let latest = Self::find_or_fail(item_id).await?;
            return Err(DomainError::QuantityBelowCommitted {
                committed: latest.committed(),
            }
            .into());
        }

        self.refresh().await?;

        Ok(())
    }
}

#[factory(DropItem)]
pub struct DropItemFactory;

impl DropItemFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<DropItem> {
        create!(DropItem {
            drop: Drop::factory(),
            product: Product::factory(),
            price: 16000_i32,
            stripe_price_id: format!("price_test_{}", fake.unique().alphanumeric(12)),
            quantity: Some(10_i32),
            available: Some(10_i32),
        })
    }

    pub fn without_stock(self) -> Self {
        self.state(|item, _| item.quantity(None::<i32>).available(None::<i32>))
    }
}
