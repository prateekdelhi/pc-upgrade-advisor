//! Compatibility rules. Each rule compares two or more places in the PC; add one to RULES to add a check.
use super::{catalog::{Catalog, Part}, names::*, pc::Pc};
use crate::{models::*, re};
use serde_json::{Value, json};
use std::{collections::HashMap, rc::Rc};

/// ok = checked and fine, warn = could not be confirmed, fail = will not work
#[derive(Clone, Debug, PartialEq)]
pub struct Check { pub status: &'static str, pub text: String }
pub fn ok(t: impl Into<String>) -> Check { Check { status: "ok", text: t.into() } }
pub fn warn(t: impl Into<String>) -> Check { Check { status: "warn", text: t.into() } }
pub fn fail(t: impl Into<String>) -> Check { Check { status: "fail", text: t.into() } }
pub fn verdict(c: &[Check]) -> &'static str { if c.iter().any(|c| c.status == "fail") { "bad" } else if c.iter().any(|c| c.status == "warn") { "check" } else { "ok" } }
pub fn checks_json(c: &[Check]) -> Value { c.iter().map(|c| json!({"status": c.status, "text": c.text})).collect() }

/// `yours` = still the part that is in the PC today
pub struct Slot { pub name: String, pub key: String, pub specs: Specs, pub yours: bool }
impl Slot {
    fn its(&self, w: &str) -> String { if self.yours { format!("your {w}") } else { self.name.clone() } }
    fn cap(&self, w: &str) -> String { if self.yours { format!("Your {w}") } else { self.name.clone() } }
}
#[derive(Clone)]
pub struct Build { pub parts: HashMap<String, Rc<Slot>>, fixed: bool, laptop: bool }
/// A graphics chip and a graphics card fill the same place in the PC.
pub fn slot_of(c: &str) -> &str { if c == "gpu-card" { "gpu" } else { c } }
impl Build {
    pub fn with(&self, chosen: &[Part]) -> Build {
        let mut b = self.clone();
        for p in chosen { b.parts.insert(slot_of(&p.category).into(), Rc::new(Slot { name: p.name.clone(), key: p.key.clone(), specs: p.specs.clone(), yours: false })); }
        b
    }
    pub fn at(&self, k: &str) -> &Slot { &self.parts[k] }
}
pub fn current(pc: &Pc) -> Build {
    let (bs, cs) = (pc.board_specs(), pc.cpu.specs());
    let form = if pc.sodimm { json!("SODIMM") } else if pc.sticks.is_empty() { Value::Null } else { json!("DIMM") };
    let mine = |name: String, specs: Value, part: Option<&Part>| Rc::new(Slot { name, key: part.map_or(String::new(), |p| p.key.clone()), specs: specs.as_object().unwrap().iter().filter(|(_, v)| !v.is_null() && *v != "").map(|(k, v)| (k.clone(), v.clone())).collect(), yours: true });
    // Without a catalogue match, the processor and memory in the PC still reveal the socket and memory type
    let mut board = bs.clone();
    for (k, v) in [("socket", if bs.t("socket").is_empty() { cs.get("socket").cloned().unwrap_or_default() } else { json!(bs.t("socket")) }), ("ramType", if pc.ram_type.is_empty() { json!(bs.t("ramType")) } else { json!(pc.ram_type) }), ("ramSlots", json!(pc.slots)), ("platform", json!(pc.platform)), ("ramForm", form.clone())] { board.insert(k.into(), v); }
    let mut gpu = pc.gpu.specs().clone();
    if pc.gpu.integrated { gpu.insert("kind".into(), json!("integrated")); }
    let mut parts: HashMap<String, Rc<Slot>> = [
        ("cpu", mine(pc.cpu.name.clone(), Value::Object(cs.clone()), pc.cpu.part.as_ref())),
        ("motherboard", mine(if pc.board_label().is_empty() { "Your motherboard".into() } else { pc.board_label() }, Value::Object(board), None)),
        ("ram", mine(format!("{} GB {}", plain(pc.ram_gb), pc.ram_type), json!({"type": pc.ram_type, "totalGB": pc.ram_gb, "modules": pc.sticks.len(), "form": form}), None)),
        ("gpu", mine(pc.gpu.name.clone(), Value::Object(gpu), pc.gpu.part.as_ref())), ("psu", mine("Your power supply".into(), json!({"watts": pc.over("psuWatts")}), None)), ("case", mine("Your case".into(), json!({"maxGpuMm": pc.over("caseGpuMm")}), None))].into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    if let Some(d) = &pc.disk { parts.insert("storage".into(), mine("Your drive".into(), json!({"type": d}), None)); }
    Build { parts, fixed: pc.mobile, laptop: pc.laptop }
}
/// Processor + graphics + 100 W for the rest, with 25% headroom, rounded up to 50 W.
pub fn watts_needed(cpu: f64, gpu: f64) -> f64 { ((cpu + gpu + 100.0) * 1.25 / 50.0).ceil() * 50.0 }

/// Which generations an Intel chipset runs. The socket alone is not enough: LGA1151 and LGA1200 were split.
pub fn chipset_gens(chipset: &str) -> Option<&'static [i32]> {
    let c = clean(chipset);
    let m = re!(r"\b([bhzqwx])(\d{3})").captures(&c).or_else(|| re!(r"\b([bhzqwx])(\d\d)\b").captures(&c))?;
    let n = &m[2];
    if re!("^(6[1578]|7[57])$").is_match(n) { return Some(&[2, 3]); }
    if re!("^(1[1-7]|2[57])0$").is_match(n) { return Some(&[6, 7]); }
    if re!("^3[1-9][05]$").is_match(n) { return Some(&[8, 9]); }
    if re!("^4[1-9]0$").is_match(n) { return Some(if n == "410" || n == "460" { &[10] } else { &[10, 11] }); }
    re!("^5[1-9]0$").is_match(n).then_some(&[10, 11])
}

