//! Hardware detection. `snapshot()` reads this PC once, `live()` reads what changes from second to second.
pub mod cpuid;
pub mod deep;
pub mod edid;
pub mod names;
pub mod nvml;
pub mod pci;
pub mod sensors;
pub mod smbios;
pub mod spd;
#[cfg(unix)] pub mod linux;
#[cfg(windows)] pub mod win;
#[cfg(unix)] use linux as os;
#[cfg(windows)] use win as os;

use crate::models::{jnum, plain};
use serde_json::{Value, json};
#[cfg(test)] use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub struct Gpu { pub name: String, pub maker: String, pub code: Option<String>, pub vram_gb: Option<f64>, pub ids: (u16, u16, u16), pub bus: String, pub link: Option<String>, pub max_link: Option<String>, pub driver: String, pub driver_date: String, pub extra: Vec<(String, String)> }
#[derive(Clone, Debug, Default)]
pub struct Disk { pub model: String, pub media: String, pub bus: String, pub size_gb: f64, pub health: String, pub firmware: String, pub system: bool, pub temp: Option<f64>, pub extra: Vec<(String, String)> }
pub struct Net { pub name: String, pub kind: String, pub up: bool, pub mbps: Option<f64> }
#[derive(Default)]
pub struct Battery { pub percent: Option<f64>, pub state: String, pub health_pct: Option<f64>, pub cycles: Option<f64> }
pub struct Volume { pub letter: String, pub size_gb: f64, pub free_gb: f64 }
pub struct Snapshot {
    pub host: String, pub os: String, pub kernel: String, pub uptime_h: Option<f64>, pub laptop: bool, pub cpu: cpuid::Cpu, pub smbios: smbios::Smbios, pub gpus: Vec<Gpu>, pub disks: Vec<Disk>, pub volume: Option<Volume>, pub total_gb: f64, pub used_pct: Option<f64>,
    pub lpc: Option<(u16, u16)>, pub nets: Vec<Net>, pub screens: Vec<edid::Screen>, pub battery: Option<Battery>, pub secure_boot: Option<bool>, pub tpm: Option<String>, pub notes: Vec<String>,
}

pub fn is_laptop(chassis: u8) -> bool { matches!(chassis, 8 | 9 | 10 | 11 | 14 | 30 | 31 | 32) }
/// (GT/s per lane, lanes) -> "PCIe 4.0 x16"
pub fn link(speed: Option<f64>, width: Option<u32>) -> Option<String> {
    let g = match speed? { s if s < 3.0 => "1.0", s if s < 6.0 => "2.0", s if s < 9.0 => "3.0", s if s < 17.0 => "4.0", s if s < 33.0 => "5.0", _ => "6.0" };
    width.filter(|w| (1..=32).contains(w)).map(|w| format!("PCIe {g} x{w}"))
}
impl Disk {
    /// NVMe health page: warning flags, temperature, wear, hours and data written
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    fn health_log(&mut self, p: &[u8]) {
        if p.len() < 144 { return; }
        let n = |o: usize| u64::from_le_bytes(p[o..o + 8].try_into().unwrap()) as f64;
        self.health = if p[0] & 0x1D != 0 { "Warning" } else { "Healthy" }.into();
        let k = f64::from(u16::from(p[1]) | u16::from(p[2]) << 8) - 273.0;
        self.temp = Some(k).filter(|t| (-20.0..130.0).contains(t));
        self.extra.extend([("Life used".into(), format!("{}%", p[5])), ("Spare blocks left".into(), format!("{}%", p[3])), ("Data written".into(), format!("{:.1} TB", n(48) * 512_000.0 / 1e12)), ("Data read".into(), format!("{:.1} TB", n(32) * 512_000.0 / 1e12)), ("Power-on time".into(), format!("{:.0} hours", n(128))), ("Unsafe shutdowns".into(), format!("{:.0}", n(144.min(p.len() - 8))))]);
    }
}

