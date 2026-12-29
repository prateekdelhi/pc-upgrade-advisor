//! Everything the window can ask for. Slow work is meant to be called from a background thread.
use crate::{advisor::{advise::advise, boards, builder::{self, BUILD_CATEGORIES}, catalog::{Catalog, Part}, detail, imports::{IMPORTERS, Imports, cell}, pc, performance::{PROFILES, Profile, disk_factor}, prices::{Prices, price_json}, scans}, bench, db::Db, health, hw::{self, Snapshot, data_folder, nvml, sensors::Monitor}, load::{Kind, Plan, Tester}, models::*};
use serde_json::{Value, json};
use std::{collections::HashMap, path::PathBuf, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering::Relaxed}}};

#[derive(Clone, Default)]
pub struct Job { pub running: bool, pub title: String, pub step: String, pub done: f64, pub error: String }
#[derive(Clone)]
pub struct Core { pub db: Db, pub cat: Catalog, pub imports: Imports, pub monitor: Monitor, pub tester: Tester, job: Arc<Mutex<Job>>, busy: Arc<AtomicBool>, stop: Arc<AtomicBool>, /** goes up when stored results change */ pub version: Arc<std::sync::atomic::AtomicU64> }
/// What the Overview, Health and Performance pages show
#[derive(Clone, Default)]
pub struct Results { pub checks: Vec<health::Check>, pub ratings: Vec<health::Rating>, pub speed: Option<Value>, pub speeds: Vec<(i64, String, Value)>, pub tests: Vec<(i64, String, Value)>, pub name: String }

impl Core {
    pub fn new(db: Db, monitor: Monitor) -> Res<Core> {
        let cat = Catalog { db: db.clone() };
        cat.seed()?;
        Ok(Core { imports: Imports::new(cat.clone()), cat, db, monitor, tester: Default::default(), job: Default::default(), busy: Default::default(), stop: Default::default(), version: Default::default() })
    }
    fn changed(&self) { self.version.fetch_add(1, Relaxed); }
    fn latest(&self, table: &str, kind: &str) -> Vec<(i64, String, Value)> {
        let sql = if table == "benchmarks" { "SELECT id, created_at, data FROM benchmarks WHERE ?1='' ORDER BY id DESC LIMIT 30" } else { "SELECT id, created_at, data FROM checks WHERE kind=?1 ORDER BY id DESC LIMIT 60" };
        self.db.all(sql, [kind], |r| Ok((r.get(0)?, r.get(1)?, serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default()))).unwrap_or_default()
    }

