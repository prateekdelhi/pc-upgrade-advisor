use super::{estimate, names::{derive, features, is_current, key_for}};
use crate::{db::Db, models::*};
use rusqlite::{Row, types::Value as Sql};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub id: i64, pub category: String, pub name: String, pub brand: String, pub key: String, pub specs: Specs, pub extra: Specs, pub score: Option<f64>, pub score_source: Option<String>, pub price: Option<f64>, pub url: String,
    pub recommend: bool, pub status: String, pub locked: bool, pub source: String, pub source_id: Option<String>, pub created_at: String, pub updated_at: String,
}
impl Part {
    pub fn estimated(&self) -> bool { self.score_source.as_deref() == Some("estimated") }
    pub fn json(&self) -> Value {
        json!({"id": self.id, "category": self.category, "name": self.name, "brand": self.brand, "key": self.key, "specs": self.specs, "extra": self.extra, "score": self.score.map(jnum), "scoreSource": self.score_source, "price": self.price.map(jnum), "url": self.url,
            "recommend": self.recommend, "status": self.status, "locked": self.locked, "source": self.source, "sourceId": self.source_id, "createdAt": self.created_at, "updatedAt": self.updated_at})
    }
}
fn map(s: String) -> Specs { serde_json::from_str::<Map<String, Value>>(&s).unwrap_or_default() }
fn part(r: &Row) -> rusqlite::Result<Part> {
    Ok(Part { id: r.get("id")?, category: r.get("category")?, name: r.get("name")?, brand: r.get("brand")?, key: r.get("key")?, specs: map(r.get("specs")?), extra: map(r.get("extra")?), score: r.get("score")?, score_source: r.get("score_source")?, price: r.get("price")?, url: r.get("url")?,
        recommend: r.get("recommend")?, status: r.get("status")?, locked: r.get("locked")?, source: r.get("source")?, source_id: r.get("source_id")?, created_at: r.get("created_at")?, updated_at: r.get("updated_at")? })
}
fn dumps(s: &Specs) -> String { Value::Object(s.clone()).to_string() }

/// A part on its way into the catalogue
#[derive(Default, Clone, Debug)]
pub struct NewPart { pub category: String, pub name: String, pub brand: String, pub specs: Specs, pub extra: Specs, pub score: Option<f64>, pub score_source: Option<&'static str>, pub price: Option<f64>, pub url: String, pub recommend: Option<bool>, pub source_id: Option<String> }
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Counts { pub added: i64, pub updated: i64, pub skipped: i64 }

#[derive(Clone)]
pub struct Catalog { pub db: Db }
impl Catalog {
    pub fn get(&self, id: i64) -> Res<Option<Part>> { self.db.one("SELECT * FROM parts WHERE id=?", [id], part) }
    pub fn by_key(&self, category: &str, key: &str) -> Res<Vec<Part>> { self.db.all("SELECT * FROM parts WHERE category=? AND key=? AND status<>'hidden'", [category, key], part) }
    pub fn scored(&self, category: &str) -> Res<Vec<Part>> { self.db.all("SELECT * FROM parts WHERE category=? AND score IS NOT NULL AND status<>'hidden'", [category], part) }
    pub fn active(&self, category: &str) -> Res<Vec<Part>> { self.db.all("SELECT * FROM parts WHERE category=? AND status='active'", [category], part) }
    pub fn visible(&self, category: &str) -> Res<Vec<Part>> { self.db.all("SELECT * FROM parts WHERE category=? AND status<>'hidden' ORDER BY name", [category], part) }
    pub fn cards(&self, key: &str) -> Res<Vec<Part>> { self.db.all("SELECT * FROM parts WHERE category='gpu-card' AND status<>'hidden' AND key LIKE ?", [format!("%{key}%")], part) }

