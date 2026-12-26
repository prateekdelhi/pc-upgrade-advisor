//! The Upgrade builder: judges every part against this PC plus the parts already chosen.
use super::{catalog::{Catalog, Part}, compat::*, names::gpu_key, pc::Pc, performance::*, prices::{Price, Prices, price_json}};
use crate::models::*;
use serde_json::{Value, json};
use std::collections::HashMap;

pub const BUILD_CATEGORIES: [&str; 9] = ["cpu", "gpu-card", "gpu", "ram", "storage", "motherboard", "psu", "case", "cooler"];
const PAGE: usize = 24;
fn rank(v: &str) -> usize { match v { "ok" => 0, "check" => 1, _ => 2 } }

/// Finds the graphics chip a retail card is built on.
struct Chips(HashMap<(String, Option<u64>), Part>);
impl Chips {
    fn new(cat: &Catalog) -> Res<Chips> { let mut m = HashMap::new(); for c in cat.active("gpu")? { m.entry((c.key.clone(), None)).or_insert_with(|| c.clone()); if let Some(v) = c.specs.n("vramGB") { m.insert((c.key.clone(), Some(v as u64)), c); } } Ok(Chips(m)) }
    fn of(&self, card: &Part) -> Option<&Part> { let k = gpu_key(if card.specs.t("chip").is_empty() { &card.name } else { card.specs.t("chip") }); self.0.get(&(k.clone(), card.specs.n("vramGB").map(|v| v as u64))).or_else(|| self.0.get(&(k, None))) }
}
fn change(p: &Part, chips: &Chips) -> Option<Patch> {
    let (s, d) = (&p.specs, Patch::default());
    match p.category.as_str() {
        "cpu" => p.score.map(|v| Patch { cpu: Some(v), ..d }), "gpu" => p.score.map(|v| Patch { gpu: Some(v), ..d }),
        "gpu-card" => chips.of(p)?.score.map(|v| Patch { gpu: Some(v), ..d }), "ram" => s.some("totalGB").map(|g| Patch { ram: Some((g, s.some("modules").unwrap_or(1.0) as usize)), ..d }),
        "storage" => Some(s.t("type")).filter(|t| !t.is_empty()).map(|t| Patch { disk: Some(t.into()), ..d }), _ => None,
    }
}
/// A single stick is added next to the memory already there when a slot is free; anything else replaces it.
fn installed(pc: &Pc, p: &Part, new_board: bool) -> Part {
    let (mut p, n) = (p.clone(), pc.sticks.len() as f64);
    if p.category == "ram" && !new_board && p.specs.n("modules") == Some(1.0) && p.specs.t("type") == pc.ram_type && pc.slots.is_some_and(|s| s > n) && let Some(g) = p.specs.some("totalGB") {
        for (k, v) in [("totalGB", g + pc.ram_gb), ("modules", n + 1.0), ("added", g)] { p.specs.insert(k.into(), jnum(v)); }
    }
    p
}
/// ids -> parts, one per place in the PC
pub fn chosen(cat: &Catalog, ids: &[i64]) -> Res<Vec<Part>> {
    let mut out: Vec<Part> = vec![];
    for i in ids.iter().take(12) {
        let Some(p) = cat.get(*i)?.filter(|p| BUILD_CATEGORIES.contains(&p.category.as_str())) else { return bad("A chosen part no longer exists") };
        match out.iter_mut().find(|o| slot_of(&o.category) == slot_of(&p.category)) { Some(o) => *o = p, None => out.push(p) }
    }
    Ok(out)
}
pub struct Query { pub show: String, pub text: String, pub sort: String, pub min_gain: f64, pub max_price: f64, pub page: usize }
struct Item { part: Part, price: Option<Price>, recommend: bool, verdict: &'static str, checks: Vec<Check>, gain: Option<f64>, estimated: bool }

pub fn browse(cat: &Catalog, prices: &Prices, pc: &Pc, pr: &Profile, category: &str, picks: &[Part], q: &Query) -> Res<Value> {
    if !BUILD_CATEGORIES.contains(&category) { return bad("Unknown part type"); }
    let (place, chips) = (slot_of(category), Chips::new(cat)?);
    let new_board = place != "motherboard" && picks.iter().any(|p| p.category == "motherboard");
    let others: Vec<Part> = picks.iter().filter(|p| slot_of(&p.category) != place).map(|p| installed(pc, p, new_board)).collect();
    let base = current(pc).with(&others);
    let state = others.iter().filter_map(|p| change(p, &chips)).fold(pc.state(), |s, c| s.with(&c));
    let (start, words, mut items) = (value(&state, pr), q.text.to_lowercase(), vec![]);
    let words: Vec<&str> = words.split_whitespace().collect();
    for p in cat.active(category)? {
        let label = format!("{} {}", p.name, p.brand).to_lowercase();
        if !words.iter().all(|w| label.contains(w)) { continue; }
        let (fitted, price, chip) = (installed(pc, &p, new_board), prices.of(&p), if category == "gpu-card" { chips.of(&p) } else { None });
        let mut checks = judge(&base.with(std::slice::from_ref(&fitted)), place);
        if fitted.specs.contains_key("added") { checks.insert(0, ok(format!("Added to your {} GB: {} GB in total.", plain(pc.ram_gb), plain(fitted.specs.n("totalGB").unwrap())))); }
        let gain = change(&fitted, &chips).filter(|_| start > 0.0).map(|c| value(&state.with(&c), pr) / start - 1.0);
        if (q.min_gain > 0.0 && gain.is_none_or(|g| g < q.min_gain)) || (q.max_price > 0.0 && price.as_ref().is_none_or(|p| p.amount > q.max_price)) { continue; }
        items.push(Item { recommend: p.recommend || chip.is_some_and(|c| c.recommend), verdict: verdict(&checks), checks, gain, estimated: if category == "gpu-card" { chip.is_some_and(Part::estimated) } else { p.estimated() }, price, part: p });
    }
    let counts: serde_json::Map<String, Value> = ["ok", "check", "bad"].iter().map(|k| (k.to_string(), json!(items.iter().filter(|i| i.verdict == *k).count()))).collect();
    if q.show != "all" { items.retain(|i| i.verdict == q.show); }
    let (g, cost) = (|i: &Item| i.gain.unwrap_or(-9.0), |i: &Item| i.price.as_ref().map(|p| p.amount));
    let worth = |i: &Item| match (i.gain, cost(i)) { (Some(g), Some(c)) if g > 0.0 && c > 0.0 => g.ln_1p() / c, _ => 0.0 };
    let flag = |b: bool| f64::from(u8::from(b));
    items.sort_by_cached_key(|i| {
        let k = match q.sort.as_str() { "gain" => vec![-g(i)], "price" => vec![cost(i).unwrap_or(1e12)], "suggested" => vec![flag(!i.recommend), -g(i)], "name" => vec![], _ => vec![-worth(i), flag(i.price.is_none()), -g(i)] };
        // Turns numbers into integers that sort the same way
        (rank(i.verdict), k.into_iter().map(|v| { let b = (v + 0.0).to_bits() as i64; b ^ (((b >> 63) as u64) >> 1) as i64 }).collect::<Vec<_>>(), i.part.name.to_lowercase())
    });
    let (page, total) = (q.page.max(1), items.len());
    let shown: Vec<Value> = items.iter().skip((page - 1).saturating_mul(PAGE)).take(PAGE).map(|i| json!({"id": i.part.id, "category": i.part.category, "name": i.part.name, "brand": i.part.brand, "specs": i.part.specs, "score": i.part.score.map(jnum), "scoreSource": i.part.score_source, "price": price_json(&i.price), "recommend": i.recommend, "verdict": i.verdict, "checks": checks_json(&i.checks), "gain": i.gain, "estimated": i.estimated})).collect();
    Ok(json!({"counts": counts, "total": total, "page": page, "size": PAGE, "items": shown}))
}
pub fn review(cat: &Catalog, prices: &Prices, pc: &Pc, pr: &Profile, picks: &[Part]) -> Res<Value> {
    let (new_board, chips, mut state, mut items) = (picks.iter().any(|p| p.category == "motherboard"), Chips::new(cat)?, pc.state(), vec![]);
    let picks: Vec<Part> = picks.iter().map(|p| installed(pc, p, new_board)).collect();
    let build = current(pc).with(&picks);
    let (mut total, mut unpriced, mut all) = (0.0, 0, vec![]);
    for p in &picks {
        let (checks, price) = (judge(&build, slot_of(&p.category)), prices.of(p));
        let v = verdict(&checks);
        if v != "bad" && let Some(c) = change(p, &chips) { state = state.with(&c); } // a part that cannot be installed must not raise the level
        match &price { Some(p) => total += p.amount, None => unpriced += 1 }
        items.push(json!({"id": p.id, "category": p.category, "type": category(&p.category).map(|c| &c.label), "name": p.name, "price": price_json(&price), "verdict": v, "checks": checks_json(&checks)}));
        all.extend(checks);
    }
    let (a, b, g) = (value(&pc.state(), pr), value(&state, pr), &build.at("gpu").specs);
    let tdp = if g.t("kind") == "integrated" { Some(0.0) } else { g.n("tdp") };
    Ok(json!({"from": performance(&pc.state(), pr), "to": performance(&state, pr), "gain": if a > 0.0 { b / a - 1.0 } else { 0.0 }, "verdict": if items.is_empty() { None } else { Some(verdict(&all)) }, "items": items,
        "watts": tdp.filter(|_| !pc.mobile).map(|t| jnum(watts_needed(build.at("cpu").specs.some("tdp").unwrap_or(105.0), t))), "price": jnum(total), "unpriced": unpriced}))
}