type Rule = fn(&Build, &str) -> Option<Check>;
/// The rule runs when one of its places is being judged.
const RULES: &[(&[&str], Rule)] = &[
    (&["cpu", "gpu", "motherboard", "psu", "case", "cooler"], |b, _| b.fixed.then(|| fail("This cannot be replaced in a laptop or compact PC."))),
    (&["cpu", "motherboard"], socket_and_generation), (&["ram", "motherboard"], memory_type), (&["ram"], memory_shape), (&["ram", "motherboard"], memory_limits), (&["storage", "motherboard"], drive_connection),
    (&["gpu"], |b, _| { let g = b.at("gpu"); (!g.yours && matches!(g.specs.t("kind"), "laptop" | "integrated")).then(|| fail("This chip is built into a laptop or processor. It is not sold as a card.")) }),
    (&["gpu", "psu", "cpu"], wattage), (&["gpu", "psu"], power_plugs), (&["gpu", "case"], card_length), (&["case", "motherboard"], board_size), (&["cooler", "cpu"], cooler_socket), (&["cooler", "case"], cooler_height)];
pub fn judge(b: &Build, place: &str) -> Vec<Check> { RULES.iter().filter(|r| r.0.contains(&place)).filter_map(|r| r.1(b, place)).collect() }

fn socket_and_generation(b: &Build, _: &str) -> Option<Check> {
    let (c, m) = (b.at("cpu"), b.at("motherboard"));
    let (cs, ms) = (socket_key(c.specs.t("socket")), socket_key(m.specs.t("socket")));
    if c.specs.t("form") == "laptop" { return Some(fail("This is a laptop processor. It is soldered, not socketed.")); }
    if cs.is_empty() || ms.is_empty() { return Some(warn("Socket is not known, so the fit cannot be confirmed.")); }
    if cs != ms { return Some(fail(format!("Socket {cs} processor does not fit the {ms} socket on {}.", m.its("motherboard")))); }
    let (info, chipset, board) = (parse_cpu(&c.key), m.specs.t("chipset"), m.specs.t("platform"));
    let platform = Some(c.specs.t("platform")).filter(|p| !p.is_empty()).or_else(|| platform_of(&c.key).map(|p| p.0)).unwrap_or("");
    if let Some(i) = info.filter(|i| i.fam == "i") && let Some(g) = chipset_gens(chipset) {
        return Some(if g.contains(&i.gen_) { ok(format!("Socket {cs} and the {chipset} chipset match. A BIOS update may be needed.")) } else { fail(format!("Same socket, but {chipset} boards do not run {}th gen processors.", i.gen_)) });
    }
    if !board.is_empty() && platform.contains('(') { return Some(if board == platform { ok(format!("Same platform ({platform}).")) } else { fail(format!("Same socket name, but a different generation: {platform} against {board}.")) }); }
    if board.is_empty() && re!("LGA(1151|1155|1200)$").is_match(&cs) { return Some(warn(format!("Socket {cs} matches, but check the board's processor list: this socket changed between generations."))); }
    Some(ok(format!("Socket {cs} matches. A BIOS update may be needed.")))
}
fn memory_type(b: &Build, _: &str) -> Option<Check> {
    let (r, m) = (b.at("ram"), b.at("motherboard"));
    let (have, need) = (r.specs.t("type"), m.specs.t("ramType"));
    if need.contains("LPDDR") && !r.yours { return Some(fail("This PC has soldered memory. It cannot be changed.")); }
    if have.is_empty() || need.is_empty() { return Some(warn("Memory type is not known. Read it on your current stick.")); }
    Some(if need.split([' ', ',', '/']).any(|n| n == have) { ok(format!("{have} matches {}.", m.its("motherboard"))) } else { fail(format!("{} takes {need}; {} is {have}.", m.cap("motherboard"), r.its("memory"))) })
}
fn memory_shape(b: &Build, _: &str) -> Option<Check> {
    let (r, m) = (&b.at("ram").specs, b.at("motherboard"));
    if r.yes("registered") { return Some(fail("Registered server memory does not work in normal PCs.")); }
    let (form, want) = (r.t("form"), if m.yours { m.specs.t("ramForm") } else { "DIMM" });
    if form.is_empty() { return None; }
    if !want.is_empty() { return (want != form).then(|| fail(format!("Your PC uses {want} sticks; this is {form}."))); }
    (b.laptop != (form == "SODIMM")).then(|| fail(if b.laptop { "Laptops use SODIMM sticks; this is full-size." } else { "This is laptop memory (SODIMM)." }))
}
fn memory_limits(b: &Build, _: &str) -> Option<Check> {
    let (r, m) = (b.at("ram"), &b.at("motherboard").specs);
    let (top, total, n) = (m.some("maxRamGB").or_else(|| b.at("cpu").specs.some("maxRamGB")), r.specs.n("totalGB").unwrap_or(0.0), r.specs.n("modules").unwrap_or(0.0));
    if let Some(s) = m.some("ramSlots").filter(|s| n > *s) { return Some(fail(format!("{} sticks, but only {} memory slots.", plain(n), plain(s)))); }
    match top { Some(t) if total > t => Some(fail(format!("{} GB is above the {} GB limit.", plain(total), plain(t)))), Some(t) => Some(ok(format!("Within the {} GB limit.", plain(t)))), None if r.yours => None, None => Some(warn(format!("Memory limit is not known. Check that {} GB is supported.", plain(total)))) }
}
fn drive_connection(b: &Build, _: &str) -> Option<Check> {
    let (d, m) = (b.parts.get("storage").filter(|d| !d.yours)?, b.at("motherboard"));
    let (form, nvme) = (d.specs.get("formFactor").map(as_text).unwrap_or_default(), d.specs.t("type") == "nvme");
    if re!(r"(?i)m\.?2").is_match(&form) || (nvme && form.is_empty()) {
        return Some(match m.specs.n(if nvme { "m2Nvme" } else { "m2Slots" }) {
            Some(0.0) => fail(format!("{} has no M.2 slot for this drive.", m.cap("motherboard"))),
            Some(n) => ok(format!("{} suitable M.2 slot{} on the motherboard{}.", plain(n), if n > 1.0 { "s" } else { "" }, if m.yours { ". Check that one is free" } else { "" })),
            None => warn("M.2 slots are not known. Check that you have a free one."),
        });
    }
    if nvme { return Some(warn(format!("Unusual shape ({form}). Check that your PC has a place for it."))); }
    if b.laptop { return Some(if form.contains("3.5") { fail("A 3.5-inch drive does not fit in a laptop.") } else { warn("Check that your laptop has a 2.5-inch bay.") }); }
    Some(ok("Connects to a normal SATA port."))
}
fn wattage(b: &Build, judged: &str) -> Option<Check> {
    let (g, w, c) = (b.at("gpu"), b.at("psu").specs.some("watts"), b.at("cpu"));
    let cpu = c.specs.some("tdp").unwrap_or(105.0);
    if judged == "cpu" && (c.yours || w.is_none()) { return None; }
    let Some(own) = (if g.specs.t("kind") == "integrated" { Some(0.0) } else { g.specs.n("tdp") }) else { return Some(warn(format!("Power use of {} is not known.", g.its("graphics")))) };
    let need = watts_needed(cpu, own);
    let Some(w) = w else { return Some(warn(format!("Needs about {} W. Set your power supply to check.", plain(need)))) };
    let (h, n) = (plain(w), plain(need));
    Some(if w >= need { ok(format!("{h} W is enough (about {n} W needed).")) } else if w >= cpu + own + 100.0 { warn(format!("{h} W leaves little headroom; about {n} W is better.")) } else { fail(format!("{h} W is too small; about {n} W is needed.")) })
}
fn power_plugs(b: &Build, _: &str) -> Option<Check> {
    let (g, p) = (&b.at("gpu").specs, b.at("psu"));
    if p.yours || (g.some("pcie8").is_none() && g.some("pcie16").is_none()) { return None; }
    if g.some("pcie16").is_some() && p.specs.some("pcie16").is_none() { return Some(warn("The card uses a 12V-2x6 plug, which this supply lacks. An adapter is needed.")); }
    Some(match (g.some("pcie8"), p.specs.some("pcie8")) { (Some(n), Some(h)) if n > h => fail(format!("The card needs {} 8-pin plugs; this supply has {}.", plain(n), plain(h))), _ => ok("Power plugs match.") })
}
fn card_length(b: &Build, _: &str) -> Option<Check> {
    let (g, case) = (b.at("gpu"), b.at("case"));
    if g.specs.t("kind") == "integrated" || (g.yours && case.yours) { return None; }
    if g.yours { return Some(warn("The length of your current graphics card is not known.")); }
    let Some(l) = g.specs.some("lengthMm") else { return Some(warn("Card length varies by model. Pick a graphics card to check it.")) };
    let Some(r) = case.specs.some("maxGpuMm") else { return Some(warn(format!("{} mm long. Set your case space to check.", plain(l)))) };
    Some(if l <= r { ok(format!("{} mm long, {} mm available.", plain(l), plain(r))) } else { fail(format!("{} mm long, but only {} mm available.", plain(l), plain(r))) })
}
fn board_size(b: &Build, _: &str) -> Option<Check> {
    let (c, m) = (b.at("case"), b.at("motherboard"));
    let (size, fits) = (m.specs.t("formFactor"), c.specs.all("boards"));
    if c.yours { return (!m.yours).then(|| warn(format!("Check that your case takes {} boards.", if size.is_empty() { "this" } else { size }))); }
    let norm = |s: &str| clean(s).chars().filter(char::is_ascii_lowercase).collect::<String>();
    if fits.is_empty() || size.is_empty() { return Some(warn("Motherboard size is not known.")); }
    Some(if fits.iter().any(|f| norm(f) == norm(size)) { ok(format!("Takes {size} boards.")) } else { fail(format!("Does not take {size} boards.")) })
}
fn cooler_socket(b: &Build, _: &str) -> Option<Check> {
    let k = b.parts.get("cooler")?;
    let (s, fits) = (socket_key(b.at("cpu").specs.t("socket")), k.specs.all("sockets").iter().map(|x| socket_key(x)).collect::<Vec<_>>());
    if s.is_empty() || fits.is_empty() { return Some(warn("Cooler sockets are not known.")); }
    let same = |x: &str| re!(r"^LGA(115[0156]|1200)$").is_match(x); // these share one mounting pattern
    Some(if fits.contains(&s) || (same(&s) && fits.iter().any(|x| same(x))) { ok(format!("Fits socket {s}.")) } else { fail(format!("Does not list socket {s}.")) })
}
fn cooler_height(b: &Build, _: &str) -> Option<Check> {
    let k = b.parts.get("cooler")?;
    if k.specs.yes("liquid") { return Some(warn(format!("Check that your case takes a {}mm radiator.", k.specs.some("radiatorMm").map_or(String::new(), |r| plain(r) + " ")))); }
    let (h, room) = (k.specs.some("heightMm"), b.at("case").specs.some("maxCoolerMm"));
    let (Some(h), Some(r)) = (h, room) else { return Some(warn(format!("{}Check the height your case allows.", h.map_or(String::new(), |h| format!("{} mm tall. ", plain(h)))))) };
    Some(if h <= r { ok(format!("{} mm tall, {} mm available.", plain(h), plain(r))) } else { fail(format!("{} mm tall, but only {} mm available.", plain(h), plain(r))) })
}