    pub fn search(&self, category: &str, text: &str, filter: &str, page: i64, size: i64, admin: bool) -> Res<(i64, i64, i64, Vec<Part>)> {
        let (mut w, mut args) = (vec![], vec![]);
        if !category.is_empty() { w.push("category=?".to_string()); args.push(Sql::Text(category.into())); }
        for t in text.to_lowercase().split_whitespace().take(8) {
            w.push("(lower(name) LIKE ? ESCAPE '\\' OR key LIKE ? ESCAPE '\\')".into());
            let t = format!("%{}%", t.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
            args.extend([Sql::Text(t.clone()), Sql::Text(t)]);
        }
        w.push(match filter { "review" => "status='review'", "hidden" if admin => "status='hidden'", _ => "status<>'hidden'" }.into());
        match filter { "recommended" => w.push("recommend=1".into()), "noscore" => w.push("score IS NULL AND category IN ('cpu','gpu')".into()), "estimated" => w.push("score_source='estimated'".into()), _ => {} }
        let (sql, size, page) = (w.join(" AND "), if size > 0 { size.min(200) } else { 50 }, page.max(1));
        let total = self.db.one(&format!("SELECT count(*) FROM parts WHERE {sql}"), rusqlite::params_from_iter(args.clone()), |r| r.get(0))?.unwrap_or(0);
        args.extend([Sql::Integer(size), Sql::Integer((page - 1).saturating_mul(size))]);
        Ok((total, page, size, self.db.all(&format!("SELECT * FROM parts WHERE {sql} ORDER BY score DESC NULLS LAST, name LIMIT ? OFFSET ?"), rusqlite::params_from_iter(args), part)?))
    }
    pub fn counts(&self) -> Res<Vec<Value>> {
        self.db.all("SELECT category, count(*), sum(status='review'), sum(recommend) FROM parts WHERE status<>'hidden' GROUP BY category", [], |r| Ok(json!({"category": r.get::<_, String>(0)?, "total": r.get::<_, i64>(1)?, "review": r.get::<_, i64>(2)?, "recommended": r.get::<_, i64>(3)?})))
    }

    // ---- admin changes ----
    /// Create or edit. An edited part is locked, so later imports leave it alone.
    pub fn save(&self, data: &Value, id: Option<i64>) -> Res<Part> {
        let old = match id { Some(i) => Some(self.get(i)?.ok_or(Error::Input("That part no longer exists".into()))?), None => None };
        let want = old.as_ref().map_or_else(|| as_text(&data["category"]), |o| o.category.clone());
        let Some(cat) = category(&want) else { return bad(format!("Unknown part type \"{want}\"")) };
        let name = cut(&as_text(&data["name"]), 200);
        if name.is_empty() { return bad("Name is required"); }
        let specs = compact(derive(&cat.id, &name, validate(cat, data["specs"].as_object().unwrap_or(&Map::new()))?));
        let amount = |k: &str, label: &str| -> Res<Option<f64>> { if data[k].is_null() || data[k] == "" { Ok(None) } else { number(&data[k], label).map(Some) } };
        let score = if cat.scored { amount("score", &cat.score_label)? } else { None };
        if score == Some(0.0) { return bad("Score must be above 0"); }
        let price = amount("price", "Price")?;
        let url = as_text(&data["url"]).trim().to_string();
        if !url.is_empty() && !crate::re!("(?i)^https?://").is_match(&url) { return bad("Link must start with http:// or https://"); }
        let key = key_for(&cat.id, &name);
        if cat.scored && let Some(c) = self.by_key(&cat.id, &key)?.into_iter().find(|p| Some(p.id) != id && p.specs.n("vramGB") == specs.n("vramGB")) { return bad(format!("\"{}\" is already in the catalogue. Edit that one instead.", c.name)); }
        let source = score.map(|s| match &old { Some(o) if o.score == Some(s) => o.score_source.clone().unwrap_or("admin".into()), _ => "admin".into() });
        let (rec, brand) = (data["recommend"] == true, cut(&as_text(&data["brand"]), 80));
        let id = match &old {
            Some(o) => { self.db.run("UPDATE parts SET name=?,brand=?,key=?,specs=?,score=?,score_source=?,price=?,url=?,recommend=?,status=?,locked=1,updated_at=? WHERE id=?", (name, brand, key, dumps(&specs), score, source, price, url, rec, if o.status == "hidden" { "hidden" } else { "active" }, now(), o.id))?; o.id }
            None => self.db.insert("INSERT INTO parts(category,name,brand,key,specs,score,score_source,price,url,recommend,locked,source,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,1,'admin',?,?)", (&cat.id, name, brand, key, dumps(&specs), score, source, price, url, rec, now(), now()))?,
        };
        if cat.scored { self.estimate_scores()?; }
        Ok(self.get(id)?.unwrap())
    }
    pub fn set_price(&self, id: i64, v: &Value) -> Res<()> {
        if self.get(id)?.is_none() { return bad("That part no longer exists"); }
        let p = if v.is_null() || v == "" { None } else { Some(number(v, "Price")?).filter(|p| *p > 0.0) };
        self.db.run("UPDATE parts SET price=?, updated_at=? WHERE id=?", (p, now(), id))?;
        Ok(())
    }
    pub fn review(&self, id: i64, recommend: bool) -> Res<Option<Part>> { self.db.run("UPDATE parts SET status='active', recommend=?, updated_at=? WHERE id=?", (recommend, now(), id))?; self.get(id) }
    /// Imported parts are hidden, not deleted, or the next import would bring them back.
    pub fn remove(&self, id: i64) -> Res<()> {
        if let Some(p) = self.get(id)? { self.db.run(if p.source == "admin" { "DELETE FROM parts WHERE id=?" } else { "UPDATE parts SET status='hidden', recommend=0 WHERE id=?" }, [id])?; }
        Ok(())
    }
    pub fn restore(&self, id: i64) -> Res<()> { self.db.run("UPDATE parts SET status='active' WHERE id=?", [id])?; Ok(()) }

    // ---- importing ----
    /// Adds or merges imported parts in one transaction.
    pub fn import_all(&self, source: &str, parts: &[NewPart], review: bool, overwrite: bool) -> Res<Counts> {
        self.db.transaction(|| {
            let mut n = Counts::default();
            for p in parts { match self.import_one(source, p, review, overwrite)? { 'a' => n.added += 1, 'u' => n.updated += 1, _ => n.skipped += 1 } }
            self.estimate_scores()?;
            Ok(n)
        })
    }
    fn import_one(&self, source: &str, p: &NewPart, review: bool, overwrite: bool) -> Res<char> {
        let Some(cat) = category(&p.category).filter(|_| !p.name.is_empty()) else { return Ok('s') };
        let (key, specs) = (key_for(&cat.id, &p.name), compact(p.specs.clone()));
        let full = compact(derive(&cat.id, &p.name, specs.clone()));
        let vram = full.n("vramGB");
        let mut old = match &p.source_id { Some(i) => self.db.one("SELECT * FROM parts WHERE source=? AND source_id=?", [source, i], part)?, None => None };
        if old.is_none() && (cat.scored || p.source_id.is_none()) {
            let same = self.db.all("SELECT * FROM parts WHERE category=? AND key=?", [&cat.id, &key], part)?;
            old = same.iter().find(|s| s.specs.n("vramGB") == vram).or_else(|| if cat.id == "gpu" { same.iter().find(|s| s.specs.n("vramGB").is_none() || vram.is_none()) } else { same.first() }).cloned();
        }
        let (extra, src) = (compact(p.extra.clone()), p.score_source.unwrap_or("measured"));
        let Some(old) = old else {
            let status = if review && is_current(&cat.id, &key, &full) { "review" } else { "active" };
            self.db.run("INSERT INTO parts(category,name,brand,key,specs,extra,score,score_source,price,url,recommend,status,source,source_id,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                (&cat.id, &p.name, &p.brand, &key, dumps(&full), dumps(&extra), p.score, p.score.map(|_| src), p.price, &p.url, p.recommend.unwrap_or(false), status, source, &p.source_id, now(), now()))?;
            return Ok('a');
        };
        if (old.locked || old.status == "hidden") && !overwrite { return Ok('s'); }
        let take = p.score.is_some() && (overwrite || old.score.is_none() || old.estimated());
        let mut new = old.clone();
        if !p.brand.is_empty() { new.brand = p.brand.clone(); }
        // Curated values win over other sources
        let (mut low, high) = if overwrite || old.source == source { (old.specs.clone(), specs) } else { (specs, old.specs.clone()) };
        low.extend(high);
        new.specs = low;
        if !p.extra.is_empty() { new.extra = extra; }
        if take { new.score = p.score; new.score_source = Some(src.into()); }
        if p.price.is_some() { new.price = p.price; }
        if !p.url.is_empty() { new.url = p.url.clone(); }
        if let Some(r) = p.recommend { new.recommend = r; }
        if new == old { return Ok('s'); }
        self.db.run("UPDATE parts SET brand=?,specs=?,extra=?,score=?,score_source=?,price=?,url=?,recommend=?,locked=?,updated_at=? WHERE id=?", (&new.brand, dumps(&new.specs), dumps(&new.extra), new.score, &new.score_source, new.price, &new.url, new.recommend, overwrite || old.locked, now(), old.id))?;
        Ok('u')
    }
    /// Fills missing scores from specs and refreshes earlier estimates. Never touches measured or admin scores.
    pub fn estimate_scores(&self) -> Res<()> {
        for cat in ["cpu", "gpu"] {
            let every = self.db.all("SELECT * FROM parts WHERE category=?", [cat], part)?;
            let known: Vec<(&Part, f64)> = every.iter().filter(|p| !p.estimated()).filter_map(|p| Some((p, p.score.filter(|s| *s > 0.0)?))).collect();
            if known.is_empty() { continue; }
            let rows: Vec<(Vec<f64>, f64)> = known.iter().filter(|x| x.1 > 2500.0).filter_map(|(p, s)| Some((features(cat, &p.specs, &p.brand)?, *s))).collect();
            let (weights, top) = (estimate::fit(&rows), known.iter().map(|x| x.1).fold(0.0, f64::max) * 1.15);
            let mut twins: HashMap<&str, f64> = HashMap::new();
            for (p, s) in &known { twins.entry(&p.key).or_insert(*s); } // same chip with another memory size
            for p in &every {
                if p.score.is_some_and(|s| s > 0.0) && !p.estimated() { continue; }
                let guess = twins.get(p.key.as_str()).copied().or_else(|| Some(estimate::predict(weights.as_ref()?, &features(cat, &p.specs, &p.brand)?).min(top).round_ties_even()));
                if let Some(s) = guess.filter(|s| *s > 0.0 && Some(*s) != p.score) { self.db.run("UPDATE parts SET score=?, score_source='estimated' WHERE id=?", (s, p.id))?; }
            }
        }
        Ok(())
    }

    /// Adds parts from the built-in list that this catalogue has not had yet, so app updates also reach an existing catalogue.
    pub fn seed(&self) -> Res<()> {
        let mut have = HashSet::new();
        for (c, k, n) in self.db.all("SELECT category, key, name FROM parts WHERE source='seed'", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))? { if c != "gpu" { have.insert((c.clone(), k)); } have.insert((c, n)); }
        let mut parts = vec![];
        for r in read_csv(include_str!("../../assets/seed.csv")) {
            let (c, name) = (category(&r["category"]).unwrap(), &r["name"]);
            if have.contains(&(c.id.clone(), name.clone())) || have.contains(&(c.id.clone(), key_for(&c.id, name))) { continue; }
            let specs = c.fields.iter().filter_map(|f| r.get(&f.key).filter(|v| !v.is_empty()).map(|v| (f.key.clone(), json!(v)))).collect();
            parts.push(NewPart { category: c.id.clone(), name: name.clone(), brand: r["brand"].clone(), recommend: Some(r["recommend"] == "1"), specs: validate(c, &specs)?, ..Default::default() });
        }
        if !parts.is_empty() { self.import_all("seed", &parts, false, false)?; }
        Ok(())
    }
}
