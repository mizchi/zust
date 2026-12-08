//! A shop's API model, the way application code uses serde: many types with `#[derive(Serialize, Deserialize)]`
//! and the common attributes (rename, rename_all, default, skip_serializing_if, tag, untagged, alias, flatten-free
//! nesting), parsed from JSON text and written back. The work is the proc-macro expansion and the impls it generates.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Money {
    pub amount_cents: i64,
    pub currency: Currency,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
pub enum Currency {
    Usd,
    Eur,
    Jpy,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Address {
    pub line1: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line2: Option<String>,
    pub city: String,
    pub postal_code: String,
    #[serde(rename = "country")]
    pub country_code: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Customer {
    pub id: u64,
    pub display_name: String,
    #[serde(alias = "mail")]
    pub email: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub shipping: Address,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing: Option<Address>,
    #[serde(default)]
    pub tier: Tier,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    #[default]
    Basic,
    Silver,
    Gold,
    StaffMember,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Product {
    pub sku: String,
    pub title: String,
    pub price: Money,
    #[serde(default)]
    pub attributes: BTreeMap<String, AttrValue>,
    pub stock: Stock,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(untagged)]
pub enum AttrValue {
    Flag(bool),
    Number(f64),
    Text(String),
    List(Vec<String>),
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Stock {
    InStock { quantity: u32 },
    Backorder { days: u16 },
    Discontinued,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LineItem {
    pub sku: String,
    pub quantity: u32,
    pub unit_price: Money,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub discounts: Vec<Discount>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Discount {
    Percent(u8),
    Fixed(Money),
    BuyXGetY { buy: u32, get: u32 },
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OrderStatus {
    Pending,
    Paid,
    Shipped,
    Delivered,
    Cancelled,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Order {
    pub id: String,
    pub customer_id: u64,
    pub status: OrderStatus,
    pub items: Vec<LineItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub payment: Payment,
    #[serde(default)]
    pub events: Vec<OrderEvent>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum Payment {
    Card { last4: String, brand: CardBrand },
    BankTransfer { reference: String },
    GiftCard { code: String, remaining: Money },
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CardBrand {
    Visa,
    Mastercard,
    Amex,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OrderEvent {
    pub at: u64,
    pub status: OrderStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default)]
    pub fields: Vec<FieldError>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    NotFound,
    InvalidInput,
    OutOfStock,
    PaymentDeclined,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct FieldError {
    pub field: String,
    pub reason: String,
}

// (externally tagged, serde's default, not `#[serde(tag = "op")]`: an enum inside an internally tagged enum's variant
// (`Tier`, the `Discount`s of `items`) does not build with zustc yet (mizchi/zust#1342))
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    CreateOrder { customer_id: u64, items: Vec<LineItem> },
    CancelOrder { id: String, reason: String },
    Restock { sku: String, quantity: u32 },
    SetTier { customer_id: u64, tier: Tier },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default = "default_page_size")]
    pub page_size: u32,
    #[serde(default)]
    pub feature_flags: BTreeMap<String, bool>,
    pub tax: TaxTable,
}

fn default_page_size() -> u32 {
    25
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct TaxTable {
    pub rates: Vec<TaxRate>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct TaxRate {
    pub region: String,
    pub basis_points: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Point(pub i32, pub i32);

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Sku(pub String);

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Warehouse {
    pub name: String,
    pub location: Point,
    pub skus: Vec<Sku>,
}

const CUSTOMERS: &str = r#"[
  {"id": 1, "displayName": "Ada", "email": "ada@example.com", "tags": ["vip"],
   "shipping": {"line1": "1 Main St", "city": "Springfield", "postalCode": "11111", "country": "US"}, "tier": "gold"},
  {"id": 2, "displayName": "Grace", "mail": "grace@example.com",
   "shipping": {"line1": "2 Side Rd", "line2": "Apt 4", "city": "Shelbyville", "postalCode": "22222", "country": "US"},
   "billing": {"line1": "PO Box 9", "city": "Capital City", "postalCode": "33333", "country": "US"}},
  {"id": 3, "displayName": "Linus", "email": "linus@example.com", "tags": ["beta", "staff"],
   "shipping": {"line1": "3 Fjord Way", "city": "Helsinki", "postalCode": "00100", "country": "FI"}, "tier": "staff_member"}
]"#;

const PRODUCTS: &str = r#"[
  {"sku": "TEE-01", "title": "T-shirt", "price": {"amountCents": 1999, "currency": "USD"},
   "attributes": {"color": "red", "sizes": ["S", "M", "L"], "organic": true, "weight": 0.2},
   "stock": {"kind": "in_stock", "quantity": 40}},
  {"sku": "MUG-02", "title": "Mug", "price": {"amountCents": 1200, "currency": "EUR"},
   "stock": {"kind": "backorder", "days": 14}},
  {"sku": "CAP-03", "title": "Cap", "price": {"amountCents": 900, "currency": "JPY"},
   "attributes": {"color": "blue"}, "stock": {"kind": "discontinued"}}
]"#;

const ORDERS: &str = r#"[
  {"id": "o-100", "customerId": 1, "status": "PAID",
   "items": [{"sku": "TEE-01", "quantity": 2, "unitPrice": {"amountCents": 1999, "currency": "USD"},
              "discounts": [{"type": "percent", "value": 10}, {"type": "buy_x_get_y", "value": {"buy": 2, "get": 1}}]}],
   "payment": {"method": "card", "last4": "4242", "brand": "visa"},
   "events": [{"at": 1700000000, "status": "PENDING"}, {"at": 1700000500, "status": "PAID", "by": "stripe"}]},
  {"id": "o-101", "customerId": 2, "status": "SHIPPED", "note": "leave at door",
   "items": [{"sku": "MUG-02", "quantity": 1, "unitPrice": {"amountCents": 1200, "currency": "EUR"},
              "discounts": [{"type": "fixed", "value": {"amountCents": 200, "currency": "EUR"}}]},
             {"sku": "TEE-01", "quantity": 1, "unitPrice": {"amountCents": 1999, "currency": "USD"}}],
   "payment": {"method": "gift_card", "code": "GIFT-7", "remaining": {"amountCents": 500, "currency": "EUR"}}},
  {"id": "o-102", "customerId": 3, "status": "CANCELLED", "items": [],
   "payment": {"method": "bank_transfer", "reference": "REF-123"}}
]"#;

const COMMANDS: &str = r#"[
  {"create_order": {"customer_id": 1, "items": [{"sku": "CAP-03", "quantity": 3, "unitPrice": {"amountCents": 900, "currency": "JPY"},
                                                 "discounts": [{"type": "percent", "value": 5}]}]}},
  {"cancel_order": {"id": "o-101", "reason": "customer request"}},
  {"restock": {"sku": "MUG-02", "quantity": 25}},
  {"set_tier": {"customer_id": 2, "tier": "silver"}}
]"#;

const SETTINGS: &str = r#"{"featureFlags": {"newCheckout": true, "darkMode": false},
  "tax": {"rates": [{"region": "US-CA", "basis_points": 725}, {"region": "FI", "basis_points": 2400}]}}"#;

const WAREHOUSES: &str = r#"[{"name": "east", "location": [10, -3], "skus": ["TEE-01", "MUG-02"]},
  {"name": "west", "location": [-7, 4], "skus": ["CAP-03"]}]"#;

/// FNV-1a over the text: one number per section, so the output is short and the same as rustc's build prints
fn checksum(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn order_total(o: &Order) -> i64 {
    o.items
        .iter()
        .map(|li| {
            let gross = li.unit_price.amount_cents * li.quantity as i64;
            li.discounts.iter().fold(gross, |acc, d| match d {
                Discount::Percent(p) => acc - acc * *p as i64 / 100,
                Discount::Fixed(m) => acc - m.amount_cents,
                Discount::BuyXGetY { buy, get } => {
                    let free = li.quantity / (buy + get) * get;
                    acc - li.unit_price.amount_cents * free as i64
                }
            })
        })
        .sum()
}

fn round_trip<T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug>(name: &str, v: &T) {
    let text = serde_json::to_string(v).unwrap();
    let back: T = serde_json::from_str(&text).unwrap();
    assert_eq!(&back, v, "{name}");
    let pretty = serde_json::to_string_pretty(v).unwrap();
    println!("{name}: {} bytes, {} pretty, checksum {:016x}", text.len(), pretty.len(), checksum(&text));
}

fn main() {
    let customers: Vec<Customer> = serde_json::from_str(CUSTOMERS).unwrap();
    let products: Vec<Product> = serde_json::from_str(PRODUCTS).unwrap();
    let orders: Vec<Order> = serde_json::from_str(ORDERS).unwrap();
    let commands: Vec<Command> = serde_json::from_str(COMMANDS).unwrap();
    let settings: Settings = serde_json::from_str(SETTINGS).unwrap();
    let warehouses: Vec<Warehouse> = serde_json::from_str(WAREHOUSES).unwrap();

    for c in &customers {
        println!("customer {} {} tier={:?} tags={} billing={}", c.id, c.display_name, c.tier, c.tags.len(), c.billing.is_some());
    }
    for p in &products {
        let attrs: Vec<String> = p
            .attributes
            .iter()
            .map(|(k, v)| match v {
                AttrValue::Flag(b) => format!("{k}={b}"),
                AttrValue::Number(n) => format!("{k}={n}"),
                AttrValue::Text(t) => format!("{k}={t}"),
                AttrValue::List(l) => format!("{k}=[{}]", l.join(",")),
            })
            .collect();
        println!("product {} {:?} {:?} {}", p.sku, p.price.currency, p.stock, attrs.join(" "));
    }
    for o in &orders {
        println!("order {} {:?} items={} total={} events={}", o.id, o.status, o.items.len(), order_total(o), o.events.len());
    }
    for c in &commands {
        let line = match c {
            Command::CreateOrder { customer_id, items } => format!("create for {customer_id}: {} items", items.len()),
            Command::CancelOrder { id, reason } => format!("cancel {id}: {reason}"),
            Command::Restock { sku, quantity } => format!("restock {sku} +{quantity}"),
            Command::SetTier { customer_id, tier } => format!("tier {customer_id} -> {tier:?}"),
        };
        println!("command {line}");
    }
    println!("settings page_size={} flags={} rates={}", settings.page_size, settings.feature_flags.len(), settings.tax.rates.len());

    let page = Page { items: orders.clone(), total: 3, next_cursor: Some("o-103".to_string()) };
    let err = ApiError {
        code: ErrorCode::OutOfStock,
        message: "CAP-03 is discontinued".to_string(),
        fields: vec![FieldError { field: "items[0].sku".to_string(), reason: "discontinued".to_string() }],
    };
    round_trip("customers", &customers);
    round_trip("products", &products);
    round_trip("orders", &orders);
    round_trip("commands", &commands);
    round_trip("settings", &settings);
    round_trip("warehouses", &warehouses);
    round_trip("page", &page);
    round_trip("error", &err);

    let bad: Result<Order, _> = serde_json::from_str(r#"{"id": "x", "customerId": "not a number"}"#);
    println!("rejected: {}", bad.is_err());
    let v: serde_json::Value = serde_json::to_value(&orders[0]).unwrap();
    println!("value: status={} first sku={}", v["status"], v["items"][0]["sku"]);
    println!("done");
}
