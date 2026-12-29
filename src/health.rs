//! Turns everything that was read and measured into findings a person can act on.
use crate::{hw::{self, EventKind, Snapshot, sensors::Sample, smbios}, models::plain};
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State { Ok, /** fine, with a tip */ Note, /** could not be checked */ Unknown, Warn, Bad }
impl State { pub fn id(self) -> &'static str { match self { State::Ok => "ok", State::Note => "note", State::Unknown => "unknown", State::Warn => "warn", State::Bad => "bad" } } }
#[derive(Clone, Debug)]
pub struct Check { pub part: &'static str, pub name: String, pub state: State, pub value: String, pub advice: String }
impl Check { pub fn json(&self) -> Value { json!({"part": self.part, "name": self.name, "state": self.state.id(), "value": self.value, "advice": self.advice}) } }
pub const PARTS: [&str; 8] = ["Processor", "Memory", "Graphics", "Drives", "Motherboard", "System", "Battery", "Network"];

pub struct Facts<'a> {
    pub snap: &'a Snapshot, pub now: Option<&'a Sample>, pub events: Option<Vec<hw::Event>>, pub problems: Option<Vec<(String, u32)>>, pub smart: HashMap<String, Vec<(String, f64)>>, /** memory rows a graphics card had to repair */ pub repaired: Option<(u32, bool)>,
    /// latest speed measurement and latest result of each load test: kind -> (days ago, result)
    pub speed: Option<&'a Value>, pub tests: &'a HashMap<String, (f64, Value)>, /** today as YYYYMM */ pub today: u32,
}
struct Out(Vec<Check>);
impl Out { fn add(&mut self, part: &'static str, name: &str, state: State, value: impl Into<String>, advice: &str) { self.0.push(Check { part, name: name.into(), state, value: value.into(), advice: advice.into() }); } }
/// Year and month from the many ways makers write a date
pub fn months(d: &str) -> Option<u32> {
    if let Some(c) = crate::re!(r"(\d{4})[-/.](\d{1,2})").captures(d) { return Some(c[1].parse::<u32>().ok()? * 100 + c[2].parse::<u32>().ok()?); }
    let c = crate::re!(r"(\d{1,2})[-/.]\d{1,2}[-/.](\d{4})").captures(d)?;
    Some(c[2].parse::<u32>().ok()? * 100 + c[1].parse::<u32>().ok()?)
}
fn age_months(today: u32, d: u32) -> i64 { (i64::from(today / 100) - i64::from(d / 100)) * 12 + i64::from(today % 100) - i64::from(d % 100) }

pub fn check(f: &Facts) -> Vec<Check> {
    use State::*;
    let (s, mut o) = (f.snap, Out(vec![]));
    let events = |k: EventKind| f.events.as_ref().map(|e| e.iter().find(|e| e.kind == k).cloned().unwrap_or(hw::Event { kind: k, count: 0, last: String::new(), text: String::new() }));
    let log = |o: &mut Out, part, name: &str, k: EventKind, bad_from: usize, advice: &str| match events(k) {
        None => {} Some(e) if e.count == 0 => o.add(part, name, Ok, "None in 30 days", ""),
        Some(e) => o.add(part, name, if e.count >= bad_from { Bad } else { Warn }, format!("{} in 30 days, last {}{}", e.count, e.last, if e.text.is_empty() { String::new() } else { format!(" ({})", e.text) }), advice),
    };
    let test = |o: &mut Out, part, name: &str, kinds: &[&str]| {
        let done: Vec<&(f64, Value)> = kinds.iter().filter_map(|k| f.tests.get(*k)).filter(|t| t.1["state"] != "unknown").collect();
        if done.is_empty() { o.add(part, name, Unknown, "Not tested yet", "Run it on the Load test page."); return; }
        for (days, t) in done { let st = match t["state"].as_str() { Some("bad") => Bad, Some("warn") => Warn, _ => Ok }; o.add(part, name, st, format!("{} ({} s, {})", t["text"].as_str().unwrap_or(""), plain(t["seconds"].as_f64().unwrap_or(0.0)), if *days < 1.0 { "today".into() } else { format!("{days:.0} days ago") }), ""); }
    };

    // ---- processor ----
    match f.now.and_then(|n| Some((n, n.temp?))) {
        None => o.add("Processor", "Temperature", Unknown, "Not available", if cfg!(windows) { "Windows only shows it with a driver. Set it up on the Settings page." } else { "This kernel has no sensor driver for the processor." }),
        Some((n, t)) => {
            let (limit, light) = (n.temp_limit, n.load < 25.0);
            let text = format!("{t:.0} °C at {:.0}% load, limit {limit:.0} °C{}", n.load, if n.temp_source == "board sensor" { " (board sensor, may differ from the processor)" } else { "" });
            let (st, a) = if t >= limit - 4.0 { (Bad, "At its limit. Clean the cooler, check that its fan turns and renew the thermal paste.") } else if light && t >= if s.laptop { 80.0 } else { 70.0 } { (Warn, "Hot for so little work. Clean the cooler and check that it sits firmly.") } else if t >= limit - 12.0 { (Warn, "Close to its limit. Improve cooling or airflow.") } else { (Ok, "") };
            o.add("Processor", "Temperature", st, text, a);
        }
    }
    if let Some(n) = f.now { if n.hot == Some(true) { o.add("Processor", "Heat protection", Bad, "Slowing down because of heat right now", "Clean the cooler and check its fan."); } else if let Some(c) = n.throttle_events { o.add("Processor", "Heat protection", if c > 100 { Warn } else { Ok }, format!("{c} slowdowns since the PC started"), if c > 100 { "The processor often gets too hot. Improve its cooling." } else { "" }); } }
    if let Some((got, top)) = f.speed.and_then(|v| v["clockMHz"].as_f64()).filter(|c| *c > 0.0).zip(s.cpu.max_mhz).filter(|_| !s.cpu.hypervisor) { let pct = 100.0 * got / top; o.add("Processor", "Top clock", if pct < 85.0 { Warn } else { Ok }, format!("Reached {:.2} GHz of {:.2} GHz", got / 1000.0, top / 1000.0), if pct < 85.0 { "Lower than it should be. Check the power plan (Balanced or Best performance), cooling, and plug a laptop in." } else { "" }); }
    log(&mut o, "Processor", "Hardware errors in the system log", EventKind::Hardware, 5, "The processor, memory or board reported errors. Turn off overclocking and XMP/EXPO, update the BIOS, then run the load tests.");
    test(&mut o, "Processor", "Load test", &["cpu", "heat", "cores"]);

    // ---- memory ----
    let sticks = &s.smbios.sticks;
    if let Some((r, c)) = sticks.iter().find_map(|x| Some((x.rated?, x.configured?))) { let slow = f64::from(c) < f64::from(r) * 0.95; o.add("Memory", "Speed", if slow { Note } else { Ok }, format!("Runs at {c} of {r} MT/s"), if slow { "Turn on XMP or EXPO in the BIOS if your board and processor allow it." } else { "" }); }
    match smbios::channels(sticks) { Some(1) => o.add("Memory", "Channels", Note, "Single channel", "Half the memory speed is unused. Adding a matching second stick is the cheapest fix."), Some(n) => o.add("Memory", "Channels", Ok, if n == 2 { "Dual channel".into() } else { format!("{n} channels") }, ""), None if sticks.len() == 1 => o.add("Memory", "Channels", Note, "One stick, so single channel", "Adding a matching second stick doubles the memory speed."), None => {} }
    if sticks.len() > 1 { let same = sticks.windows(2).all(|w| w[0].part == w[1].part && w[0].gb == w[1].gb); o.add("Memory", "Matching sticks", if same { Ok } else { Note }, if same { "All sticks are the same" } else { "Different sticks are mixed" }, if same { "" } else { "This usually works. If the PC is unstable, suspect it first." }); }
    if let Some(u) = f.now.and_then(|n| n.ram_used).or(s.used_pct) { o.add("Memory", "Room left", if u >= 90.0 { Warn } else if u >= 80.0 { Note } else { Ok }, format!("{u:.0}% of {} GB in use", plain(s.total_gb)), if u >= 80.0 { "Close programs you do not need, or add memory." } else { "" }); }
    if let (Some(got), Some(mts)) = (f.speed.and_then(|v| v["readGBs"].as_f64()), sticks.first().and_then(|x| x.configured)) { let top = f64::from(mts) * 8.0 / 1000.0 * smbios::channels(sticks).unwrap_or(1) as f64; let pct = 100.0 * got / top; o.add("Memory", "Measured speed", if pct < 45.0 { Warn } else { Ok }, format!("{got} GB/s, {pct:.0}% of what these sticks can do"), if pct < 45.0 { "Lower than normal. Close other programs and measure again." } else { "" }); }
    log(&mut o, "Memory", "Memory errors in the system log", EventKind::Memory, 1, "Run the memory test. If it finds errors, test one stick at a time.");
    test(&mut o, "Memory", "Memory test", &["memory"]);

    // ---- graphics ----
    for g in &s.gpus {
        let n = f.now.and_then(|n| n.gpus.iter().find(|x| x.bus == g.bus));
        let tag = |t: &str| if s.gpus.len() > 1 { format!("{t}: {}", g.name) } else { t.to_string() };
        if let Some(t) = n.and_then(|n| n.temp) { let light = n.and_then(|n| n.load).unwrap_or(0.0) < 25.0; let st = if t >= 90.0 { Bad } else if t >= 84.0 || (light && t >= 68.0) { Warn } else { Ok }; o.add("Graphics", &tag("Temperature"), st, format!("{t:.0} °C{}", n.and_then(|n| n.load).map_or(String::new(), |l| format!(" at {l:.0}% load"))), if st == Ok { "" } else { "Clean the card's fans and improve the airflow in the case." }); }
        if let Some(l) = n.and_then(|n| n.limit).filter(|l| *l != "power limit") { o.add("Graphics", &tag("Slowed down by"), Warn, l, "Check the card's cooling and power plugs."); }
        let width = |t: &Option<String>| t.as_ref().and_then(|t| t.rsplit('x').next()?.parse::<u32>().ok());
        if let (Some(a), Some(b)) = (width(&g.link), width(&g.max_link)) { let low = a < b && b >= 8; o.add("Graphics", &tag("Connection"), if low && a <= 4 { Warn } else if low { Note } else { Ok }, format!("{} of x{b}", g.link.clone().unwrap_or_default()), if low { "The card uses fewer lanes than it could. Put it in the top slot and seat it firmly. Some boards share lanes with M.2 drives." } else { "" }); }
        let basic = g.name.contains("Basic") || (cfg!(windows) && g.driver.is_empty());
        if basic { o.add("Graphics", &tag("Driver"), Bad, "No proper driver", "Install the driver from the maker of the graphics chip."); }
        else if let Some(a) = months(&g.driver_date).map(|d| age_months(f.today, d)) { o.add("Graphics", &tag("Driver"), if a > 24 { Note } else { Ok }, format!("{} from {}", g.driver, g.driver_date), if a > 24 { "More than 2 years old. A newer one may be faster and safer." } else { "" }); }
    }
    if s.gpus.is_empty() { o.add("Graphics", "Graphics chip", Unknown, "None found", ""); }
    if let Some((n, failed)) = f.repaired { o.add("Graphics", "Memory repairs", if failed { Bad } else if n > 0 { Warn } else { Ok }, if n == 0 { "None".into() } else { format!("{n} memory rows replaced") }, if failed { "The card can no longer repair its memory. Replace it." } else if n > 0 { "The card has had memory errors. Test it again from time to time." } else { "" }); }
    log(&mut o, "Graphics", "Driver crashes in the system log", EventKind::Graphics, 5, "Update the graphics driver, remove any overclock and check the power plugs.");
    test(&mut o, "Graphics", "Load test", &["gpu", "vram"]);

    // ---- drives ----
    for d in &s.disks {
        let name = |t: &str| if s.disks.len() > 1 { format!("{t}: {}", d.model) } else { t.to_string() };
        let x = |k: &str| d.extra.iter().find(|e| e.0 == k).and_then(|e| e.1.trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<f64>().ok());
        let smart = f.smart.get(&d.model);
        let u = |k: &str| smart.and_then(|v| v.iter().find(|e| e.0 == k)).map(|e| e.1);
        let (failing, bad) = (d.health == "Failing" || u("failing") == Some(1.0) || (d.bus == "NVMe" && d.health == "Warning"), x("Reallocated sectors").unwrap_or(0.0) + x("Pending sectors").unwrap_or(0.0) + x("Unreadable sectors").unwrap_or(0.0) + u("bad sectors").filter(|n| *n > 0.0).unwrap_or(0.0));
        let known = !d.health.is_empty() || smart.is_some();
        if failing { o.add("Drives", &name("Self-check"), Bad, "The drive says it is failing", "Back up your files now, then replace the drive."); }
        else if bad > 0.0 { o.add("Drives", &name("Self-check"), if bad >= 50.0 { Bad } else { Warn }, format!("{} bad sectors", plain(bad)), "Back up your files. If the number grows, replace the drive."); }
        else if known { o.add("Drives", &name("Self-check"), Ok, "Healthy", ""); }
        else { o.add("Drives", &name("Self-check"), Unknown, "Not available", if cfg!(windows) { "Start as administrator to read the health of SATA drives. USB and RAID drives often hide it." } else { "It needs the udisks2 service, which most desktops have." }); }
        if let Some(l) = x("Life used") { o.add("Drives", &name("Wear"), if l >= 95.0 { Bad } else if l >= 80.0 { Warn } else { Ok }, format!("{l}% of its rated life used"), if l >= 80.0 { "Plan a replacement and keep backups." } else { "" }); }
        if let Some(c) = x("Cable errors").filter(|c| *c > 0.0) { o.add("Drives", &name("Cable"), Note, format!("{} transfer errors in its lifetime", plain(c)), "If the number grows, replace the SATA cable."); }
        let (hot, very) = if d.bus == "NVMe" { (70.0, 80.0) } else { (52.0, 62.0) };
        if let Some(t) = d.temp.or(u("temp")).filter(|t| *t > 0.0) { let st = if t >= very { Bad } else if t >= hot { Warn } else { Ok }; o.add("Drives", &name("Temperature"), st, format!("{t:.0} °C"), if st == Ok { "" } else { "Give it airflow or a heatsink." }); }
        if d.system {
            if let Some(v) = &s.volume { let pct = 100.0 * v.free_gb / v.size_gb.max(1.0); o.add("Drives", &format!("Free space on {}", v.letter), if pct < 5.0 { Bad } else if pct < 12.0 { Warn } else { Ok }, format!("{} of {} GB free", plain(v.free_gb), plain(v.size_gb)), if pct < 12.0 { "A nearly full drive slows the PC and wears out faster. Free some space." } else { "" }); }
            if d.media == "HDD" && !s.cpu.hypervisor { o.add("Drives", "Kind of system drive", Warn, "Hard disk", "Moving the system to an SSD is the biggest speed gain this PC can get."); }
            if let Some(r) = f.speed.and_then(|v| v["drive"]["readMBs"].as_f64()) { let least = match (d.bus.as_str(), d.media.as_str()) { ("NVMe", _) => 1000.0, (_, "SSD") => 300.0, _ => 60.0 }; o.add("Drives", "Measured speed", if r < least { Warn } else { Ok }, format!("Reads {} MB/s", plain(r)), if r < least { "Slow for this kind of drive. Check its temperature, slot or cable, and free space." } else { "" }); }
        }
    }
    log(&mut o, "Drives", "Drive errors in the system log", EventKind::Drive, 10, "Back up your files, check the cables, then check the drive's own health above.");

    // ---- board, system and the rest ----
    if let Some(a) = months(&s.smbios.bios_date).map(|d| age_months(f.today, d)) { o.add("Motherboard", "BIOS", if a > 48 { Note } else { Ok }, format!("Version {} from {}", s.smbios.bios_version, s.smbios.bios_date), if a > 48 { "More than 4 years old. The board maker may have a newer one with fixes." } else { "" }); }
    match s.secure_boot { Some(b) => o.add("Motherboard", "Secure Boot", if b { Ok } else { Note }, if b { "On" } else { "Off" }, if b { "" } else { "Turn it on in the BIOS for better protection, if your system supports it." }), None => o.add("Motherboard", "Secure Boot", Unknown, "Not reported", "") }
    if let Some(t) = &s.tpm { o.add("Motherboard", "Security chip (TPM)", if t == "2.0" { Ok } else { Note }, t.clone(), if t == "2.0" { "" } else { "Windows 11 needs version 2.0. It can often be turned on in the BIOS." }); }
    if let Some(n) = f.now { for e in n.extra.iter().filter(|e| e.unit == "rpm" && e.value == 0.0).take(3) { o.add("Motherboard", &format!("{} ({})", e.label, e.group), Note, "Not turning", "Normal for an empty connector or a fan that stops when cool."); } }
    match &f.problems { Some(p) if p.is_empty() => o.add("System", "Devices and drivers", Ok, "All devices work", ""), Some(p) => for (n, c) in p.iter().take(8) { o.add("System", &format!("Device: {n}"), Warn, format!("Problem code {c}"), if *c == 28 { "Its driver is not installed. Get it from the PC or board maker." } else { "Open Device Manager, or reinstall its driver." }); }, None => {} }
    log(&mut o, "System", "Sudden shutdowns", EventKind::Shutdown, 5, "The PC lost power or froze. Run the Power supply load test and check temperatures.");
    log(&mut o, "System", "Blue screens", EventKind::Crash, 5, "Update drivers and run the memory test.");
    if f.events.is_none() { o.add("System", "System log", Unknown, "This user may not read it", if cfg!(windows) { "" } else { "Add your user to the systemd-journal group to include it." }); }
    if let Some(h) = s.uptime_h.filter(|h| *h > 14.0 * 24.0) { o.add("System", "Time since restart", Note, format!("{:.0} days", h / 24.0), "A restart installs waiting updates and frees memory."); }
    if let Some(b) = &s.battery { if let Some(h) = b.health_pct { o.add("Battery", "Capacity", if h < 60.0 { Bad } else if h < 80.0 { Warn } else { Ok }, format!("{h:.0}% of new{}", b.cycles.map_or(String::new(), |c| format!(", {} cycles", plain(c)))), if h < 80.0 { "Worn. Replace it if the running time is too short." } else { "" }); } else { o.add("Battery", "Capacity", Unknown, "Not reported", ""); } }
    for n in s.nets.iter().filter(|n| n.up && n.kind == "Ethernet") { if let Some(m) = n.mbps { o.add("Network", &n.name, if m < 1000.0 { Note } else { Ok }, format!("Connected at {m:.0} Mbit/s"), if m < 1000.0 { "Slower than 1 Gbit/s. The cable or the router limits it." } else { "" }); } }
    o.0
}
/// Worst state of a part; unknown only when nothing is known
pub fn worst(c: &[Check], part: &str) -> Option<State> { let v: Vec<State> = c.iter().filter(|c| c.part == part).map(|c| c.state).collect(); let real = v.iter().copied().filter(|s| *s != State::Unknown).max(); real.or(v.first().copied()) }

// ---- how fast each part is ----
#[derive(Clone, Debug)]
pub struct Rating { pub part: &'static str, pub name: String, /** 0 to 100; a current mid-range part is at 70 */ pub points: f64, pub word: &'static str, pub facts: Vec<String> }
impl Rating { pub fn json(&self) -> Value { json!({"part": self.part, "name": self.name, "points": self.points.round(), "word": self.word, "facts": self.facts}) } }
fn rating(part: &'static str, name: &str, ratio: f64, facts: Vec<String>) -> Rating { let points = (70.0 * ratio.max(0.0).sqrt()).min(100.0); Rating { part, name: name.into(), points, word: match points { p if p >= 85.0 => "High-end", p if p >= 68.0 => "Strong", p if p >= 45.0 => "Good", p if p >= 28.0 => "Basic", _ => "Slow" }, facts } }
/// cpu and gpu: catalogue score and whether it is estimated
pub fn ratings(s: &Snapshot, speed: Option<&Value>, cpu: Option<(f64, bool)>, gpu: Option<(String, f64, bool)>) -> Vec<Rating> {
    let v = |k: &str| speed.and_then(|v| v[k].as_f64());
    let mut out = vec![];
    let mut facts = vec![format!("{} cores, {} threads", s.cpu.cores, s.cpu.threads)];
    if let (Some(a), Some(b)) = (v("single"), v("multi")) { facts.push(format!("Measured: {} points on one thread, {} on all", plain(a), plain(b))); }
    if let Some((c, e)) = cpu { facts.push(format!("CPU Mark {}{}", plain(c), if e { " (estimated)" } else { "" })); }
    if let Some(r) = cpu.map(|c| c.0 / 26962.0).or_else(|| Some((v("single")? / 1600.0 * (v("multi")? / 11_000.0)).sqrt())) { out.push(rating("Processor", &s.cpu.name, r, facts)); }
    let (gflops, name) = (speed.and_then(|v| v["gpu"]["gflops"].as_f64()), gpu.as_ref().map(|g| g.0.clone()).or_else(|| s.gpus.first().map(|g| g.name.clone())).unwrap_or_default());
    let mut facts = vec![];
    if let Some(g) = gflops { facts.push(format!("Measured: {} GFLOPS on {}", plain(g), speed.unwrap()["gpu"]["name"].as_str().unwrap_or(""))); }
    if let Some((_, c, e)) = &gpu { facts.push(format!("G3D Mark {}{}", plain(*c), if *e { " (estimated)" } else { "" })); }
    if let Some(r) = gpu.map(|g| g.1 / 20570.0).or(gflops.map(|g| g / 19_000.0)) { out.push(rating("Graphics", &name, r, facts)); }
    if let (Some(r), Some(l)) = (v("readGBs"), v("latencyNs")) { let k = s.smbios.sticks.first().map_or("", |x| &x.kind); out.push(rating("Memory", &format!("{} GB {k}", plain(s.total_gb)), r / 45.0 * (s.total_gb / 32.0).clamp(0.25, 1.0).sqrt(), vec![format!("Measured: {r} GB/s read, {} GB/s copy, {l} ns delay", plain(v("copyGBs").unwrap_or(0.0)))])); }
    if let Some(d) = speed.map(|v| &v["drive"]).filter(|d| d.is_object()) { let n = |k: &str| d[k].as_f64().unwrap_or(0.0); let disk = s.disks.iter().find(|d| d.system); out.push(rating("Drives", &disk.map_or("System drive".into(), |d| d.model.clone()), ((n("readMBs") / 3500.0) * (n("random1MBs") / 60.0)).sqrt(), vec![format!("Measured: reads {} MB/s, writes {} MB/s", plain(n("readMBs")), plain(n("writeMBs"))), format!("Small files: {} MB/s one at a time, {} MB/s in parallel", plain(n("random1MBs")), plain(n("random32MBs")))])); }
    out
}
/// One sentence for the top of the page
pub fn headline(c: &[Check]) -> (State, String) {
    let n = |s: State| c.iter().filter(|c| c.state == s).count();
    let (bad, warn) = (n(State::Bad), n(State::Warn));
    let many = |n: usize, one: &str, more: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {more}") };
    if bad > 0 { (State::Bad, format!("{} needs action", many(bad, "problem", "problems")).replace("problems needs", "problems need")) } else if warn > 0 { (State::Warn, format!("{} to look at", many(warn, "thing", "things"))) } else { (State::Ok, "No problems found".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn facts<'a>(snap: &'a Snapshot, now: &'a Sample, tests: &'a HashMap<String, (f64, Value)>, speed: &'a Value) -> Facts<'a> { Facts { snap, now: Some(now), events: Some(vec![hw::Event { kind: EventKind::Drive, count: 12, last: "2026-12-01 10:00".into(), text: "I/O error".into() }]), problems: Some(vec![("USB thing".into(), 28)]), smart: HashMap::new(), repaired: None, speed: Some(speed), tests, today: 202612 } }
    #[test]
    fn findings() {
        let mut s = hw::snapshot().unwrap();
        s.cpu.hypervisor = false; s.cpu.max_mhz = Some(4300.0); s.laptop = false; s.total_gb = 16.0;
        let stick = |r, c| smbios::Stick { slot: "DIMM_A1".into(), gb: 8.0, kind: "DDR4".into(), rated: Some(r), configured: Some(c), ..Default::default() };
        s.smbios.sticks = vec![stick(3200, 2666)];
        s.smbios.bios_date = "08/12/2020".into();
        s.disks = vec![hw::Disk { model: "A".into(), media: "SSD".into(), bus: "NVMe".into(), health: "Healthy".into(), system: true, temp: Some(75.0), extra: vec![("Life used".into(), "96%".into())], ..Default::default() }];
        s.volume = Some(hw::Volume { letter: "C:".into(), size_gb: 500.0, free_gb: 100.0 });
        let now = Sample { temp: Some(97.0), temp_limit: 100.0, temp_source: "processor", load: 90.0, ram_used: Some(50.0), ..Default::default() };
        let tests = HashMap::from([("cpu".to_string(), (2.0, json!({"state": "bad", "text": "3 wrong results.", "seconds": 60})))]);
        let speed = json!({"clockMHz": 3000, "readGBs": 18.0, "latencyNs": 80.0, "drive": {"readMBs": 3000, "random1MBs": 50}});
        let c = check(&facts(&s, &now, &tests, &speed));
        let is = |p: &str, n: &str| c.iter().find(|c| c.part == p && c.name == n).unwrap_or_else(|| panic!("{p} {n} {c:?}")).state;
        for (p, n, st) in [("Processor", "Temperature", State::Bad), ("Processor", "Top clock", State::Warn), ("Processor", "Load test", State::Bad), ("Memory", "Speed", State::Note), ("Memory", "Channels", State::Note), ("Memory", "Measured speed", State::Ok), ("Memory", "Memory test", State::Unknown), ("Drives", "Self-check", State::Ok), ("Drives", "Wear", State::Bad), ("Drives", "Temperature", State::Warn), ("Drives", "Free space on C:", State::Ok), ("Drives", "Drive errors in the system log", State::Bad), ("Motherboard", "BIOS", State::Note), ("System", "Device: USB thing", State::Warn)] { assert_eq!(is(p, n), st, "{p} {n}"); }
        assert_eq!((worst(&c, "Memory"), headline(&c).0), (Some(State::Note), State::Bad));
        let cool = Sample { temp: Some(40.0), load: 5.0, ..now };
        assert_eq!(check(&facts(&s, &cool, &tests, &speed)).iter().find(|c| c.name == "Temperature").unwrap().state, State::Ok);
        let r = ratings(&s, Some(&speed), Some((11953.0, false)), Some(("GTX 1060".into(), 10000.0, false)));
        assert_eq!(r.iter().map(|r| (r.part, r.word)).collect::<Vec<_>>(), [("Processor", "Good"), ("Graphics", "Good"), ("Memory", "Basic"), ("Drives", "Good")]);
        assert_eq!((months("11-3-2026"), months("2024-05-01"), months("08/12/2022")), (Some(202611), Some(202405), Some(202208)));
    }
}