// ---- graphics advice, before a specific card is chosen ----
pub fn cards_for(cat: &Catalog, chip: &Part) -> Res<Vec<Part>> {
    let gb = chip.specs.some("vramGB");
    Ok(cat.cards(&chip.key)?.into_iter().filter(|c| gpu_key(if c.specs.t("chip").is_empty() { &c.name } else { c.specs.t("chip") }) == chip.key && (gb.is_none() || c.specs.some("vramGB").is_none_or(|v| Some(v) == gb))).collect())
}
pub fn check_gpu(pc: &Pc, chip: &Part, cards: &[Part]) -> Vec<Check> {
    if pc.mobile { return vec![fail("Graphics cannot be replaced in this type of PC.")]; }
    let power = match chip.specs.some("tdp") {
        None => warn("Power use of this chip is not in the catalogue. Check the card maker's power supply advice."),
        Some(t) => { let need = watts_needed(pc.cpu.specs().some("tdp").unwrap_or(105.0), t); let n = plain(need); match pc.over("psuWatts") { None => warn(format!("Needs about a {n} W power supply. Enter yours below to check.")), Some(h) if h >= need => ok(format!("Your {} W power supply is enough (about {n} W needed).", plain(h))), Some(h) => warn(format!("Your {} W power supply is too small. Plan for a {n} W unit as well.", plain(h))) } }
    };
    let l: Vec<f64> = cards.iter().filter_map(|c| c.specs.some("lengthMm")).collect();
    let (min, max) = (l.iter().copied().fold(f64::INFINITY, f64::min), l.iter().copied().fold(0.0, f64::max));
    let space = match pc.over("caseGpuMm") {
        _ if l.is_empty() => warn("Measure the space in your case before buying."),
        Some(r) => { let n = l.iter().filter(|x| **x <= r).count(); if n > 0 { ok(format!("{n} of {} listed cards fit your {} mm case space.", l.len(), plain(r))) } else { fail(format!("No listed card fits {} mm; the shortest is {} mm.", plain(r), plain(min))) } }
        None => warn(format!("Cards are {}-{} mm long. Measure your case.", plain(min), plain(max))),
    };
    vec![power, space]
}