impl Disk {
    /// SMART attributes of SATA drives: 12 bytes each, from byte 2
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    fn smart(&mut self, failing: bool, p: &[u8]) {
        let raw = |id: u8| p.get(2..362)?.chunks(12).find(|a| a[0] == id).map(|a| (f64::from(a[3]), u32::from_le_bytes([a[5], a[6], a[7], a[8]])));
        let bad: u32 = [5u8, 197, 198].iter().filter_map(|i| raw(*i)).map(|x| x.1).sum();
        self.health = if failing { "Failing" } else if bad > 0 { "Warning" } else { "Healthy" }.into();
        self.temp = [194u8, 190].iter().find_map(|i| raw(*i)).map(|x| f64::from(x.1 & 0xFF)).filter(|t| (1.0..100.0).contains(t));
        for (id, label, unit) in [(5u8, "Reallocated sectors", ""), (197, "Pending sectors", ""), (198, "Unreadable sectors", ""), (199, "Cable errors", ""), (9, "Power-on time", " hours")] { if let Some(x) = raw(id) { self.extra.push((label.into(), format!("{}{unit}", if id == 9 { x.1 & 0xFF_FFFF } else { x.1 }))); } }
        if self.media == "SSD" && let Some(x) = [177u8, 231, 202, 233].iter().find_map(|i| raw(*i)).filter(|x| x.0 <= 100.0) { self.extra.push(("Life used".into(), format!("{}%", 100.0 - x.0))); }
    }
}

