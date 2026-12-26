//! Matches a scan against the catalogue.
use super::{catalog::{Catalog, Part}, names::*, performance::State};
use crate::{models::*, re};
use serde_json::{Value, json};

#[derive(Clone, Default)]
pub struct Found { pub name: String, pub part: Option<Part>, pub score: Option<f64>, pub estimated: bool, pub integrated: bool }
static NONE: std::sync::LazyLock<Specs> = std::sync::LazyLock::new(Specs::new);
impl Found {
    pub fn specs(&self) -> &Specs { self.part.as_ref().map_or(&NONE, |p| &p.specs) }
    pub fn json(&self) -> Value { json!({"name": self.name, "partId": self.part.as_ref().map(|p| p.id), "score": self.score.map(jnum), "estimated": self.estimated}) }
}
#[derive(Clone)]
pub struct Stick { pub gb: f64, pub kind: String, pub rated: Option<f64>, pub speed: Option<f64>, pub sodimm: bool }
pub struct Pc { pub scan: Value, pub overrides: Value, pub cpu: Found, pub gpu: Found, pub board: Option<Part>, pub board_name: String, pub platform: Option<String>, pub mobile: bool, pub laptop: bool, pub ram_gb: f64, pub sticks: Vec<Stick>, pub ram_type: String, pub slots: Option<f64>, pub sodimm: bool, pub disk: Option<String> }
impl Pc {
    pub fn state(&self) -> State { State { cpu: self.cpu.score, gpu: self.gpu.score, ram_gb: self.ram_gb, sticks: self.sticks.len(), disk: self.disk.clone() } }
    pub fn board_specs(&self) -> &Specs { self.board.as_ref().map_or(&NONE, |b| &b.specs) }
    pub fn over(&self, k: &str) -> Option<f64> { self.overrides[k].as_f64().filter(|v| *v > 0.0) }
    pub fn board_label(&self) -> String { self.board.as_ref().map_or(self.board_name.clone(), |b| b.name.clone()) }
}
pub fn disk_type(d: &Value) -> Option<String> {
    if !d.is_object() { return None; }
    let t = format!("{} {} {}", as_text(&d["bus"]), as_text(&d["media"]), as_text(&d["model"])).to_lowercase();
    Some(if t.contains("nvme") { "nvme" } else if t.contains("ssd") || t.contains("solid") { "sata" } else if re!(r"hdd|\bhd\b").is_match(&t) { "hdd" } else { return None }.into())
}
fn find_cpu(cat: &Catalog, name: &str) -> Res<Found> {
    let key = cpu_key(name);
    let first = |k: &str| -> Res<Option<Part>> { Ok(cat.by_key("cpu", k)?.into_iter().next()) };
    for k in [key.clone(), re!("kf$").replace(&key, "k").into(), re!(r"(\d)f$").replace(&key, "$1").to_string()] {
        if let Some(p) = first(&k)? && let Some(s) = p.score.filter(|s| *s > 0.0) { return Ok(Found { name: name.into(), score: Some(s), estimated: p.estimated() || k != key, integrated: false, part: Some(p) }); }
    }
    let known = first(&key)?;
    if let Some(me) = parse_cpu(&key) { // nearest relative: same family and class, closest generation, then tier
        let near: Vec<(i32, f64)> = cat.scored("cpu")?.iter().filter(|p| !p.estimated()).filter_map(|p| { let q = parse_cpu(&p.key)?; (q.fam == me.fam && q.cls == me.cls && (q.gen_ - me.gen_).abs() <= 1).then_some(((q.gen_ - me.gen_).abs() * 3 + (q.tier - me.tier).abs(), p.score?)) }).collect();
        if let Some(d) = near.iter().map(|x| x.0).min().filter(|d| *d <= 4) {
            let mut s: Vec<f64> = near.iter().filter(|x| x.0 == d).map(|x| x.1).collect();
            s.sort_by(f64::total_cmp);
            return Ok(Found { name: name.into(), part: known, score: Some(s[s.len() / 2]), estimated: true, integrated: false });
        }
    }
    Ok(Found { name: name.into(), part: known, ..Default::default() })
}
pub fn find_gpu(cat: &Catalog, name: &str, vram: Option<f64>) -> Res<Found> {
    let (key, want) = (gpu_key(name), vram_in_name(name).or(vram).unwrap_or(0.0));
    let mut same = cat.by_key("gpu", &key)?;
    same.sort_by(|a, b| { let d = |p: &Part| (p.specs.n("vramGB").unwrap_or(99.0) - want).abs(); d(a).total_cmp(&d(b)) });
    let p = same.into_iter().next();
    Ok(Found { name: name.into(), score: p.as_ref().and_then(|p| p.score), estimated: p.as_ref().is_some_and(Part::estimated), integrated: p.as_ref().map_or_else(|| is_integrated(&key, name), |p| p.specs.t("kind") == "integrated"), part: p })
}
fn find_board(cat: &Catalog, brand: &str, model: &str) -> Res<Option<Part>> {
    let model = simple_key(model);
    if model.len() < 4 { return Ok(None); }
    let words: Vec<&str> = model.split(' ').collect();
    let brand: String = simple_key(brand).split(' ').next().unwrap_or("").chars().take(4).collect();
    let hits = cat.search("motherboard", &words[..words.len().min(6)].join(" "), "", 1, 200, false)?.3;
    // Every word must match exactly: "B460M-A" and "B460M-K" are different boards. The shortest name is the plainest variant.
    Ok(hits.into_iter().filter(|p| { let k = simple_key(&format!("{} {}", p.brand, p.name)); let has: Vec<&str> = k.split(' ').collect(); words.iter().all(|w| has.contains(w)) && (brand.is_empty() || has.iter().any(|h| h.starts_with(&brand))) }).min_by_key(|p| p.name.chars().count()))
}
pub fn build(cat: &Catalog, scan: Value, overrides: Value) -> Res<Pc> {
    let pick = |k: &str| -> Res<Option<Part>> { match overrides[k].as_i64() { Some(i) => cat.get(i), None => Ok(None) } };
    let fixed = |p: Part| Found { name: p.name.clone(), score: p.score, estimated: p.estimated(), integrated: p.specs.t("kind") == "integrated", part: Some(p) };
    let cpu = match pick("cpuId")? { Some(p) => fixed(p), None => find_cpu(cat, scan["cpu"]["name"].as_str().unwrap_or("Not detected"))? };
    let gpu = match pick("gpuId")? {
        Some(p) => fixed(p),
        None => {
            let mut best: Option<(f64, Found)> = None;
            for g in scan["gpus"].as_array().into_iter().flatten() {
                let name = g["name"].as_str().unwrap_or("");
                if name.is_empty() || re!(r"(?i)basic (display|render)|virtual|remote|parsec|\bidd\b|displaylink|mirror").is_match(name) { continue; }
                let f = find_gpu(cat, name, g["vramGB"].as_f64())?;
                let rank = f.score.unwrap_or(if f.integrated { 0.0 } else { 1e9 }); // an unknown add-in card still beats known integrated graphics
                if best.as_ref().is_none_or(|b| rank > b.0) { best = Some((rank, f)); }
            }
            best.map_or(Found { name: "Not detected".into(), ..Default::default() }, |b| b.1)
        }
    };
    let laptop = scan["laptop"] == true;
    let (brand, model) = (as_text(&scan["board"]["brand"]), as_text(&scan["board"]["model"]));
    let board = match pick("boardId")? { Some(b) => Some(b), None if laptop => None, None => find_board(cat, &brand, &model)? };
    let info = parse_cpu(&cpu.part.as_ref().map_or_else(|| cpu_key(&cpu.name), |p| p.key.clone()));
    let mobile = laptop || cpu.specs().t("form") == "laptop" || info.is_some_and(|i| i.cls != 'D');
    let ram = &scan["ram"];
    let sticks: Vec<Stick> = ram["sticks"].as_array().into_iter().flatten().map(|s| Stick { gb: s["gb"].as_f64().unwrap_or(0.0), kind: as_text(&s["type"]), rated: s["rated"].as_f64().filter(|v| *v > 0.0), speed: s["speed"].as_f64().filter(|v| *v > 0.0), sodimm: s["sodimm"] == true }).collect();
    let bs = board.as_ref().map(|b| b.specs.clone()).unwrap_or_default();
    let (types, total) = (cpu.specs().all("ramTypes"), sticks.iter().map(|s| s.gb).sum::<f64>());
    let ram_type = sticks.iter().map(|s| s.kind.clone()).find(|k| !k.is_empty()).unwrap_or_else(|| if !bs.t("ramType").is_empty() { bs.t("ramType").into() } else if types.len() == 1 { types[0].clone() } else { String::new() });
    Ok(Pc {
        board_name: format!("{brand} {model}").trim().into(), platform: if mobile { None } else { Some(cpu.specs().t("platform").to_string()).filter(|p| !p.is_empty()) }, mobile, laptop, ram_gb: (if total > 0.0 { total } else { ram["totalGB"].as_f64().unwrap_or(0.0) } + 0.5).floor(), ram_type,
        slots: bs.some("ramSlots").or_else(|| ram["slots"].as_f64().filter(|v| *v > 0.0)), sodimm: sticks.iter().any(|s| s.sodimm), disk: overrides["disk"].as_str().map(String::from).or_else(|| disk_type(&scan["systemDisk"])), sticks, cpu, gpu, board, scan, overrides })
}
