use std::collections::{HashMap, HashSet};

use crate::models::Order;
use crate::support::australian_mobile;

#[derive(Clone, Debug)]
pub struct CustomerOrders {
    customers: Vec<Vec<Order>>,
    customer_of_order: HashMap<i64, usize>,
}

struct CustomerGroup {
    keys: HashSet<String>,
    positions: Vec<usize>,
}

impl CustomerOrders {
    pub async fn on_drop(drop_id: i64) -> laravel::Result<Self> {
        let orders = Order::query()
            .filter(Order::drop_id.eq(drop_id) & Order::status.is_in(Order::placed_statuses().to_vec()))
            .order_by(Order::created_at)
            .order_by(Order::id)
            .get()
            .await?;

        let mut groups: Vec<Option<CustomerGroup>> = Vec::new();

        for (position, order) in orders.iter().enumerate() {
            let mut merged_keys: HashSet<String> = order_keys(order).into_iter().collect();
            let mut merged_positions = vec![position];

            for slot in &mut groups {
                let Some(existing) = slot else {
                    continue;
                };

                if existing.keys.iter().any(|k| merged_keys.contains(k)) {
                    let old = slot.take().unwrap();
                    merged_keys.extend(old.keys);
                    merged_positions.extend(old.positions);
                }
            }

            groups.push(Some(CustomerGroup {
                keys: merged_keys,
                positions: merged_positions,
            }));
        }

        let mut customers = Vec::new();
        let mut customer_of_order = HashMap::new();

        for group in groups.into_iter().flatten() {
            let mut positions = group.positions;
            positions.sort_unstable();

            let index = customers.len();
            let mut group_orders = Vec::with_capacity(positions.len());

            for pos in positions {
                let order = orders[pos].clone();
                customer_of_order.insert(order.id, index);
                group_orders.push(order);
            }

            customers.push(group_orders);
        }

        Ok(Self {
            customers,
            customer_of_order,
        })
    }

    pub fn of(&self, order: &Order) -> Vec<Order> {
        let Some(&index) = self.customer_of_order.get(&order.id) else {
            return vec![order.clone()];
        };

        let mut list = self.customers[index].clone();
        list.sort_by_key(|other| i32::from(other.id != order.id));
        list
    }
}

fn order_keys(order: &Order) -> Vec<String> {
    let mut keys = Vec::new();

    if let Some(phone) = order.phone.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let normalized = australian_mobile::to_e164(phone).unwrap_or_else(|| phone.to_owned());
        keys.push(format!("phone:{normalized}"));
    }

    if let Some(email) = order
        .email
        .as_deref()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
    {
        keys.push(format!("email:{email}"));
    }

    if let Some(raw_name) = order.customer_name.as_deref() {
        let normalized = raw_name
            .replace(['’', '‘'], "'")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if !normalized.is_empty() {
            keys.push(format!("name:{normalized}"));
        }
    }

    keys
}
