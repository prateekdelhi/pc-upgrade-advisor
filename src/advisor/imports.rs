use super::{catalog::{Catalog, Counts, NewPart}, opendb};
use crate::models::*;
use serde_json::{Value, json};
use std::{sync::{Arc, atomic::{AtomicBool, Ordering}}, time::Duration};

pub struct License { pub name: &'static str, pub url: &'static str, pub summary: &'static str }
pub struct Importer { pub id: &'static str, pub label: &'static str, pub description: &'static str, pub input: &'static str, pub automatic: bool, pub license: Option<License> }
pub const IMPORTERS: [Importer; 2] = [
    Importer { id: "opendb", label: "BuildCores OpenDB", input: "folder-optional", automatic: true, description: "Downloads full specs for about 26,000 real parts: processors, graphics cards, motherboards, memory, storage, power supplies, cases and coolers. New current-generation chips wait in Review with an estimated score.",
        license: Some(License { name: "CC BY-NC-SA 4.0", url: "https://github.com/buildcores/buildcores-open-db/blob/main/NOTICE.md", summary: "Free for non-commercial use with credit to BuildCores OpenDB. Commercial use needs written permission from BuildCores." }) },
    Importer { id: "csv", label: "CSV file", input: "file", automatic: false, license: None, description: "Add or update many parts, scores or prices at once. Columns: category, name, brand, score, price, url, recommend, plus any field of that part type. Rows with the same name update the existing part." }];

/// A leading = + - @ would run as a formula in Excel, so such cells get a quote mark in front.
pub fn cell(v: &Value) -> String { let s = match v { Value::Array(a) => a.iter().map(as_text).collect::<Vec<_>>().join("; "), v => as_text(v) }; if s.starts_with(['=', '+', '-', '@', '\t']) { format!("'{s}") } else { s } }
fn csv(text: &str) -> Res<Vec<NewPart>> {
    let rows = read_csv(text);
    if rows.is_empty() { return bad("The file has no rows"); }
    rows.iter().enumerate().map(|(i, r)| -> Res<NewPart> {
        let get = |k: &str| r.get(k).map_or("", String::as_str);
        let one = || -> Res<NewPart> {
            let Some(c) = category(get("category")) else { return bad(format!("unknown category \"{}\". Use one of: {}", get("category"), categories().iter().map(|c| c.id.as_str()).collect::<Vec<_>>().join(", "))) };
            if get("name").is_empty() { return bad("name is empty"); }
            let amount = |k: &str| -> Res<Option<f64>> { if get(k).is_empty() { return Ok(None); } match get(k).parse::<f64>() { Ok(v) if v > 0.0 && v.is_finite() => Ok(Some(v)), _ => bad(format!("{k} must be a number above 0")) } };
            if !get("url").is_empty() && !crate::re!("(?i)^https?://").is_match(get("url")) { return bad("url must start with http:// or https://"); }
            let specs = r.iter().filter(|(k, _)| !["category", "name", "brand", "score", "price", "url", "recommend"].contains(&k.as_str())).map(|(k, v)| (k.clone(), json!(v))).collect();
            Ok(NewPart { category: c.id.clone(), name: get("name").into(), brand: get("brand").into(), specs: validate(c, &specs)?, score: if c.scored { amount("score")? } else { None }, score_source: Some("admin"), price: amount("price")?, url: get("url").into(), recommend: (!get("recommend").is_empty()).then(|| matches!(get("recommend").to_lowercase().as_str(), "1" | "yes" | "true")), ..Default::default() })
        };
        one().map_err(|e| Error::Input(format!("Row {}: {e}", i + 2)))
    }).collect()
}

#[derive(Clone)]
pub struct Imports { cat: Catalog, busy: Arc<AtomicBool> }
struct Release(Arc<AtomicBool>);
impl Drop for Release { fn drop(&mut self) { self.0.store(false, Ordering::SeqCst); } }
impl Imports {
    pub fn new(cat: Catalog) -> Imports { Imports { cat, busy: Default::default() } }
    pub fn runs(&self) -> Res<Vec<Value>> {
        self.cat.db.all("SELECT id,importer,started_at,finished_at,state,message,added,updated,skipped,version FROM import_runs ORDER BY id DESC LIMIT 15", [], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "importer": r.get::<_, String>(1)?, "started_at": r.get::<_, String>(2)?, "finished_at": r.get::<_, Option<String>>(3)?, "state": r.get::<_, String>(4)?, "message": r.get::<_, String>(5)?, "added": r.get::<_, i64>(6)?, "updated": r.get::<_, i64>(7)?, "skipped": r.get::<_, i64>(8)?, "version": r.get::<_, Option<String>>(9)?})))
    }
    pub fn accepted(&self, i: &Importer) -> bool { i.license.is_none() || self.cat.db.setting(&format!("license:{}", i.id)).is_string() }
    /// Runs in the background; progress is in the run record.
    pub fn start(&self, id: &str, content: Option<String>, folder: Option<String>, accept: bool) -> Res<i64> {
        let Some(imp) = IMPORTERS.iter().find(|i| i.id == id) else { return bad("Unknown import source") };
        if !self.accepted(imp) && !accept { return bad(format!("Accept the {} licence first", imp.license.as_ref().unwrap().name)); }
        if self.busy.swap(true, Ordering::SeqCst) { return bad("Another import is still running"); }
        let guard = Release(self.busy.clone());
        if !self.accepted(imp) { self.cat.db.set(&format!("license:{id}"), &json!(now()))?; }
        let run = self.cat.db.insert("INSERT INTO import_runs(importer,started_at,state) VALUES(?,?,'running')", (id, now()))?;
        let (me, id) = (self.clone(), id.to_string());
        std::thread::spawn(move || {
            let _guard = guard;
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| me.work(&id, run, content, folder))).unwrap_or(Err(Error::Other("The import stopped unexpectedly".into())));
            let (state, msg, n, v) = match r { Ok((m, n, v)) => ("done", m, n, v), Err(e) => ("failed", e.to_string(), Counts::default(), None) };
            let _ = me.cat.db.run("UPDATE import_runs SET state=?,message=?,added=?,updated=?,skipped=?,version=?,finished_at=? WHERE id=?", (state, msg, n.added, n.updated, n.skipped, v, now(), run));
        });
        Ok(run)
    }
    fn work(&self, id: &str, run: i64, content: Option<String>, folder: Option<String>) -> Res<(String, Counts, Option<String>)> {
        let progress = |m: &str| { let _ = self.cat.db.run("UPDATE import_runs SET message=? WHERE id=?", (m, run)); };
        let key = format!("version:{id}");
        let (parts, version) = if id == "csv" { (csv(content.as_deref().unwrap_or(""))?, None) } else {
            let old = self.cat.db.setting(&key);
            match opendb::run(folder.as_deref(), old.as_str().filter(|_| folder.is_none()), &progress)? { Some(x) => x, None => return Ok(("Already up to date".into(), Counts::default(), old.as_str().map(Into::into))) }
        };
        progress("Saving");
        let n = self.cat.import_all(id, &parts, id != "csv", id == "csv")?;
        if let Some(v) = &version { self.cat.db.set(&key, &json!(v))?; }
        Ok((String::new(), n, version))
    }
    /// Weekly refresh, only when switched on in admin and the licence was accepted there.
    pub fn schedule(&self) {
        let me = self.clone();
        std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(10)); loop { let _ = me.refresh(); std::thread::sleep(Duration::from_secs(6 * 3600)); } });
    }
    fn refresh(&self) -> Res<()> {
        if self.cat.db.setting("autoUpdate") != true { return Ok(()); }
        for i in IMPORTERS.iter().filter(|i| i.automatic && self.accepted(i)) {
            let last: Option<String> = self.cat.db.one("SELECT max(started_at) FROM import_runs WHERE importer=? AND state='done'", [i.id], |r| r.get(0))?.flatten();
            if last.is_none_or(|l| l < stamp(millis() - 7 * 86_400_000)) { self.start(i.id, None, None, false)?; break; }
        }
        Ok(())
    }
}
