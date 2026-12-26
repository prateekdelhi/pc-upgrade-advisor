//! Prices: your own first, else the typical market price in assets/prices-inr.csv.
use super::{catalog::Part, names::{gpu_key, key_for, vram_in_name}};
use crate::{db::Db, models::{Get, jnum, plain, read_csv}};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::LazyLock};

pub struct Guide { price: f64, used: bool, date: String, source: String }
static GUIDE: LazyLock<HashMap<String, Guide>> = LazyLock::new(|| read_csv(include_str!("../../assets/prices-inr.csv")).into_iter().map(|r| (id(&r["category"], &r["name"], vram_in_name(&r["name"])), Guide { price: r["price"].parse().unwrap(), used: r["condition"] == "used", date: r["date"].clone(), source: r["source"].clone() })).collect());
fn id(category: &str, name: &str, vram: Option<f64>) -> String { format!("{category}|{}|{}", key_for(category, name), vram.filter(|v| category == "gpu" && *v > 0.0).map_or(String::new(), plain)) }
pub fn stick_name(kind: &str, laptop: bool, modules: f64, each: f64) -> String { format!("Any {kind} {}memory {} GB ({} x {} GB)", if laptop { "laptop " } else { "" }, plain(modules * each), plain(modules), plain(each)) }

#[derive(Clone, Debug)]
pub struct Price { pub amount: f64, pub own: bool, pub about: bool, pub used: bool, pub date: String, pub source: String }
impl Price { pub fn json(&self) -> Value { if self.own { json!({"amount": jnum(self.amount), "kind": "own", "about": false, "used": false}) } else { json!({"amount": jnum(self.amount), "kind": "guide", "about": self.about, "used": self.used, "date": self.date, "source": self.source}) } } }
pub struct Prices { /** the built-in guide only covers rupees */ pub active: bool }
impl Prices {
    pub fn new(db: &Db) -> Prices { Prices { active: db.setting("currency").as_str().unwrap_or("INR") == "INR" } }
    /// Second value: true when the price is for this kind of part, not this exact model.
    fn guide(&self, p: &Part) -> (Option<&'static Guide>, bool) {
        let (s, get, generic) = (&p.specs, |k: String| GUIDE.get(&k), |c: &str, n: String| GUIDE.get(&id(c, &n, None)));
        if p.category == "gpu" || p.category == "gpu-card" {
            let k = if p.category == "gpu" { p.key.clone() } else { gpu_key(if s.t("chip").is_empty() { &p.name } else { s.t("chip") }) };
            return (get(format!("gpu|{k}|{}", s.some("vramGB").map_or(String::new(), plain))).or_else(|| get(format!("gpu|{k}|"))), p.category == "gpu-card");
        }
        if let Some(g) = get(format!("{}|{}|", p.category, p.key)) { return (Some(g), false); }
        match p.category.as_str() {
            "ram" if !s.t("type").is_empty() && s.some("totalGB").is_some() && !s.yes("registered") => { let n = s.some("modules").unwrap_or(1.0); (generic("ram", stick_name(s.t("type"), s.t("form") == "SODIMM", n, s.n("totalGB").unwrap() / n)), true) }
            "storage" if s.t("type") != "hdd" => {
                let size = match s.n("capacityGB").unwrap_or(0.0) { c if (450.0..=520.0).contains(&c) => "500 GB", c if (900.0..=1050.0).contains(&c) => "1 TB", _ => return (None, true) };
                (generic("storage", if s.t("type") == "nvme" { format!("Any NVMe SSD {size} (M.2)") } else { format!("Any SATA SSD {size} (2.5-inch)") }), true)
            }
            "psu" if s.some("watts").is_some() => ([450.0, 550.0, 650.0, 750.0, 850.0].into_iter().find(|w| *w >= s.n("watts").unwrap()).and_then(|w| generic("psu", format!("Any {w} W ATX power supply"))), true),
            _ => (None, false),
        }
    }
    pub fn of(&self, p: &Part) -> Option<Price> {
        if let Some(a) = p.price { return Some(Price { amount: a, own: true, about: false, used: false, date: String::new(), source: String::new() }); }
        let (g, about) = if self.active { self.guide(p) } else { (None, false) };
        g.map(|g| Price { amount: g.price, own: false, about, used: g.used, date: g.date.clone(), source: g.source.clone() })
    }
}
pub fn price_json(p: &Option<Price>) -> Value { p.as_ref().map_or(Value::Null, Price::json) }
