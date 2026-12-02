use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use crate::models::{DropItem, Order, Product};

#[model]
pub struct OrderItem {
    pub id: i64,
    pub order_id: i64,
    pub drop_item_id: i64,
    pub product_id: i64,
    pub quantity: i32,
    pub unit_price: i32,
    #[default]
    pub free: bool,
    pub stock_drop_item_id: Option<i64>,
    #[default]
    pub stock_units: i32,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to]
    pub order: BelongsTo<Order>,
    #[belongs_to]
    pub drop_item: BelongsTo<DropItem>,
    #[belongs_to]
    pub product: BelongsTo<Product>,
}

impl OrderItem {
    pub fn line_total(&self) -> i32 {
        self.quantity * self.unit_price
    }
}

#[factory(OrderItem)]
pub struct OrderItemFactory;

impl OrderItemFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<OrderItem> {
        create!(OrderItem {
            order: Order::factory(),
            drop_item: DropItem::factory(),
            product: Product::factory(),
            quantity: 1_i32,
            unit_price: 16000_i32,
            stock_units: 1_i32,
        })
    }

    pub fn free_item(self) -> Self {
        self.state(|item, _| item.free(true).unit_price(0_i32))
    }
}