    // ---- health and speed ----
    /// Reads all hardware again and judges it together with the stored test results
    pub fn results(&self) -> Result<Results, String> {
        let snap = hw::snapshot()?;
        let (speeds, tests) = (self.latest("benchmarks", ""), self.latest("checks", "load"));
        let mut last: HashMap<String, (f64, Value)> = HashMap::new();
        for (_, at, t) in &tests { if t["machine"] == hw::machine(&snap) { last.entry(as_text(&t["kind"])).or_insert((days_since(at), t.clone())); } }
        let speed = speeds.iter().find(|s| s.2["cpu"] == snap.cpu.name || s.2["cpu"].is_null()).map(|s| s.2.clone());
        let now = self.monitor.last();
        let repaired = nvml::get().and_then(|n| n.cards().iter().find_map(|c| n.repaired(c)));
        let checks = health::check(&health::Facts { snap: &snap, now: now.as_ref(), events: hw::events(), problems: hw::problem_devices(), smart: hw::drive_health(), repaired, speed: speed.as_ref(), tests: &last, today: now_month() });
        let ratings = self.rate(&snap, speed.as_ref()).unwrap_or_default();
        Ok(Results { checks, ratings, speed, speeds, tests, name: format!("{} {}", snap.smbios.system_maker, snap.smbios.system_model).trim().to_string() })
    }
    fn rate(&self, snap: &Snapshot, speed: Option<&Value>) -> Res<Vec<health::Rating>> {
        let p = pc::build(&self.cat, scans::check(&hw::scan(snap))?, json!({}))?;
        Ok(health::ratings(snap, speed, p.cpu.score.map(|s| (s, p.cpu.estimated)), p.gpu.score.map(|s| (p.gpu.name.clone(), s, p.gpu.estimated))))
    }
    pub fn job(&self) -> Job { self.job.lock().unwrap_or_else(|e| e.into_inner()).clone() }
    fn tell(&self, f: impl FnOnce(&mut Job)) { f(&mut self.job.lock().unwrap_or_else(|e| e.into_inner())); }
    pub fn stop(&self) { self.stop.store(true, Relaxed); self.tester.stop(); }
    fn background(&self, title: &str, work: impl FnOnce(&Core) -> Result<(), String> + Send + 'static) -> bool {
        if self.tester.busy() || self.busy.swap(true, Relaxed) { return false; }
        self.stop.store(false, Relaxed);
        self.tell(|j| *j = Job { running: true, title: title.into(), ..Default::default() });
        let me = self.clone();
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&me))).unwrap_or(Err("It stopped unexpectedly.".into()));
            me.tell(|j| { j.running = false; j.done = 1.0; if let Err(e) = r { j.error = e; } });
            me.busy.store(false, Relaxed);
            me.version.fetch_add(1, Relaxed);
        });
        true
    }
    pub fn busy(&self) -> bool { self.busy.load(Relaxed) || self.tester.busy() }
    pub fn measure(&self, gpu: bool) -> bool { self.background("Measuring speed", move |c| c.speed_step(0.0, 1.0, gpu)) }
    fn speed_step(&self, from: f64, to: f64, gpu: bool) -> Result<(), String> {
        let tell = |d: f64, s: &str| self.tell(|j| { j.done = from + (to - from) * d; j.step = s.into(); });
        let Some(mut v) = bench::measure(&bench::Progress { stop: &self.stop, tell: &tell }, &data_folder(), gpu) else { return Err("Stopped".into()) };
        v["cpu"] = json!(hw::cpuid::detect().name);
        self.db.run("INSERT INTO benchmarks(created_at,data) VALUES(?,?)", (now(), v.to_string())).map_err(|e| e.to_string())?;
        Ok(())
    }
    fn keep_test(&self, r: &Value) {
        let mut r = r.clone();
        if let Ok(s) = hw::snapshot() { r["machine"] = json!(hw::machine(&s)); }
        let _ = self.db.run("INSERT INTO checks(created_at,kind,data) VALUES(?,'load',?)", (now(), r.to_string()));
        self.changed();
    }
    pub fn load_test(&self, plan: Plan) -> bool {
        if self.busy() { return false; }
        let me = self.clone();
        self.tester.start(plan, self.monitor.clone(), move |r| me.keep_test(r))
    }
    /// Speed of every part, then a load test of processor, memory and graphics
    pub fn full_check(&self, seconds: u64, max_temp: f64, gpu: bool) -> bool {
        self.background("Checking all hardware", move |c| {
            c.speed_step(0.0, 0.2, gpu)?;
            let list: Vec<Kind> = [Kind::Cpu, Kind::Memory, Kind::Gpu, Kind::Vram].into_iter().filter(|k| gpu || !k.uses_gpu()).collect();
            for (i, k) in list.iter().enumerate() {
                c.tell(|j| { j.done = 0.2 + 0.8 * i as f64 / list.len() as f64; j.step = format!("Load test: {}", k.name().to_lowercase()); });
                let r = c.tester.run(&Plan { max_temp, vram_mb: vram_to_test(c.monitor.last().as_ref()), ..Plan::new(*k, seconds) }, &c.monitor);
                c.keep_test(&r);
                if c.stop.load(Relaxed) { return Err("Stopped".into()); }
            }
            Ok(())
        })
    }
    pub fn delete(&self, table: &str, id: i64) { let _ = self.db.run(if table == "benchmarks" { "DELETE FROM benchmarks WHERE id=?" } else { "DELETE FROM checks WHERE id=?" }, [id]); self.changed(); }
    /// Writes hardware, health, speed and test results to one text file
    pub fn save_report(&self) -> Result<PathBuf, String> {
        let (r, snap) = (self.results()?, hw::snapshot()?);
        let mut t = format!("PC Upgrade Advisor report, {}\n\n{}\n", now().get(..16).unwrap_or("").replace('T', " "), health::headline(&r.checks).1);
        for p in health::PARTS { let c: Vec<_> = r.checks.iter().filter(|c| c.part == p).collect(); if c.is_empty() { continue; } t += &format!("\n== {p}: health ==\n"); for c in c { t += &format!("  [{}] {}: {}{}\n", c.state.id(), c.name, c.value, if c.advice.is_empty() { String::new() } else { format!(" -> {}", c.advice) }); } }
        t += "\n== Speed ==\n";
        for x in &r.ratings { t += &format!("  {}: {} ({:.0} of 100), {}\n", x.part, x.word, x.points, x.facts.join("; ")); }
        t += "\n== Load tests ==\n";
        for (_, at, x) in r.tests.iter().take(12) { t += &format!("  {} {}: {}\n", at.get(..16).unwrap_or(""), Kind::from_id(&as_text(&x["kind"])).map_or("", Kind::name), as_text(&x["text"])); }
        t += &format!("\n{}", hw::report(&hw::sheet(&snap)));
        let f = data_folder().join(format!("report-{}.txt", now().get(..19).unwrap_or("").replace([':', 'T'], "-")));
        std::fs::write(&f, t).map_err(|e| e.to_string())?;
        Ok(f)
    }

    // ---- scans and upgrades ----
    pub fn scan(&self) -> Res<i64> { let s = hw::snapshot().map_err(Error::Other)?; self.store(&hw::scan(&s)) }
    /// Scans at the first start, or when the parts of this PC have changed since
    pub fn scan_once(&self) -> Res<()> {
        let new = scans::check(&hw::scan(&hw::snapshot().map_err(Error::Other)?))?;
        let parts = |s: &Value| json!([s["host"], s["cpu"], s["gpus"], s["board"], s["ram"]["sticks"], s["systemDisk"]["model"]]);
        let old = self.db.all("SELECT data FROM scans ORDER BY id DESC LIMIT 20", [], |r| r.get::<_, String>(0))?;
        if !old.iter().filter_map(|o| serde_json::from_str::<Value>(o).ok()).any(|o| o["hw"].is_object() && parts(&o) == parts(&new)) { self.store(&new)?; }
        Ok(())
    }
    pub fn store(&self, v: &Value) -> Res<i64> { self.db.insert("INSERT INTO scans(data,created_at) VALUES(?,?)", (scans::check(v)?.to_string(), now())) }
    pub fn scans(&self) -> Res<Vec<(i64, String)>> {
        Ok(self.db.all("SELECT id, data, overrides FROM scans ORDER BY id DESC LIMIT 100", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?.into_iter().map(|(i, s, o)| { let (s, o): (Value, Value) = (serde_json::from_str(&s).unwrap_or_default(), serde_json::from_str(&o).unwrap_or_default()); let n = [&o["label"], &s["host"]].iter().find_map(|x| x.as_str().filter(|x| !x.is_empty())).unwrap_or("PC").to_string(); (i, format!("{n}, {}", as_text(&s["scannedAt"]).get(..10).unwrap_or(""))) }).collect())
    }
    pub fn delete_scan(&self, id: i64) -> Res<()> { self.db.run("DELETE FROM scans WHERE id=?", [id])?; Ok(()) }
    fn load(&self, id: i64) -> Res<(Value, Value)> {
        let Some((a, b)) = self.db.one("SELECT data, overrides FROM scans WHERE id=?", [id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? else { return bad("That scan no longer exists") };
        Ok((serde_json::from_str(&a)?, serde_json::from_str(&b)?))
    }
    fn profile(&self, id: &str) -> Res<&'static Profile> { PROFILES.iter().find(|p| p.id == id).ok_or(Error::Input("Unknown use".into())) }
    fn pc(&self, id: i64) -> Res<pc::Pc> { let (s, o) = self.load(id)?; pc::build(&self.cat, s, o) }
    pub fn report(&self, id: i64, profile: &str, used: bool) -> Res<Value> {
        let p = self.pc(id)?;
        let a = advise(&self.cat, &Prices::new(&self.db), &p, self.profile(profile)?, used)?;
        Ok(json!({"id": id, "scan": p.scan, "overrides": p.overrides, "advice": a, "pc": {"cpu": p.cpu.json(), "gpu": p.gpu.json(), "board": p.board.as_ref().map(|b| json!({"id": b.id, "name": b.name})), "boardName": p.board_name, "platform": p.platform, "mobile": p.mobile, "ramGB": jnum(p.ram_gb), "sticks": p.sticks.len(), "ramType": p.ram_type, "slots": p.slots.map(jnum), "disk": p.disk}}))
    }
    pub fn hardware(&self, id: i64) -> Res<Value> { detail::sheet(&self.cat, &self.pc(id)?) }
    /// Corrections the scan cannot know: the exact part, power supply and case space
    pub fn correct(&self, id: i64, key: &str, v: &Value) -> Res<()> {
        let (_, o) = self.load(id)?;
        let mut o = o.as_object().cloned().unwrap_or_default();
        let empty = v.is_null() || *v == "" || *v == 0;
        let new = match key {
            "cpuId" | "gpuId" | "boardId" if !empty => { let c = match key { "cpuId" => "cpu", "gpuId" => "gpu", _ => "motherboard" }; if v.as_i64().map(|i| self.cat.get(i)).transpose()?.flatten().is_none_or(|p| p.category != c) { return bad("Choose a part from the list"); } v.clone() }
            "psuWatts" | "caseGpuMm" if !empty => { let (n, top) = (number(v, "The value")?, if key == "psuWatts" { 3000.0 } else { 1000.0 }); if n > top { return bad(format!("Enter a number up to {top}")); } jnum(n) }
            "disk" => v.as_str().filter(|d| disk_factor(d).is_some()).map_or(Value::Null, |d| json!(d)),
            "label" => json!(cut(&as_text(v), 80)),
            "cpuId" | "gpuId" | "boardId" | "psuWatts" | "caseGpuMm" => Value::Null, _ => return bad("Unknown field"),
        };
        o.insert(key.into(), new);
        self.db.run("UPDATE scans SET overrides=? WHERE id=?", (Value::Object(compact(o)).to_string(), id))?;
        Ok(())
    }
    pub fn build(&self, id: i64, profile: &str, picks: &[i64]) -> Res<Value> {
        let p = self.pc(id)?;
        let mut j = builder::review(&self.cat, &Prices::new(&self.db), &p, self.profile(profile)?, &builder::chosen(&self.cat, picks)?)?;
        let more = json!({"overrides": p.overrides, "laptop": p.laptop, "fixed": p.mobile, "now": {"cpu": p.cpu.name, "gpu": p.gpu.name, "ram": format!("{} GB {}", plain(p.ram_gb), p.ram_type), "storage": as_text(&p.scan["systemDisk"]["model"]), "motherboard": p.board_label()}});
        j.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        Ok(j)
    }
    pub fn browse(&self, id: i64, profile: &str, category: &str, picks: &[i64], q: &builder::Query) -> Res<Value> {
        if !BUILD_CATEGORIES.contains(&category) { return bad("Unknown part type"); }
        builder::browse(&self.cat, &Prices::new(&self.db), &self.pc(id)?, self.profile(profile)?, category, &builder::chosen(&self.cat, picks)?, q)
    }

    /// What the motherboard of a scan takes, or any board or chipset by name
    pub fn board(&self, id: i64, other: &str) -> Res<Value> {
        let prices = Prices::new(&self.db);
        if other.trim().is_empty() { boards::support(&self.cat, &prices, &boards::Target::Mine(&self.pc(id)?)) } else { boards::support(&self.cat, &prices, &boards::Target::Other(other)) }
    }

    // ---- parts ----
    pub fn part(&self, p: &Part) -> Value { let mut j = p.json(); j["market"] = price_json(&Prices::new(&self.db).of(p)); j }
    /// Whether any part of this type has a benchmark score
    pub fn has_scores(&self, category: &str) -> bool { self.db.one("SELECT 1 FROM parts WHERE category=? AND score IS NOT NULL LIMIT 1", [category], |_| Ok(())).ok().flatten().is_some() }
    pub fn currency(&self) -> String { self.db.setting("currency").as_str().unwrap_or("INR").into() }
    pub fn export(&self, category_id: &str) -> Res<PathBuf> {
        let Some(c) = category(category_id) else { return bad("Unknown part type") };
        let mut out = write_csv_row(&["category", "name", "brand", "score", "price", "url", "recommend"].iter().map(|s| s.to_string()).chain(c.fields.iter().map(|f| f.key.clone())).collect::<Vec<_>>());
        for p in self.cat.visible(&c.id)? {
            let first = [json!(p.category), json!(p.name), json!(p.brand), json!(p.score), json!(p.price), json!(p.url), json!(if p.recommend { "yes" } else { "" })];
            out += &write_csv_row(&first.iter().chain(c.fields.iter().map(|f| p.specs.get(&f.key).unwrap_or(&Value::Null))).map(cell).collect::<Vec<_>>());
        }
        let f = data_folder().join(format!("{}.csv", c.id));
        std::fs::write(&f, out)?;
        Ok(f)
    }
    /// A file dropped on the window: a scan of another PC, or a parts list
    pub fn open_file(&self, path: &std::path::Path) -> Res<String> {
        if std::fs::metadata(path)?.len() > 50 << 20 { return bad("That file is too large"); }
        let t = String::from_utf8_lossy(&std::fs::read(path)?).into_owned();
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")) { self.imports.start("csv", Some(t), None, true)?; return Ok("Importing parts. See the Parts page.".into()); }
        let v: Value = serde_json::from_str(&t).map_err(|_| Error::Input("Drop a scan file (.json) or a parts list (.csv)".into()))?;
        self.store(&v)?;
        self.changed();
        Ok("Scan added. Choose it on the Upgrade or Hardware page.".into())
    }
    pub fn importer_accepted(&self) -> bool { self.imports.accepted(&IMPORTERS[0]) }
}
/// How much graphics memory to fill: 80% of what is free now
pub fn vram_to_test(s: Option<&hw::sensors::Sample>) -> u64 {
    let known = s.and_then(|s| s.gpu()).and_then(|g| Some((g.total_mb?, g.used_mb.unwrap_or(0.0))));
    let from_scan = || hw::snapshot().ok().and_then(|s| s.gpus.iter().filter_map(|g| g.vram_gb).fold(None, |a: Option<f64>, v| Some(a.map_or(v, |a| a.max(v))))).map(|g| (g * 1024.0, 0.0));
    known.or_else(from_scan).map_or(512, |(t, u)| ((t - u) * 0.8).max(256.0) as u64)
}
fn now_month() -> u32 { let n = now(); n.get(..7).and_then(|m| m.replace('-', "").parse().ok()).unwrap_or(0) }
pub fn days_since(at: &str) -> f64 { let d = |s: &str| -> Option<i64> { let (y, m, d): (i64, i64, i64) = (s.get(..4)?.parse().ok()?, s.get(5..7)?.parse().ok()?, s.get(8..10)?.parse().ok()?); let y = if m <= 2 { y - 1 } else { y }; Some(365 * y + y / 4 - y / 100 + y / 400 + (153 * ((m + 9) % 12) + 2) / 5 + d) }; match (d(&now()), d(at)) { (Some(a), Some(b)) => (a - b) as f64, _ => 0.0 } }

// ---- optional sensor driver for Windows ----
/// Downloads the signed read-only modules for this processor from the PawnIO project. The driver itself refuses changed files.
#[cfg_attr(unix, allow(dead_code))]
pub fn get_modules(api: &str) -> Result<usize, String> {
    use std::io::Read;
    let agent = ureq::AgentBuilder::new().timeout_connect(std::time::Duration::from_secs(20)).timeout_read(std::time::Duration::from_secs(60)).build();
    let get = |u: &str, max: u64| -> Result<Vec<u8>, String> { let mut b = vec![]; agent.get(u).set("User-Agent", "pc-upgrade-advisor").call().map_err(|e| format!("Download failed: {e}"))?.into_reader().take(max).read_to_end(&mut b).map_err(|e| format!("Download failed: {e}"))?; Ok(b) };
    let v: Value = serde_json::from_slice(&get(api, 4 << 20)?).map_err(|e| e.to_string())?;
    let url = v["assets"].as_array().into_iter().flatten().filter_map(|a| a["browser_download_url"].as_str()).find(|u| u.ends_with(".zip")).ok_or("The PawnIO project page has no module archive now.")?;
    let want: &[&str] = if hw::cpuid::detect().vendor == "GenuineIntel" { &["IntelMSR.bin", "IntelMCHBAR.bin", "SmbusI801.bin"] } else { &["AMDFamily17.bin", "SmbusPIIX4.bin"] };
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(get(url, 64 << 20)?)).map_err(|e| format!("The archive could not be read: {e}"))?;
    let folder = data_folder().join("pawnio");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let mut n = 0;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        let name = f.name().rsplit(['/', '\\']).next().unwrap_or("").to_string();
        if let Some(w) = want.iter().find(|w| w.eq_ignore_ascii_case(&name)) { let mut b = vec![]; f.by_ref().take(4 << 20).read_to_end(&mut b).map_err(|e| e.to_string())?; std::fs::write(folder.join(w), b).map_err(|e| e.to_string())?; n += 1; }
    }
    if n < want.len() { return Err(format!("Only {n} of {} modules were in the archive.", want.len())); }
    Ok(n)
}