pub fn snapshot() -> Result<Snapshot, String> {
    let s = { #[cfg(unix)] { linux::snapshot(std::path::Path::new("/")) } #[cfg(windows)] { win::snapshot() } }?;
    if s.cpu.name.is_empty() { return Err("the processor name could not be read".into()); }
    Ok(s)
}
pub use os::open_page;

/// The compact form the upgrade advisor works with
pub fn scan(s: &Snapshot) -> Value {
    let d = s.disks.iter().find(|d| d.system);
    let sticks: Vec<Value> = s.smbios.sticks.iter().map(|x| json!({"gb": jnum((x.gb * 10.0).round() / 10.0), "type": x.kind, "rated": x.rated, "speed": x.configured, "sodimm": x.form == "SODIMM"})).collect();
    json!({
        "scannedAt": crate::models::now(), "host": s.host, "os": s.os, "laptop": s.laptop, "board": {"brand": s.smbios.board_maker, "model": s.smbios.board_model},
        "cpu": {"name": s.cpu.name, "cores": s.cpu.cores, "threads": s.cpu.threads}, "gpus": s.gpus.iter().map(|g| json!({"name": g.name, "vramGB": g.vram_gb.map(jnum)})).collect::<Vec<_>>(),
        "ram": {"totalGB": jnum(s.total_gb), "usedPct": s.used_pct.map(jnum), "slots": if s.smbios.slot_count > 0 { json!(s.smbios.slot_count) } else { Value::Null }, "sticks": sticks},
        "systemDisk": d.map(|d| json!({"model": d.model, "media": d.media, "bus": d.bus, "health": d.health, "sizeGB": jnum(d.size_gb)})), "systemVolume": s.volume.as_ref().map(|v| json!({"letter": v.letter, "sizeGB": jnum(v.size_gb), "freeGB": jnum(v.free_gb)})),
        "notes": s.notes, "hw": sheet(s)})
}

// ---- the detail pages ----
/// Rows of one box on a page. The third value says where a fact comes from when it was not read from the hardware.
#[derive(Default)]
pub struct Rows(Vec<Value>);
impl Rows {
    pub fn add(&mut self, label: &str, value: impl ToString) -> &mut Self { let v = value.to_string(); if !v.trim().is_empty() { self.0.push(json!([label, v.trim()])); } self }
    pub fn opt(&mut self, label: &str, value: Option<impl ToString>) -> &mut Self { if let Some(v) = value { self.add(label, v); } self }
    pub fn from(&mut self, label: &str, value: impl ToString, source: &str) -> &mut Self { self.0.push(json!([label, value.to_string(), source])); self }
    fn done(self, title: &str) -> Value { json!({"title": title, "rows": self.0}) }
}
fn size(kb: u32) -> String { if kb >= 1024 { format!("{} MB", plain(f64::from(kb) / 1024.0)) } else { format!("{kb} KB") } }
fn table(title: &str, head: &[&str], rows: Vec<Vec<String>>) -> Value { json!({"title": title, "table": {"head": head, "rows": rows}}) }
fn yes(b: bool) -> &'static str { if b { "Yes" } else { "No" } }

fn cpu_tab(s: &Snapshot) -> Value {
    let (c, mut r) = (&s.cpu, Rows::default());
    let code = names::cpu_codename(c);
    r.add("Name", &c.name).opt("Code name", code.map(|x| x.0)).opt("Socket", names::socket(s.smbios.cpu_upgrade).map(String::from).or_else(|| regex::Regex::new(r"(?i)(LGA ?\d{4}|AM[45]|BGA ?\d{4})").unwrap().find(&s.smbios.cpu_socket).map(|m| m.as_str().replace(' ', ""))))
        .opt("Process", code.map(|x| x.1)).opt("Power (TDP)", tdp_from_cpu());
    r.add("Cores", if c.e_cores > 0 { format!("{} ({} performance + {} efficiency)", c.cores, c.p_cores, c.e_cores) } else { c.cores.to_string() }).add("Threads", c.threads);
    let mut clocks = Rows::default();
    clocks.add("Rated clock", format!("{:.0} MHz", c.base_mhz.unwrap_or_else(cpuid::tsc_mhz))).opt("Highest clock", c.max_mhz.map(|m| format!("{m:.0} MHz"))).add("Bus clock", format!("{:.0} MHz", c.bus_mhz.unwrap_or(100.0)));
    if let Some((lo, hi)) = multipliers() { clocks.add("Multiplier range", format!("x{lo} to x{hi}")); }
    if let Some((a, b)) = power_limits() { clocks.add("Power limits", format!("{a:.0} W sustained, {b:.0} W short")); }
    let mut id = Rows::default();
    id.add("Maker", &c.vendor).add("Family", format!("{:X}", c.family)).add("Model", format!("{:X}", c.model)).add("Stepping", format!("{:X}", c.stepping)).add("CPUID", format!("{:08X}", c.signature)).opt("Microcode", microcode()).add("Instructions", c.features.join(", "));
    json!({"id": "cpu", "label": "CPU", "sections": [r.done("Processor"), clocks.done("Clocks and limits"), id.done("Identification")]})
}
fn tdp_from_cpu() -> Option<String> { let d = deep::get(); let (u, p) = (d.msr(first_cpu(), 0x606)?, d.msr(first_cpu(), 0x614)?); let w = (p & 0x7FFF) as f64 / f64::from(1u32 << (u & 0xF)); (cpuid::leaf(0, 0).ebx == 0x756E_6547 && w > 0.0).then(|| format!("{w:.0} W")) }
fn power_limits() -> Option<(f64, f64)> { if cpuid::leaf(0, 0).ebx != 0x756E_6547 { return None; } let d = deep::get(); let (u, p) = (d.msr(first_cpu(), 0x606)?, d.msr(first_cpu(), 0x610)?); let k = f64::from(1u32 << (u & 0xF)); let f = |v: u64| (v & 0x7FFF) as f64 / k; (f(p) > 0.0).then(|| (f(p), f(p >> 32))) }
fn multipliers() -> Option<(u64, u64)> { if cpuid::leaf(0, 0).ebx != 0x756E_6547 { return None; } let d = deep::get(); let v = d.msr(first_cpu(), 0xCE)?; let top = d.msr(first_cpu(), 0x1AD).map_or(0, |t| t & 0xFF).max(v >> 8 & 0xFF); Some((v >> 40 & 0xFF, top)).filter(|x| x.0 > 0 && x.1 > x.0) }
fn microcode() -> Option<String> { #[cfg(unix)] { linux::read("/proc/cpuinfo").lines().find_map(|l| l.strip_prefix("microcode")?.split(':').nth(1).map(|v| v.trim().to_string())) } #[cfg(windows)] { None } }
fn first_cpu() -> usize { cpuid::allowed().first().copied().unwrap_or(0) }

fn cache_tab(s: &Snapshot) -> Value {
    let rows = s.cpu.caches.iter().map(|(core, c, n)| vec![
        format!("L{}{}{}", c.level, match c.kind { "Data" => " data", "Instruction" => " instructions", _ => "" }, match core.as_str() { "P" => " (performance cores)", "E" => " (efficiency cores)", _ => "" }),
        if *n > 1 { format!("{n} x {}", size(c.kb)) } else { size(c.kb) }, size(c.kb * *n as u32), if c.ways > 1024 { "fully associative".into() } else { format!("{}-way", c.ways) }, format!("{} bytes", c.line), c.sets.to_string()]).collect();
    let total = |l: u32| { let kb: u32 = s.cpu.caches.iter().filter(|c| c.1.level == l).map(|c| c.1.kb * c.2 as u32).sum(); (kb > 0).then(|| size(kb)) };
    let mut r = Rows::default();
    r.opt("L1 total", total(1)).opt("L2 total", total(2)).opt("L3 total", total(3));
    json!({"id": "cache", "label": "Caches", "sections": [r.done("Totals"), table("Layout", &["Cache", "Size", "Total", "Associativity", "Line", "Sets"], rows)]})
}
pub fn chipset(s: &Snapshot) -> Option<String> { pci::chipset_from_board(&s.smbios.board_model).or_else(|| s.lpc.and_then(|(v, d)| pci::chipset(v, d))) }
fn board_tab(s: &Snapshot) -> Value {
    let (b, mut r, mut bios, mut g) = (&s.smbios, Rows::default(), Rows::default(), Rows::default());
    r.add("Manufacturer", &b.board_maker).add("Model", &b.board_model).add("Revision", &b.board_version).opt("Chipset", chipset(s)).add("System", format!("{} {}", b.system_maker, b.system_model));
    bios.add("Maker", &b.bios_vendor).add("Version", &b.bios_version).add("Date", &b.bios_date).add("Start mode", if b.uefi { "UEFI" } else { "" }).add("SMBIOS version", &b.version);
    for x in s.gpus.iter().filter(|x| x.max_link.is_some() || x.link.is_some()) { g.opt(&format!("{} now", x.name), x.link.clone()).opt(&format!("{} highest", x.name), x.max_link.clone()); }
    if !g.0.is_empty() { g.add("Note", "The link slows down when the card is idle and speeds up under load."); }
    let slots: Vec<Vec<String>> = b.slots.iter().map(|x| vec![x.name.clone(), x.kind.clone(), if x.used { "In use" } else { "Free" }.into()]).collect();
    let mut sections = vec![r.done("Motherboard"), bios.done("BIOS"), g.done("Graphics interface")];
    if !slots.is_empty() { sections.push(table("Expansion slots", &["Slot", "Type", "State"], slots)); }
    json!({"id": "board", "label": "Mainboard", "sections": sections})
}

/// Rated CAS latency written in most retail part numbers, e.g. KHX3200C16D4 or F4-3600C18
pub fn cas_from_part(part: &str) -> Option<u32> { regex::Regex::new(r"(?i)\d{2,4}C(\d{2})(?:\D|$)").unwrap().captures(part)?[1].parse().ok().filter(|c| (7..=60).contains(c)) }
fn pc_name(kind: &str, mts: u32) -> String { let n = match kind { "DDR3" => "PC3", "DDR4" => "PC4", "DDR5" => "PC5", _ => return format!("{} MB/s", mts * 8) }; format!("{n}-{} ({} MB/s)", mts * 8 / 100 * 100, mts * 8) }
fn timing_text(p: &spd::Profile) -> String { format!("{}-{}-{}-{}", p.cl, p.rcd, p.rp, p.ras) }

/// Pairs each firmware stick with the contents of its own memory chip
fn pair_spd(sticks: &[smbios::Stick], chips: Vec<spd::Spd>) -> Vec<Option<spd::Spd>> {
    let mut left = chips;
    let same = left.len() == sticks.len();
    sticks.iter().map(|s| {
        let at = left.iter().position(|c| !c.part.is_empty() && c.part == s.part).or_else(|| (same && !left.is_empty() && (left[0].part.is_empty() || s.part.is_empty())).then_some(0));
        at.map(|i| left.remove(i))
    }).collect()
}
fn memory_tabs(s: &Snapshot, chips: Vec<spd::Spd>, live: Option<deep::Timing>) -> [Value; 2] {
    let (m, d) = (&s.smbios, deep::get());
    let first = m.sticks.first();
    let kind = first.map(|x| x.kind.clone()).filter(|k| !k.is_empty()).or_else(|| chips.first().map(|c| c.kind.to_string())).unwrap_or_default();
    let (mut r, mut t) = (Rows::default(), Rows::default());
    let total: f64 = m.sticks.iter().map(|x| x.gb).sum();
    r.add("Type", &kind).add("Size", format!("{} GB", plain(if total > 0.0 { total } else { s.total_gb })));
    let ch = live.as_ref().map(|l| l.channels).filter(|n| *n > 0).or_else(|| smbios::channels(&m.sticks));
    match ch { Some(1) => { r.add("Channel mode", "Single channel"); } Some(2) => { r.add("Channel mode", "Dual channel"); } Some(4) => { r.add("Channel mode", "Quad channel"); } Some(n) => { r.add("Channel mode", format!("{n} channels")); } None if m.sticks.len() == 1 => { r.from("Channel mode", "Single channel", "one stick"); } None => {} }
    let mts = live.as_ref().and_then(|l| l.mts).or_else(|| first.and_then(|x| x.configured));
    r.opt("DRAM frequency", mts.map(|v| format!("{} MHz ({v} MT/s)", v / 2))).opt("Bandwidth per channel", mts.map(|v| format!("{:.1} GB/s", f64::from(v) * 8.0 / 1000.0)));
    if m.slot_count > 0 { r.add("Slots", format!("{} of {} in use", m.sticks.len(), m.slot_count)); }
    r.opt("Highest supported size", m.max_gb.map(|g| format!("{} GB (reported by the firmware)", plain(g))));
    let paired = pair_spd(&m.sticks, chips.clone());
    if let Some(l) = &live { t.add("CAS latency (CL)", l.cl).add("RAS to CAS (tRCD)", l.rcd).add("RAS precharge (tRP)", l.rp).add("Cycle time (tRAS)", l.ras).opt("First word latency", mts.map(|v| format!("{:.1} ns", f64::from(l.cl) * 2000.0 / f64::from(v)))); }
    else if let Some(p) = chips.first().and_then(|c| c.profiles.iter().filter(|p| mts.is_none_or(|m| p.mts.abs_diff(m) < 40)).next_back()) { t.from("Timings at this speed", timing_text(p), "rated, from the memory chip"); }
    else if let Some(cl) = first.filter(|x| x.rated == x.configured).and_then(|x| cas_from_part(&x.part)) { t.from("CAS latency (CL)", cl, "rated, from the part number"); }
    let hint = if live.is_none() { json!([d.status]) } else { json!([]) };
    let mut spd_sections: Vec<Value> = m.sticks.iter().zip(&paired).enumerate().map(|(i, (x, c))| {
        let mut r = Rows::default();
        let title = [x.slot.as_str(), x.bank.as_str()].iter().find(|t| !t.is_empty()).map_or(format!("Slot {}", i + 1), |t| t.to_string());
        r.add("Capacity", format!("{} GB", plain(x.gb))).add("Type", format!("{} {}", x.kind, x.form)).add("Manufacturer", if x.maker.is_empty() { c.as_ref().map(|c| c.maker.clone()).unwrap_or_default() } else { x.maker.clone() }).add("Part number", &x.part)
            .opt("Rated speed", x.rated.map(|v| format!("{v} MT/s, {}", pc_name(&x.kind, v)))).opt("Running at", x.configured.map(|v| format!("{v} MT/s"))).opt("Voltage", x.volts.map(|v| format!("{v:.2} V"))).opt("Ranks", x.ranks).opt("ECC", x.data_bits.zip(x.total_bits).map(|(a, b)| yes(b > a)));
        let table = match c { Some(c) => { r.add("Memory chips by", &c.dram_maker).add("Made", &c.date); if !c.complete { r.add("Note", "Only the standard profile can be read on Windows. XMP and EXPO are in the BIOS, or start the app on Linux with sudo."); } Some(profiles(c)) }
            None => { if let Some(cl) = cas_from_part(&x.part) { r.from("CAS latency", format!("CL{cl}"), "from the part number"); } None } };
        let mut v = r.done(&title);
        if let Some(t) = table { v["table"] = t; }
        v
    }).collect();
    if m.sticks.is_empty() { spd_sections.extend(chips.iter().enumerate().map(|(i, c)| { let mut r = Rows::default(); r.add("Capacity", format!("{} GB", plain(c.gb))).add("Type", format!("{} {}", c.kind, c.form)).add("Manufacturer", &c.maker).add("Part number", &c.part).add("Ranks", c.ranks).add("ECC", yes(c.ecc)); let mut v = r.done(&format!("Stick {}", i + 1)); v["table"] = profiles(c); v })); }
    let mut spd_notes = vec![];
    if let Some(x) = first.filter(|_| m.slot_count > m.sticks.len()) { spd_notes.push(format!("To match your stick when you add one, look for: {} {}, {} GB{}{}{}.", x.kind, x.form, plain(x.gb), x.rated.map_or(String::new(), |r| format!(", {r} MT/s")), cas_from_part(&x.part).map_or(String::new(), |c| format!(", CL{c}")), if x.part.is_empty() { String::new() } else { format!(". Same part number is best: {}", x.part) })); }
    if chips.is_empty() && !m.sticks.is_empty() { spd_notes.push(format!("The profiles stored on each stick (JEDEC, XMP, EXPO) need direct access. {}", d.status)); }
    [json!({"id": "memory", "label": "Memory", "sections": [r.done("Memory"), t.done("Timings")], "notes": hint}), json!({"id": "spd", "label": "SPD", "choose": "Memory slot", "sections": spd_sections, "notes": spd_notes})]
}
fn profiles(c: &spd::Spd) -> Value {
    let ns = |p: &spd::Profile| format!("{:.1} ns", f64::from(p.cl) * 2000.0 / f64::from(p.mts));
    json!({"head": ["Profile", "Speed", "Bandwidth", "CL-tRCD-tRP-tRAS", "tRC", "First word", "Voltage"], "rows": c.profiles.iter().map(|p| vec![p.name.clone(), format!("{} MT/s", p.mts), format!("{} MB/s", p.mts * 8), timing_text(p), p.rc.to_string(), ns(p), p.volts.map_or(String::new(), |v| format!("{v:.2} V"))]).collect::<Vec<_>>()})
}
fn gpu_tab(s: &Snapshot) -> Value {
    let (nv, mut out) = (nvml::get(), vec![]);
    for g in &s.gpus {
        let mut r = Rows::default();
        let part = g.code.as_deref().and_then(|c| c.split_whitespace().next().map(|w| if w == "Navi" || w == "Vega" { c } else { w }));
        r.add("Name", &g.name).add("Maker", &g.maker).opt("Chip", g.code.clone()).opt("Process", part.and_then(names::gpu_process)).opt("Memory size", g.vram_gb.map(|v| format!("{} GB", plain(v))));
        if let Some(n) = nv && let Some(c) = n.cards().into_iter().find(|c| g.bus.ends_with(&c.bus)) { for (l, v) in n.facts(&c) { if l != "Memory size" || g.vram_gb.is_none() { r.add(&l, v); } } }
        for (l, v) in &g.extra { r.add(l, v); }
        let has_driver = r.0.iter().any(|x| x[0] == "Driver");
        if !has_driver { r.add("Driver", &g.driver); }
        r.add("Driver date", &g.driver_date).opt("Connection now", g.link.clone()).opt("Highest connection", g.max_link.clone()).add("Device ID", format!("{:04X}-{:04X} rev {:02X}", g.ids.0, g.ids.1, g.ids.2));
        let mut v = r.done(&g.name);
        v["bus"] = json!(g.bus);
        out.push(v);
    }
    json!({"id": "gpu", "label": "Graphics", "choose": "Graphics chip", "sections": out})
}
fn disk_tab(s: &Snapshot) -> Value {
    let sections: Vec<Value> = s.disks.iter().map(|d| {
        let mut r = Rows::default();
        r.add("Type", format!("{} {}", d.bus, d.media)).add("Size", format!("{} GB", plain(d.size_gb))).add("Health", &d.health).opt("Temperature", d.temp.map(|t| format!("{t:.0} °C"))).add("Firmware", &d.firmware).add("Holds the system", yes(d.system));
        if d.system && let Some(v) = &s.volume { r.add("Free space", format!("{} of {} GB on {}", plain(v.free_gb), plain(v.size_gb), v.letter)); }
        for (l, v) in &d.extra { r.add(l, v); }
        r.done(&d.model)
    }).collect();
    json!({"id": "storage", "label": "Storage", "sections": sections})
}
fn system_tab(s: &Snapshot) -> Value {
    let (mut r, mut sec) = (Rows::default(), Rows::default());
    r.add("System", &s.os).add("Version", &s.kernel).opt("Running for", s.uptime_h.map(|h| if h < 48.0 { format!("{h:.1} hours") } else { format!("{:.0} days", h / 24.0) })).add("Form", if s.laptop { "Laptop" } else { "Desktop" });
    sec.opt("Secure Boot", s.secure_boot.map(|b| if b { "On" } else { "Off" })).opt("Security chip (TPM)", s.tpm.clone()).add("Virtualization support", yes(s.cpu.virtualization || s.cpu.hypervisor)).add("Running under a hypervisor", yes(s.cpu.hypervisor));
    let mut out = vec![r.done("System"), sec.done("Security and virtualization")];
    if !s.screens.is_empty() { out.push(table("Displays", &["Model", "Size", "Native mode", "Year"], s.screens.iter().map(|x| vec![if x.name.is_empty() { x.maker.clone() } else { x.name.clone() }, x.inches.map_or(String::new(), |i| format!("{i:.1} inch")), x.native.map_or(String::new(), |(w, h, f)| format!("{w} x {h}, {f:.0} Hz")), x.year.map_or(String::new(), |y| y.to_string())]).collect())); }
    if !s.nets.is_empty() { out.push(table("Network", &["Adapter", "Kind", "State", "Link speed"], s.nets.iter().map(|n| vec![n.name.clone(), n.kind.clone(), if n.up { "Connected" } else { "Not connected" }.into(), n.mbps.map_or(String::new(), |m| if m >= 1000.0 { format!("{} Gbit/s", plain((m / 100.0).round() / 10.0)) } else { format!("{m:.0} Mbit/s") })]).collect())); }
    if let Some(b) = &s.battery { let mut r = Rows::default(); r.opt("Charge", b.percent.map(|p| format!("{}%", plain(p)))).add("State", &b.state).opt("Capacity left compared with new", b.health_pct.map(|p| format!("{}%", plain(p)))).opt("Charge cycles", b.cycles.map(plain)); out.push(r.done("Battery")); }
    json!({"id": "system", "label": "System", "sections": out})
}
pub fn sheet(s: &Snapshot) -> Value { let d = deep::get(); sheet_with(s, d.spd().iter().filter_map(|x| spd::parse(&x.1)).collect(), d.timing(&s.cpu)) }
fn sheet_with(s: &Snapshot, chips: Vec<spd::Spd>, live: Option<deep::Timing>) -> Value {
    let [memory, spd] = memory_tabs(s, chips, live);
    json!({"tabs": [cpu_tab(s), cache_tab(s), board_tab(s), memory, spd, gpu_tab(s), disk_tab(s), system_tab(s)], "access": deep::get().status, "machine": machine(s)})
}
/// Tells apart two PCs without a serial number: live values are only shown next to a scan of this PC
pub fn machine(s: &Snapshot) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(format!("{}|{}|{}", s.host, s.cpu.signature, s.smbios.board_model)).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Plain text report for sharing or support
pub fn report(sheet: &Value) -> String {
    let mut o = String::from("PC Upgrade Advisor hardware report\n");
    for t in sheet["tabs"].as_array().into_iter().flatten() {
        o += &format!("\n== {} ==\n", t["label"].as_str().unwrap_or(""));
        for s in t["sections"].as_array().into_iter().flatten().filter(|s| s["rows"].as_array().is_some_and(|r| !r.is_empty()) || s["table"].is_object()) {
            o += &format!("[{}]\n", s["title"].as_str().unwrap_or(""));
            for r in s["rows"].as_array().into_iter().flatten() { o += &format!("  {:<32} {}{}\n", r[0].as_str().unwrap_or(""), r[1].as_str().unwrap_or(""), r[2].as_str().map_or(String::new(), |x| format!(" ({x})"))); }
            let line = |v: &Value| v.as_array().into_iter().flatten().map(|c| c.as_str().unwrap_or("").to_string()).collect::<Vec<_>>().join(" | ");
            if s["table"].is_object() { o += &format!("  {}\n", line(&s["table"]["head"])); for r in s["table"]["rows"].as_array().into_iter().flatten() { o += &format!("  {}\n", line(r)); } }
        }
    }
    o
}
/// Every value in the sheet as (tab, label) -> value, for tests
#[cfg(test)]
pub fn flat(sheet: &Value) -> BTreeMap<String, String> {
    sheet["tabs"].as_array().into_iter().flatten().flat_map(|t| t["sections"].as_array().into_iter().flatten().flat_map(move |s| s["rows"].as_array().into_iter().flatten().map(move |r| (format!("{}/{}", t["id"].as_str().unwrap_or(""), r[0].as_str().unwrap_or("")), r[1].as_str().unwrap_or("").to_string())))).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    /// A typical desktop: firmware table, one memory chip read in full, live timings and two graphics chips
    pub fn desktop(root: &std::path::Path) -> Value {
        let mut s = linux::snapshot(root).unwrap();
        s.smbios = smbios::parse(&smbios::tests::desktop(), "3.2");
        s.cpu = cpuid::Cpu { vendor: "GenuineIntel".into(), name: "Intel(R) Core(TM) i5-10400 CPU @ 2.90GHz".into(), family: 6, model: 0xA5, stepping: 3, signature: 0xA0653, base_mhz: Some(2900.0), max_mhz: Some(4300.0), virtualization: true, hypervisor: false, threads: 12, cores: 6, ..s.cpu };
        let sheet = sheet_with(&s, vec![spd::parse(&spd::tests::ddr4_kit()).unwrap()], Some(deep::Timing { mts: Some(2666), cl: 19, rcd: 19, rp: 19, ras: 43, channels: 1 }));
        let mut v = scan(&s);
        v["hw"] = sheet;
        v
    }
    #[test]
    fn part_numbers_and_health() {
        assert_eq!((cas_from_part("KHX3200C16D4/8GX"), cas_from_part("F4-3600C18-16GTZ"), cas_from_part("M378A1K43EB2-CWE"), cas_from_part("KF432C16BB/8")), (Some(16), Some(18), None, Some(16)));
        let mut p = vec![0u8; 512];
        p[1..3].copy_from_slice(&(273u16 + 41).to_le_bytes()); p[3] = 100; p[5] = 4; p[48..56].copy_from_slice(&40_000_000u64.to_le_bytes()); p[128] = 200;
        let mut d = Disk::default(); d.health_log(&p);
        assert_eq!((d.health.as_str(), d.temp), ("Healthy", Some(41.0)));
        assert!(d.extra.contains(&("Data written".into(), "20.5 TB".into())) && d.extra.contains(&("Power-on time".into(), "200 hours".into())));
        p[0] = 4; d.health_log(&p); assert_eq!(d.health, "Warning");
    }
    #[test]
    fn sata_smart() {
        let mut p = vec![0u8; 512];
        for (i, (id, now, raw)) in [(5u8, 100u8, 8u32), (9, 90, 12_345), (194, 60, 0x0012_0028), (177, 93, 70), (199, 200, 3)].iter().enumerate() { let o = 2 + 12 * i; p[o] = *id; p[o + 3] = *now; p[o + 5..o + 9].copy_from_slice(&raw.to_le_bytes()); }
        let mut d = Disk { media: "SSD".into(), ..Default::default() };
        d.smart(false, &p);
        assert_eq!((d.health.as_str(), d.temp), ("Warning", Some(40.0)));
        for x in [("Reallocated sectors", "8"), ("Power-on time", "12345 hours"), ("Life used", "7%"), ("Cable errors", "3")] { assert!(d.extra.contains(&(x.0.into(), x.1.into())), "{x:?}"); }
        d.smart(true, &p[..100]);
        assert_eq!(d.health, "Failing");
    }
    #[cfg(unix)]
    #[test]
    fn linux_logs_and_smart() {
        let e = linux::count_events("2026-12-01T10:00:00+0530 pc kernel: mce: [Hardware Error]: Machine check events logged\n2026-12-02T11:05:00+0530 pc kernel: blk_update_request: I/O error, dev sda\n2026-12-02T11:06:00+0530 pc kernel: usb 1-1: new device\n");
        assert_eq!(e.iter().map(|x| x.count).collect::<Vec<_>>(), [1, 1, 0, 0]);
        assert_eq!(e[1].last, "2026-12-02 11:05");
        let j = json!({"data": [{"/a": {"org.freedesktop.UDisks2.Drive": {"Model": {"type": "s", "data": "Demo"}}, "org.freedesktop.UDisks2.Drive.Ata": {"SmartUpdated": {"data": 5}, "SmartFailing": {"data": false}, "SmartNumBadSectors": {"data": 4}, "SmartPowerOnSeconds": {"data": 7200}, "SmartTemperature": {"data": 310.15}}}}]});
        assert_eq!(linux::parse_udisks(&j)["Demo"], [("failing".to_string(), 0.0), ("bad sectors".into(), 4.0), ("hours".into(), 2.0), ("temp".into(), 37.0)]);
    }
    #[test]
    fn this_machine_can_be_read() {
        let s = snapshot().unwrap();
        assert!(s.cpu.threads >= 1 && !s.cpu.caches.is_empty());
        let f = flat(&sheet(&s));
        assert!(f.contains_key("cpu/Name") && f.contains_key("cache/L1 total"));
        let l = sensors::once();
        assert!(l.mhz.is_some_and(|m| m > 300.0) && l.cores.len() == s.cpu.threads && l.load <= 100.0);
    }
}

// ---- what the system has logged ----
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EventKind { Hardware, Memory, Drive, Graphics, #[cfg_attr(unix, allow(dead_code))] Shutdown, #[cfg_attr(unix, allow(dead_code))] Crash }
#[derive(Clone, Debug)]
pub struct Event { pub kind: EventKind, pub count: usize, pub last: String, pub text: String }
pub use os::{drive_health, events, problem_devices};

/// Next to the program when that folder can be written to, else in the user's own data folder
pub fn data_folder() -> std::path::PathBuf {
    static F: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    F.get_or_init(|| {
        if let Some(p) = std::env::var_os("DB_PATH").map(std::path::PathBuf::from) { return p.parent().map(Into::into).unwrap_or_default(); }
        let near = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("data"))).unwrap_or("data".into());
        let usable = |p: &std::path::Path| std::fs::create_dir_all(p).is_ok() && { let t = p.join(".write-test"); let ok = std::fs::write(&t, b"").is_ok(); let _ = std::fs::remove_file(t); ok };
        if usable(&near) { return near; }
        let home = std::env::var_os(if cfg!(windows) { "LOCALAPPDATA" } else { "HOME" }).map(std::path::PathBuf::from).unwrap_or_default();
        if cfg!(windows) { home.join("PC Upgrade Advisor") } else { home.join(".local/share/pc-advisor") }
    }).clone()
}
