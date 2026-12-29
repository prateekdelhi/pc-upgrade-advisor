//! What a motherboard takes: processors, memory, drives and cards. Facts come from the exact board in the catalogue,
//! then from the board's own firmware, then from its chipset. The last kind is typical, not certain, and is marked so.
use super::{catalog::{Catalog, Part}, names::{clean, cpu_key, parse_cpu, simple_key, socket_key}, pc::Pc, prices::{Prices, price_json}};
use crate::{health::months, hw::pci, models::*, re};
use serde_json::{Value, json};

/// (generation, date of the first BIOS files for it as YYYYMM; 0 = works from the first BIOS)
type Gens = &'static [(i32, u32)];
pub struct Chip { pub ids: &'static str, pub maker: &'static str, pub socket: &'static str, pub gens: Gens, pub ram: &'static [&'static str], pub max_gb: f64, pub slots: f64, pub mts: &'static str, pub ram_oc: bool, pub cpu_oc: bool, pub pcie: &'static str, pub m2: &'static str, pub sata: u32 }
const fn chip(ids: &'static str, maker: &'static str, socket: &'static str, gens: Gens, ram: &'static [&'static str], max_gb: f64, slots: f64, mts: &'static str, oc: (bool, bool), pcie: &'static str, m2: &'static str, sata: u32) -> Chip { Chip { ids, maker, socket, gens, ram, max_gb, slots, mts, ram_oc: oc.0, cpu_oc: oc.1, pcie, m2, sata } }
const D3: &[&str] = &["DDR3"]; const D4: &[&str] = &["DDR4"]; const D5: &[&str] = &["DDR5"]; const D45: &[&str] = &["DDR4", "DDR5"];
const NO: (bool, bool) = (false, false); const RAM: (bool, bool) = (true, false); const ALL: (bool, bool) = (true, true);
const NONE: &str = "Usually none"; const FEW: &str = "Usually none or one";
/// One line per family of chipsets. Add a line to support a new one.
pub const CHIPS: &[Chip] = &[
    chip("H61", "Intel", "LGA1155", &[(2, 0), (3, 201204)], D3, 16.0, 2.0, "1600", NO, "3.0 with a 3rd gen processor, else 2.0", NONE, 4),
    chip("H67 Q65 Q67 B65", "Intel", "LGA1155", &[(2, 0), (3, 201204)], D3, 32.0, 4.0, "1600", NO, "3.0 with a 3rd gen processor, else 2.0", NONE, 6),
    chip("P67 Z68", "Intel", "LGA1155", &[(2, 0), (3, 201204)], D3, 32.0, 4.0, "1600", ALL, "3.0 with a 3rd gen processor, else 2.0", NONE, 6),
    chip("B75 Q75 Q77 H77", "Intel", "LGA1155", &[(2, 0), (3, 0)], D3, 32.0, 4.0, "1600", NO, "3.0 with a 3rd gen processor, else 2.0", NONE, 6),
    chip("Z75 Z77", "Intel", "LGA1155", &[(2, 0), (3, 0)], D3, 32.0, 4.0, "1600", ALL, "3.0 with a 3rd gen processor, else 2.0", NONE, 6),
    chip("H81", "Intel", "LGA1150", &[(4, 0)], D3, 16.0, 2.0, "1600", NO, "2.0", NONE, 4), chip("B85 Q85 Q87 H87", "Intel", "LGA1150", &[(4, 0)], D3, 32.0, 4.0, "1600", NO, "3.0", NONE, 6),
    chip("Z87", "Intel", "LGA1150", &[(4, 0)], D3, 32.0, 4.0, "1600", ALL, "3.0", NONE, 6), chip("H97", "Intel", "LGA1150", &[(4, 0)], D3, 32.0, 4.0, "1600", NO, "3.0", FEW, 6), chip("Z97", "Intel", "LGA1150", &[(4, 0)], D3, 32.0, 4.0, "1600", ALL, "3.0", FEW, 6),
    chip("H110", "Intel", "LGA1151", &[(6, 0), (7, 201701)], D4, 32.0, 2.0, "2400", NO, "3.0", FEW, 4), chip("B150 H170 Q150 Q170", "Intel", "LGA1151", &[(6, 0), (7, 201701)], D4, 64.0, 4.0, "2400", NO, "3.0", "Usually one", 6), chip("Z170", "Intel", "LGA1151", &[(6, 0), (7, 201701)], D4, 64.0, 4.0, "2400", ALL, "3.0", "One to three", 6),
    chip("B250 H270 Q250 Q270", "Intel", "LGA1151", &[(6, 0), (7, 0)], D4, 64.0, 4.0, "2400", NO, "3.0", "One or two", 6), chip("Z270", "Intel", "LGA1151", &[(6, 0), (7, 0)], D4, 64.0, 4.0, "2400", ALL, "3.0", "Two or three", 6),
    chip("H310", "Intel", "LGA1151", &[(8, 0), (9, 201810)], D4, 64.0, 2.0, "2666", NO, "3.0", FEW, 4), chip("B360 B365 H370 Q370", "Intel", "LGA1151", &[(8, 0), (9, 201810)], D4, 128.0, 4.0, "2666", NO, "3.0", "One or two", 6), chip("Z370", "Intel", "LGA1151", &[(8, 0), (9, 201810)], D4, 128.0, 4.0, "2666", ALL, "3.0", "Two or three", 6), chip("Z390", "Intel", "LGA1151", &[(8, 0), (9, 0)], D4, 128.0, 4.0, "2666", ALL, "3.0", "Two or three", 6),
    chip("H410", "Intel", "LGA1200", &[(10, 0)], D4, 64.0, 2.0, "2666 (2933 with i7 and i9)", NO, "3.0", "Usually one", 4), chip("B460", "Intel", "LGA1200", &[(10, 0)], D4, 128.0, 4.0, "2666 (2933 with i7 and i9)", NO, "3.0", "One or two", 6),
    chip("H470 Q470", "Intel", "LGA1200", &[(10, 0), (11, 202103)], D4, 128.0, 4.0, "2933", NO, "3.0, or 4.0 with an 11th gen processor on some boards", "Two", 6), chip("Z490", "Intel", "LGA1200", &[(10, 0), (11, 202103)], D4, 128.0, 4.0, "2933", ALL, "3.0, or 4.0 with an 11th gen processor on some boards", "Two or three", 6),
    chip("H510", "Intel", "LGA1200", &[(10, 0), (11, 0)], D4, 64.0, 2.0, "3200 with 11th gen, else 2666", NO, "4.0 with an 11th gen processor, else 3.0", "Usually one", 4), chip("B560 H570", "Intel", "LGA1200", &[(10, 0), (11, 0)], D4, 128.0, 4.0, "3200 with 11th gen, else 2933", RAM, "4.0 with an 11th gen processor, else 3.0", "Two; the first only works with an 11th gen processor", 6), chip("Z590", "Intel", "LGA1200", &[(10, 0), (11, 0)], D4, 128.0, 4.0, "3200 with 11th gen, else 2933", ALL, "4.0 with an 11th gen processor, else 3.0", "Two to four; the first only works with an 11th gen processor", 6),
    chip("H610", "Intel", "LGA1700", &[(12, 0), (13, 202210), (14, 202310)], D45, 64.0, 2.0, "DDR4-3200 or DDR5-4800", NO, "4.0", "Usually one", 4), chip("B660 H670 Q670 W680", "Intel", "LGA1700", &[(12, 0), (13, 202210), (14, 202310)], D45, 128.0, 4.0, "DDR4-3200 or DDR5-4800", RAM, "4.0, or 5.0 on some boards", "Two or three", 4), chip("Z690", "Intel", "LGA1700", &[(12, 0), (13, 202210), (14, 202310)], D45, 128.0, 4.0, "DDR4-3200 or DDR5-5600", ALL, "5.0", "Three or four", 6),
    chip("B760 H770", "Intel", "LGA1700", &[(12, 0), (13, 0), (14, 202310)], D45, 128.0, 4.0, "DDR4-3200 or DDR5-5600", RAM, "4.0, or 5.0 on some boards", "Two or three", 4), chip("Z790", "Intel", "LGA1700", &[(12, 0), (13, 0), (14, 202310)], D45, 128.0, 4.0, "DDR4-3200 or DDR5-5600", ALL, "5.0", "Four or five", 6),
    chip("H810", "Intel", "LGA1851", &[(2, 0)], D5, 128.0, 2.0, "5600", NO, "5.0", "Usually one or two", 4), chip("B860 Q870", "Intel", "LGA1851", &[(2, 0)], D5, 192.0, 4.0, "5600", RAM, "5.0", "Two to four", 4), chip("Z890", "Intel", "LGA1851", &[(2, 0)], D5, 192.0, 4.0, "6400", ALL, "5.0", "Four to six", 4),
    chip("A320", "AMD", "AM4", &[(1, 0), (2, 201804), (3, 201907), (5, 202203)], D4, 32.0, 2.0, "2933 to 3200 with newer processors", RAM, "3.0", FEW, 4), chip("B350 X370", "AMD", "AM4", &[(1, 0), (2, 201804), (3, 201907), (5, 202203)], D4, 64.0, 4.0, "2933 to 3200 with newer processors", ALL, "3.0", "Usually one", 6),
    chip("B450", "AMD", "AM4", &[(2, 0), (3, 201907), (4, 202101), (5, 202101)], D4, 128.0, 4.0, "3200", ALL, "3.0", "One or two", 6), chip("X470", "AMD", "AM4", &[(1, 0), (2, 0), (3, 201907), (4, 202101), (5, 202101)], D4, 128.0, 4.0, "3200", ALL, "3.0", "Two", 6),
    chip("A520", "AMD", "AM4", &[(3, 0), (4, 0), (5, 202011)], D4, 64.0, 2.0, "3200", RAM, "3.0", "Usually one", 4), chip("B550", "AMD", "AM4", &[(3, 0), (4, 0), (5, 202011)], D4, 128.0, 4.0, "3200", ALL, "4.0 (3.0 with G processors)", "Two", 6), chip("X570", "AMD", "AM4", &[(2, 0), (3, 0), (4, 202008), (5, 202011)], D4, 128.0, 4.0, "3200", ALL, "4.0 (3.0 with G processors)", "Two or three", 8),
    chip("A620", "AMD", "AM5", &[(7, 0), (8, 202401), (9, 202408)], D5, 96.0, 2.0, "5200 to 5600", RAM, "4.0", "One or two", 4), chip("B650 X670", "AMD", "AM5", &[(7, 0), (8, 202401), (9, 202408)], D5, 192.0, 4.0, "5200 to 5600", ALL, "4.0 (5.0 on E boards)", "Two to four", 4),
    chip("B840", "AMD", "AM5", &[(7, 0), (8, 0), (9, 0)], D5, 192.0, 4.0, "5600", RAM, "4.0", "One or two", 4), chip("B850 X870", "AMD", "AM5", &[(7, 0), (8, 0), (9, 0)], D5, 192.0, 4.0, "5600", ALL, "4.0 or 5.0", "Three or four", 4),
];
/// "Intel B460 Express", "PRIME H410M-E" or "b550" -> its line in the table
pub fn find(text: &str) -> Option<(&'static Chip, String)> {
    let t = clean(text).to_uppercase();
    for m in re!(r"\b([ABHPQWXZ]\d{2,3})E?(?:[A-Z]\b|[A-Z]{2}\b|\b|[-_])").captures_iter(&t) { if let Some(c) = CHIPS.iter().find(|c| c.ids.split(' ').any(|i| i == &m[1])) { return Some((c, format!("{} {}", c.maker, &m[1]))); } }
    None
}
/// Chipset of a scanned PC: from the board's name, else from what the hardware pages read
pub fn chipset_of(scan: &Value) -> Option<String> {
    let model = scan["board"]["model"].as_str().unwrap_or("");
    let read = || scan["hw"]["tabs"].as_array()?.iter().find(|t| t["id"] == "board")?["sections"][0]["rows"].as_array()?.iter().find(|r| r[0] == "Chipset")?[1].as_str().map(String::from);
    find(model).map(|x| x.1).or_else(|| read().filter(|c| find(c).is_some())).or_else(|| pci::chipset_from_board(model))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fit { /** from the first BIOS */ Yes, /** needs a BIOS from this month or later */ Bios(u32), /** some boards only */ Maybe, No }
/// Whether a chipset runs a processor. None = not a processor this table covers.
pub fn runs(c: &Chip, key: &str) -> Option<Fit> {
    let p = parse_cpu(key).filter(|p| p.cls == 'D')?;
    let family = match c.socket { "AM4" | "AM5" => "ryzen", "LGA1851" => "ultra", _ => "i" };
    // "Core 5 120" and similar use the same dies as the 14th generation
    let gen_ = if p.fam == "core" && c.socket == "LGA1700" { 14 } else if p.fam != family { return Some(Fit::No) } else { p.gen_ };
    if family == "ryzen" {
        let old_g = re!(r"\b[23][24]00ge?$").is_match(key); // Ryzen 2200G, 2400G, 3200G and 3400G are one generation older than their number
        if old_g && matches!(c.ids, "A520" | "B550") { return Some(Fit::No); }
        if c.ids == "X570" && old_g && gen_ == 2 { return Some(Fit::No); }
        if c.ids == "B450" && gen_ == 1 { return Some(Fit::Maybe); } // left out of AMD's own list; most board makers support it
        if gen_ == 4 && matches!(c.ids, "A320" | "B350 X370") { return Some(Fit::Maybe); }
    }
    Some(match c.gens.iter().find(|g| g.0 == gen_) { Some((_, 0)) => Fit::Yes, Some((_, d)) => Fit::Bios(*d), None => Fit::No })
}
fn gen_name(c: &Chip, g: i32) -> String {
    match (c.maker, c.socket) { ("AMD", _) => format!("Ryzen {g}000"), (_, "LGA1851") => "Core Ultra 200S".into(), _ => format!("{g}{} gen Core (i3, i5, i7{}-{g}xxx)", match g { 2 => "nd", 3 => "rd", _ => "th" }, if g >= 9 { ", i9" } else { "" }) }
}
fn month(d: u32) -> String { const M: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"]; format!("{} {}", M.get((d % 100).saturating_sub(1) as usize).unwrap_or(&""), d / 100) }
/// State and explanation of one fit, using the date of the BIOS that is installed now
fn judge(f: Fit, bios: Option<u32>) -> (&'static str, String) {
    match f {
        Fit::Yes => ("ok", "Supported".into()), Fit::No => ("bad", "Not supported".into()), Fit::Maybe => ("check", "Only on some boards. Check the maker's list.".into()),
        Fit::Bios(d) => match bios { Some(b) if b >= d => ("ok", format!("Supported. Your BIOS is newer than {}.", month(d))), Some(_) => ("check", format!("Update the BIOS first: it needs one from {} or later.", month(d))), None => ("ok", format!("Needs a BIOS from {} or later", month(d))) },
    }
}

/// The scanned PC's own board, or any board or chipset by name
pub enum Target<'a> { Mine(&'a Pc), Other(&'a str) }
fn bios_date(scan: &Value) -> Option<(String, u32)> { let t = scan["hw"]["tabs"].as_array()?.iter().find(|t| t["id"] == "board")?; t["sections"].as_array()?.iter().flat_map(|s| s["rows"].as_array().into_iter().flatten()).find(|r| r[0] == "Date").and_then(|r| { let d = r[1].as_str()?; Some((d.to_string(), months(d)?)) }) }
pub fn support(cat: &Catalog, prices: &Prices, t: &Target) -> Res<Value> {
    let empty = Specs::new();
    let (pc, name, board): (Option<&Pc>, String, Option<Part>) = match t {
        Target::Mine(p) => (Some(p), p.board_label(), p.board.clone()),
        Target::Other(n) => { let key = simple_key(n); let hit = if key.len() < 4 { None } else { cat.search("motherboard", n, "", 1, 20, false)?.3.into_iter().min_by_key(|p| p.name.len()) }; (None, hit.as_ref().map_or(n.trim().to_string(), |b| b.name.clone()), hit) }
    };
    let s = board.as_ref().map_or(&empty, |b| &b.specs);
    let chipset = Some(s.t("chipset").to_string()).filter(|c| !c.is_empty()).or_else(|| pc.and_then(|p| chipset_of(&p.scan))).or_else(|| find(&name).map(|x| x.1));
    let table = chipset.as_deref().and_then(find);
    let c = table.as_ref().map(|x| x.0);
    if pc.is_none() && board.is_none() && c.is_none() { return bad(format!("\"{name}\" is not known. Type the full model, such as PRIME B460M-A, or a chipset, such as B550.")); }
    let mobile = pc.is_some_and(|p| p.mobile);
    let mine = |k: &'static str| pc.map(|_| k);
    let (typical, exact) = (chipset.as_ref().map_or("typical".to_string(), |c| format!("typical for {c}")), "from the parts catalogue");
    let socket = Some(socket_key(s.t("socket"))).filter(|x| !x.is_empty()).or_else(|| c.map(|c| c.socket.to_string())).or_else(|| pc.map(|p| socket_key(p.cpu.specs().t("socket"))).filter(|x| !x.is_empty()));
    let bios = pc.and_then(|p| bios_date(&p.scan));

    // ---- processors ----
    let gens: Vec<Value> = c.filter(|_| !mobile).map(|c| c.gens.iter().map(|(g, d)| { let (st, text) = judge(if *d == 0 { Fit::Yes } else { Fit::Bios(*d) }, bios.as_ref().map(|b| b.1)); json!({"name": gen_name(c, *g), "state": st, "text": text}) }).collect()).unwrap_or_default();
    let own = pc.map(|p| p.cpu.part.as_ref().map_or_else(|| cpu_key(&p.cpu.name), |x| x.key.clone())).unwrap_or_default();
    let platform = pc.and_then(|p| p.platform.clone());
    let mut cpus: Vec<(i32, f64, Value)> = vec![];
    if !mobile { for p in cat.active("cpu")? {
        if p.specs.t("form") == "laptop" { continue; }
        let same = socket.as_deref() == Some(socket_key(p.specs.t("socket")).as_str());
        let fit = match c { Some(c) if same => match runs(c, &p.key) { Some(f) => f, None => continue }, None if same && platform.as_deref() == Some(p.specs.t("platform")) => Fit::Yes, _ => continue };
        let (st, text) = judge(fit, bios.as_ref().map(|b| b.1));
        let g = parse_cpu(&p.key).map_or((0, 0), |i| (i.gen_, i.tier));
        cpus.push((g.0 * 10 + g.1, p.score.unwrap_or(0.0), json!({"id": p.id, "name": p.name, "state": st, "text": text, "yours": p.key == own, "score": p.score.map(jnum), "estimated": p.estimated(), "price": price_json(&prices.of(&p)), "faster": pc.and_then(|x| Some(p.score? / x.cpu.score.filter(|s| *s > 0.0)? - 1.0))})));
    } }
    cpus.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.0.cmp(&a.0)).then(as_text(&a.2["name"]).cmp(&as_text(&b.2["name"]))));

    // ---- memory ----
    let mut ram = vec![];
    let row = |v: &mut Vec<Value>, l: &str, t: Option<String>, src: &str| if let Some(t) = t.filter(|t| !t.is_empty()) && !v.iter().any(|r| r[0] == l) { v.push(json!([l, t, src])); };
    let kind = Some(s.t("ramType").to_string()).filter(|k| !k.is_empty()).or_else(|| pc.map(|p| p.ram_type.clone()).filter(|k| !k.is_empty()));
    let types: Vec<String> = kind.clone().map(|k| vec![k]).unwrap_or_else(|| c.map(|c| c.ram.iter().map(|x| x.to_string()).collect()).unwrap_or_default());
    row(&mut ram, "Type", Some(if types.len() > 1 { format!("{}: a board takes only one of them, see its box", types.join(" or ")) } else { types.concat() }), if !s.t("ramType").is_empty() { exact } else if kind.is_some() { mine("the type in your PC").unwrap_or("") } else { &typical });
    if pc.is_some_and(|p| p.sodimm) { row(&mut ram, "Shape", Some("SODIMM (laptop size)".into()), ""); }
    let firmware = pc.and_then(|p| p.scan["ram"]["slots"].as_f64());
    let slots = s.some("ramSlots").or(firmware).or(c.map(|c| c.slots));
    row(&mut ram, "Slots", slots.map(|n| pc.map_or(plain(n), |p| format!("{}, {} in use, {} free", plain(n), p.sticks.len(), plain((n - p.sticks.len() as f64).max(0.0))))), if s.some("ramSlots").is_some() { exact } else if firmware.is_some() { "reported by your board" } else { &typical });
    let limit = c.filter(|_| !mobile).map(|c| { let each = c.max_gb / c.slots; (each * slots.unwrap_or(c.slots)).min(c.max_gb) });
    let max = s.some("maxRamGB").or(limit);
    row(&mut ram, "Most memory", max.map(|m| format!("{} GB{}", plain(m), slots.map_or(String::new(), |n| format!(", up to {} GB per stick", plain((m / n).floor()))))), if s.some("maxRamGB").is_some() { exact } else { &typical });
    if let Some(c) = c.filter(|_| !mobile) {
        row(&mut ram, "Speed", Some(if c.mts.contains("DDR") { c.mts.into() } else { format!("{}-{}", types.concat(), c.mts) }), &typical);
        row(&mut ram, "XMP or EXPO profiles", Some(if c.ram_oc { "Yes, faster sticks can run at their full speed".into() } else { "No. Faster sticks work, but only at the speed above".to_string() }), &typical);
    }
    if !types.is_empty() { row(&mut ram, "Does not fit", Some(format!("{}, registered server memory{}", ["DDR3", "DDR4", "DDR5"].iter().filter(|t| !types.iter().any(|x| x.contains(*t))).copied().collect::<Vec<_>>().join(", "), if pc.is_some_and(|p| p.sodimm) { ", full-size sticks" } else { ", laptop SODIMM sticks" })), ""); }
    let mut tips: Vec<String> = vec![];
    if let Some(p) = pc && let Some(n) = slots && !p.ram_type.contains("LPDDR") {
        let (used, first) = (p.sticks.len() as f64, p.sticks.first());
        if let Some(x) = first { let same = p.sticks.iter().all(|y| y.gb == x.gb);
            if n > used && same && max.is_none_or(|m| p.ram_gb + x.gb <= m) { tips.push(format!("Cheapest step: add {} more {} GB {} stick{} like the one you have. You then have {} GB{}.", if used >= 2.0 && n - used >= 2.0 { "two" } else { "one" }, plain(x.gb), p.ram_type, if used >= 2.0 && n - used >= 2.0 { "s" } else { "" }, plain(p.ram_gb + x.gb * if used >= 2.0 && n - used >= 2.0 { 2.0 } else { 1.0 }), if used == 1.0 { " in dual channel, which is also faster" } else { "" })); }
            if n <= used { tips.push("All slots are full. To get more memory, replace the sticks with a larger pair.".into()); } }
        if let Some(m) = max && p.ram_gb < m { tips.push(format!("You have {} of {} GB possible.", plain(p.ram_gb), plain(m))); }
    }
    let mut kits: Vec<(f64, Value)> = vec![];
    if !types.is_empty() { for p in cat.active("ram")? {
        let (x, laptop) = (&p.specs, pc.is_some_and(|p| p.sodimm));
        if !types.iter().any(|t| t == x.t("type")) || x.yes("registered") || (x.t("form") == "SODIMM") != laptop || max.is_some_and(|m| x.n("totalGB").unwrap_or(1e9) > m) || slots.is_some_and(|n| x.n("modules").unwrap_or(1.0) > n) { continue; }
        let price = prices.of(&p);
        if let Some(a) = &price { kits.push((a.amount, json!({"id": p.id, "name": p.name, "price": price_json(&price)}))); }
    } }
    kits.sort_by(|a, b| a.0.total_cmp(&b.0));

    // ---- drives, cards and the rest ----
    let (mut drives, mut cards, mut rest) = (vec![], vec![], vec![]);
    row(&mut drives, "M.2 slots", s.n("m2Slots").map(plain), exact);
    row(&mut drives, "M.2 slots for NVMe", s.n("m2Nvme").map(plain), exact);
    if let Some(c) = c.filter(|_| !mobile) { row(&mut drives, "M.2 slots", Some(c.m2.into()), &typical); }
    row(&mut drives, "SATA ports", s.n("sataPorts").map(plain), exact);
    if let Some(c) = c.filter(|_| !mobile) { row(&mut drives, "SATA ports", Some(format!("Up to {}", c.sata)), &typical); }
    if let Some(c) = c.filter(|_| !mobile) {
        let old = c.ram == D3;
        row(&mut drives, "NVMe drive without an M.2 slot", Some(if old { "Works in a PCIe adapter for storage, but many of these boards cannot start the system from it. A SATA SSD is the safe choice.".into() } else { "Works in a PCIe adapter card".to_string() }), "");
        row(&mut cards, "Graphics slot", Some(format!("PCIe {}", c.pcie)), &typical);
        row(&mut cards, "Which cards fit", Some("Every PCIe graphics card works in the x16 slot, also newer ones at a slightly lower speed. The power supply and the space in the case decide.".into()), "");
        if c.pcie.starts_with("2.0") || c.pcie.starts_with("3.0") { row(&mut cards, "Avoid", Some("Cards that use only 4 lanes, such as RX 6400 and RX 6500 XT. They lose clear speed in this slot.".into()), ""); }
        row(&mut rest, "Processor overclocking", Some(if c.cpu_oc { "Yes, with unlocked processors".into() } else { "No".to_string() }), &typical);
        row(&mut rest, "Cooler", Some(match c.socket { "LGA1155" | "LGA1150" | "LGA1151" | "LGA1200" => format!("{}. Coolers for LGA1150, 1151, 1155, 1156 and 1200 all fit", c.socket), "AM4" | "AM5" => "AM4 and AM5 coolers mostly share one mount. Check the cooler's list".into(), x => format!("Needs a mount for {x}") }), "");
        let new = match c.socket { "AM4" => "Yes, with a Ryzen 2000 or newer (not 2200G, 2400G)", "AM5" | "LGA1700" | "LGA1851" | "LGA1200" => "Yes", "LGA1151" if c.gens[0].0 >= 8 => "Yes", _ => "Not officially" };
        row(&mut rest, "Windows 11", Some(new.into()), "by processor generation");
    }
    row(&mut cards, "Expansion slots", Some(s.t("pcie").into()), exact);
    for (l, k) in [("Size", "formFactor"), ("Ethernet", "ethernet"), ("Wi-Fi", "wifi")] { row(&mut rest, l, Some(s.t(k).into()), exact); }
    Ok(json!({"name": if name.is_empty() { "Your motherboard".into() } else { name }, "chipset": chipset, "socket": socket, "exact": board.is_some(), "table": c.is_some(), "mobile": mobile, "entry": c.is_some_and(|c| c.slots == 2.0 && c.ids != "H810"), "mine": pc.is_some(), "bios": bios.map(|b| b.0),
        "gens": gens, "cpus": cpus.into_iter().map(|c| c.2).collect::<Vec<_>>(), "ram": ram, "tips": tips, "kits": kits.into_iter().map(|k| k.1).take(12).collect::<Vec<_>>(), "drives": drives, "cards": cards, "rest": rest}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chipset_rules() {
        let f = |c: &str, k: &str| runs(find(c).unwrap().0, k);
        // Intel support article 000058324 and AMD's AM4 chipset page
        for c in ["Intel H410", "PRIME B460M-A"] { assert_eq!((f(c, "i5-10400"), f(c, "i5-11400")), (Some(Fit::Yes), Some(Fit::No))); }
        assert_eq!((f("Z490", "i5-11400"), f("B560M PRO", "i5-11400"), f("H81M-K", "i7-4790"), f("Z370", "i7-7700k"), f("Z270", "i7-8700k")), (Some(Fit::Bios(202103)), Some(Fit::Yes), Some(Fit::Yes), Some(Fit::No), Some(Fit::No)));
        assert_eq!((f("B550", "ryzen 5 2600"), f("B550", "ryzen 5 3400g"), f("B550", "ryzen 5 3600"), f("A520", "ryzen 7 5800x3d"), f("X570", "ryzen 5 1600"), f("X570", "ryzen 5 2400g"), f("X570", "ryzen 5 3400g")), (Some(Fit::No), Some(Fit::No), Some(Fit::Yes), Some(Fit::Bios(202011)), Some(Fit::No), Some(Fit::No), Some(Fit::Yes)));
        assert_eq!((f("B450", "ryzen 5 1600"), f("B450", "ryzen 7 5700x"), f("B350", "ryzen 7 5700x"), f("B650", "ryzen 7 9800x3d"), f("B650", "ryzen 5 5600")), (Some(Fit::Maybe), Some(Fit::Bios(202101)), Some(Fit::Bios(202203)), Some(Fit::Bios(202408)), Some(Fit::No)));
        assert_eq!((f("B760M", "i7-14700k"), f("Z890", "ultra 7 265k"), f("H610", "ultra 7 265k")), (Some(Fit::Bios(202310)), Some(Fit::Yes), Some(Fit::No)));
        assert!(find("0XHGX6").is_none() && find("Alienware").is_none());
        for c in CHIPS { assert!(c.max_gb >= 16.0 && c.slots >= 2.0 && !c.gens.is_empty()); for id in c.ids.split(' ') { assert_eq!(find(id).unwrap().1, format!("{} {id}", c.maker)); } }
        assert_eq!((judge(Fit::Bios(202103), Some(202012)).0, judge(Fit::Bios(202103), Some(202208)).0), ("check", "ok"));
    }
}
