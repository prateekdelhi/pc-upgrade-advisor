//! Finds the best upgrade for the money. Every option fits the motherboard already in the PC: a platform change is never offered.
use super::{catalog::{Catalog, Part}, compat::*, names::simple_key, pc::Pc, performance::*, prices::{Price, Prices, price_json, stick_name}};
use crate::models::*;
use serde_json::{Value, json};

#[derive(Clone, Default)]
pub struct Opt { pub part: &'static str, pub name: String, pub id: i64, pub patch: Patch, pub checks: Vec<Check>, pub price: Option<Price>, pub extra: Option<(String, Option<f64>)>, pub estimated: bool, pub cost: Option<f64>, pub gain: f64 }
impl Opt {
    fn json(&self) -> Value {
        json!({"part": self.part, "name": self.name, "partId": self.id, "checks": checks_json(&self.checks), "price": price_json(&self.price), "extra": self.extra.as_ref().map(|(n, a)| json!({"name": n, "amount": a.map(jnum)})), "estimated": self.estimated, "cost": self.cost.map(jnum), "gain": self.gain})
    }
}
fn first_max<T>(items: impl IntoIterator<Item = T>, key: impl Fn(&T) -> f64) -> Option<T> { let mut best: Option<(f64, T)> = None; for x in items { let k = key(&x); if best.as_ref().is_none_or(|b| k > b.0) { best = Some((k, x)); } } best.map(|b| b.1) }

pub fn options(cat: &Catalog, prices: &Prices, pc: &Pc, pr: &Profile, used: bool) -> Res<Vec<Opt>> {
    let mut out: Vec<Opt> = vec![];
    let (s, build, bs) = (pc.state(), current(pc), pc.board_specs());
    let opt = |part, p: &Part, patch, checks, name: Option<String>| Opt { part, name: name.unwrap_or(p.name.clone()), id: p.id, patch, checks, price: prices.of(p), estimated: p.estimated(), ..Default::default() };
    let generic = |c: &str, n: &str| -> Res<Option<Part>> { Ok(cat.by_key(c, &simple_key(n))?.into_iter().next()) };

    // Memory: adding to what is there is cheaper than replacing it, so offer that first
    if pc.ram_gb > 0.0 && !pc.ram_type.is_empty() && !pc.ram_type.contains("LPDDR") {
        let top = bs.some("maxRamGB").or_else(|| pc.cpu.specs().some("maxRamGB"));
        let (n, kind) = (pc.sticks.len() as f64, &pc.ram_type);
        let free = pc.slots.map_or(0.0, |x| x - n);
        let limit = top.map_or_else(|| warn(format!("Check the memory limit of your {}.", if pc.laptop { "laptop" } else { "motherboard" })), |t| ok(format!("Within the {} GB limit.", plain(t))));
        let mut offer = |modules: f64, each: f64, total: f64, note: Check, label: String| -> Res<()> {
            if let Some(p) = generic("ram", &stick_name(kind, pc.sodimm, modules, each))? && pc.ram_gb < total && top.is_none_or(|t| total <= t) && total <= pr.ram_gb.max(if n == 1.0 { pc.ram_gb * 2.0 } else { 0.0 }) {
                out.push(opt("ram", &p, Patch { ram: Some((total, 2)), ..Default::default() }, vec![note, limit.clone()], Some(label)));
            }
            Ok(())
        };
        let same = pc.sticks.first().map_or(0.0, |x| x.gb);
        if free >= 1.0 && n == 1.0 {
            let speed = pc.sticks[0].speed.map(|v| pc.sticks[0].rated.unwrap_or(v));
            offer(1.0, same, pc.ram_gb + same, ok(format!("Keep your {} GB stick and add a matching one{}.", plain(same), speed.map_or(String::new(), |v| format!(" ({} MT/s)", plain(v))))), format!("Add one {} GB {kind} stick", plain(same)))?;
        }
        if free >= 2.0 && n >= 2.0 && pc.sticks.iter().all(|x| x.gb == same) { for g in [4.0, 8.0, 16.0] { offer(2.0, g, pc.ram_gb + 2.0 * g, ok(format!("Keep your current memory and use {} free slots.", plain(free))), format!("Add 2 x {g} GB {kind}"))?; } }
        if pc.slots.is_none_or(|s| s >= 2.0) { for g in [4.0, 8.0, 16.0] { offer(2.0, g, 2.0 * g, ok("Replaces your current memory. You can sell the old sticks."), format!("{} GB {kind}{} kit (2 x {g} GB)", 2.0 * g, if pc.sodimm { " laptop" } else { "" }))?; } }
    }
    // Drive: a system drive only needs to hold what is on it now, plus room to grow
    if let Some(d) = pc.disk.as_deref().filter(|d| *d != "nvme") {
        let (v, hdd) = (&pc.scan["systemVolume"], d == "hdd");
        let filled = v["sizeGB"].as_f64().unwrap_or(0.0) - v["freeGB"].as_f64().unwrap_or(0.0);
        let size = if filled * 1.3 < 460.0 { "500 GB" } else { "1 TB" };
        for (kind, name) in [("sata", format!("SATA SSD {size} (2.5-inch)")), ("nvme", format!("NVMe SSD {size} (M.2)"))] {
            if kind == "sata" && !hdd { continue; }
            let Some(p) = generic("storage", &format!("Any {name}"))? else { continue };
            let mut c = judge(&build.with(std::slice::from_ref(&p)), "storage");
            if verdict(&c) == "bad" { continue; }
            c.push(ok(if hdd { "Put your system on it and keep your hard disk for files." } else { "Move your system to the new drive." }));
            out.push(opt("disk", &p, Patch { disk: Some(kind.into()), ..Default::default() }, c, Some(name)));
        }
    }
    let listed = |p: &Part| p.status == "active" && (p.recommend || prices.of(p).is_some());
    if let Some(now) = s.cpu.filter(|_| !pc.mobile) {
        for p in cat.scored("cpu")? {
            if p.score.unwrap() <= now * 1.1 || !listed(&p) { continue; }
            let mut c = judge(&build.with(std::slice::from_ref(&p)), "cpu");
            if verdict(&c) != "ok" { continue; } // must be confirmed for this board
            if let (Some(was), Some(new)) = (pc.cpu.specs().some("tdp"), p.specs.some("tdp")) && new > was * 1.2 { c.push(warn(format!("Uses more power than yours ({} W, now {} W). You may need a better cooler.", plain(new), plain(was)))); }
            out.push(opt("cpu", &p, Patch { cpu: p.score, ..Default::default() }, c, None));
        }
    }
    if let Some(now) = s.gpu.filter(|_| !pc.mobile && pr.suggest_gpu) {
        for p in cat.scored("gpu")? {
            if p.score.unwrap() <= now * 1.2 || !matches!(p.specs.t("kind"), "" | "desktop") || !listed(&p) { continue; }
            let c = check_gpu(pc, &p, &cards_for(cat, &p)?);
            if verdict(&c) == "bad" { continue; }
            let mut o = opt("gpu", &p, Patch { gpu: p.score, ..Default::default() }, c, None);
            if let (Some(have), Some(t)) = (pc.over("psuWatts"), p.specs.some("tdp")) {
                let need = watts_needed(pc.cpu.specs().some("tdp").unwrap_or(105.0), t);
                if need > have && let Some(w) = [450, 550, 650, 750, 850, 1000].into_iter().find(|w| f64::from(*w) >= need) && let Some(u) = generic("psu", &format!("Any {w} W ATX power supply"))? { o.extra = Some((format!("{w} W power supply"), prices.of(&u).map(|p| p.amount))); }
            }
            out.push(o);
        }
    }
    let base = value(&s, pr);
    for o in &mut out {
        o.cost = o.price.as_ref().and_then(|p| Some(p.amount + match &o.extra { Some((_, a)) => (*a)?, None => 0.0 }));
        o.gain = value(&s.with(&o.patch), pr) / base - 1.0;
    }
    out.retain(|o| used || !o.price.as_ref().is_some_and(|p| p.used));
    Ok(out)
}

/// Most performance per rupee first.
fn in_buying_order(start: &State, chosen: &[&Opt], pr: &Profile) -> Vec<Value> {
    let (mut out, mut s, mut v, mut left) = (vec![], start.clone(), value(start, pr), chosen.to_vec());
    while !left.is_empty() {
        let i = first_max(0..left.len(), |i| (value(&s.with(&left[*i].patch), pr) / v).ln() / left[*i].cost.filter(|c| *c > 0.0).unwrap_or(1.0)).unwrap();
        let o = left.remove(i);
        s = s.with(&o.patch);
        let after = value(&s, pr);
        let mut j = o.json();
        j["step"] = json!(after / v - 1.0); j["after"] = json!(after);
        out.push(j);
        v = after;
    }
    out
}
/// Drops anything that costs more without being faster.
fn undominated<'a>(l: &[&'a Opt]) -> Vec<&'a Opt> {
    l.iter().enumerate().filter(|(i, o)| !o.cost.is_some_and(|c| l.iter().enumerate().any(|(j, x)| j != *i && x.cost.is_some_and(|xc| xc <= c && (x.gain > o.gain || (x.gain == o.gain && (xc < c || j < *i))))))).map(|x| *x.1).collect()
}
/// Tries every combination and keeps those no cheaper combination can match, from nothing to the fastest.
fn plans(pc: &Pc, every: &[Opt], pr: &Profile, has_guide: bool) -> (Vec<Value>, usize) {
    let s0 = pc.state();
    let base = value(&s0, pr);
    let worth = |c: &[&Opt]| value(&c.iter().fold(s0.clone(), |s, o| s.with(&o.patch)), pr);
    let plan = |c: &[&Opt], cost: Option<f64>, v: f64| json!({"cost": cost.map(jnum), "value": v, "level": level(v), "gain": if base > 0.0 { v / base - 1.0 } else { 0.0 }, "steps": in_buying_order(&s0, c, pr)});
    let none = plan(&[], Some(0.0), base);
    let priced: Vec<&Opt> = every.iter().filter(|o| o.cost.is_some() && o.gain > 0.0).collect();
    let usable = if !priced.is_empty() || has_guide { priced.clone() } else { every.iter().collect() };
    let mut lists: Vec<Vec<&Opt>> = KINDS.iter().map(|k| undominated(&usable.iter().copied().filter(|o| o.part == *k).collect::<Vec<_>>())).collect();
    if priced.is_empty() { // no prices at all: one sensible choice per part, the smallest that reaches 70% of the best gain
        for l in &mut lists { let top = l.iter().map(|o| o.gain).fold(f64::NEG_INFINITY, f64::max); l.sort_by(|a, b| a.gain.total_cmp(&b.gain)); *l = l.iter().copied().find(|o| o.gain >= top * 0.7).into_iter().collect(); }
    }
    let mut every_combo: Vec<Vec<&Opt>> = vec![vec![]];
    for l in &lists { every_combo = every_combo.into_iter().flat_map(|c| std::iter::once(c.clone()).chain(l.iter().map(move |o| { let mut c = c.clone(); c.push(o); c })).collect::<Vec<_>>()).collect(); }
    let mut combos: Vec<(f64, f64, Vec<&Opt>)> = vec![];
    for c in every_combo.into_iter().filter(|c| !c.is_empty()) {
        let v = worth(&c);
        // Each part must earn its place
        if (0..c.len()).all(|i| { let mut r = c.clone(); r.remove(i); v / worth(&r) - 1.0 >= MIN_GAIN }) { combos.push((c.iter().map(|o| o.cost.unwrap_or(0.0)).sum(), v, c)); }
    }
    if combos.is_empty() { return (vec![none], 0); }
    if priced.is_empty() { let (_, v, c) = first_max(combos, |x| x.1).unwrap(); return (vec![none, plan(&c, None, v)], 1); }
    combos.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.total_cmp(&a.1)));
    let mut front: Vec<(f64, f64, Vec<&Opt>)> = vec![];
    for x in combos { if x.1 > front.last().map_or(base, |f| f.1) * 1.03 { front.push(x); } }
    if front.is_empty() { return (vec![none], 0); }
    // Best value = the bend of the curve: after it, each extra rupee buys clearly less
    let (tc, tv) = (front.last().unwrap().0, front.last().unwrap().1);
    let bend = |x: &(f64, f64, Vec<&Opt>)| (x.1 - base) / (tv - base) - x.0 / tc;
    let mut best = first_max(0..front.len(), |i| bend(&front[*i])).unwrap();
    if bend(&front[best]) <= 0.02 { best = first_max(0..front.len(), |i| (front[*i].1 / base).ln() / front[*i].0).unwrap(); } // no bend, price and speed rise together: most gain per rupee, not the dearest
    (std::iter::once(none).chain(front.iter().map(|(c, v, o)| plan(o, Some(*c), *v))).collect(), best + 1)
}
pub fn advise(cat: &Catalog, prices: &Prices, pc: &Pc, pr: &Profile, used: bool) -> Res<Value> {
    let (every, s) = (options(cat, prices, pc, pr, used)?, pc.state());
    let sh = shares(&s, pr);
    let slowest = first_max((0..4).filter(|i| sh[*i].is_some()), |i| sh[*i].unwrap()).map(|i| KINDS[i]);
    let (all, best) = plans(pc, &every, pr, prices.active);
    let mut unpriced: Vec<&Opt> = every.iter().filter(|o| o.price.is_none() && o.gain >= MIN_GAIN).collect();
    unpriced.sort_by(|a, b| b.gain.total_cmp(&a.gain));
    let mut j = performance(&s, pr);
    let more = json!({"slowest": slowest, "plans": all, "best": best, "options": every.iter().map(Opt::json).collect::<Vec<_>>(), "unpriced": unpriced.iter().take(5).map(|o| json!({"id": o.id, "name": o.name, "part": o.part, "gain": o.gain})).collect::<Vec<_>>(),
        "cpuStuck": !pc.mobile && s.cpu.is_some_and(|c| c > 0.0) && !every.iter().any(|o| o.part == "cpu"), "fixes": fixes(pc)});
    j.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    Ok(j)
}
fn fixes(pc: &Pc) -> Vec<String> {
    let (mut out, v, health) = (vec![], &pc.scan["systemVolume"], as_text(&pc.scan["systemDisk"]["health"]));
    if !matches!(health.to_lowercase().as_str(), "" | "healthy" | "unknown" | "ok") { out.push(format!("Your system drive reports its health as \"{health}\". Back up now and replace it first.")); }
    if let Some((r, s)) = pc.sticks.iter().find_map(|s| s.rated.zip(s.speed).filter(|(r, s)| *s < r * 0.95)) { out.push(format!("Memory runs at {} MT/s but is rated {}. Turn on XMP or EXPO in the BIOS if your board offers it.", plain(s), plain(r))); }
    if let (Some(size), Some(free)) = (v["sizeGB"].as_f64().filter(|s| *s > 0.0), v["freeGB"].as_f64()) && free / size < 0.1 { out.push(format!("Drive {} has only {} GB free. A PC slows down when its drive is nearly full.", as_text(&v["letter"]), plain(free.round()))); }
    if let Some(u) = pc.scan["ram"]["usedPct"].as_f64().filter(|u| *u >= 85.0) { out.push(format!("{}% of memory was in use during the scan. Close or remove startup apps you do not need.", plain(u.round()))); }
    out
}
