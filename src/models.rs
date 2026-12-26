//! Shared types: part types (categories), specs and small helpers.
use serde_json::{Map, Value, json};
use std::{collections::HashMap, sync::OnceLock, time::{SystemTime, UNIX_EPOCH}};

pub type Specs = Map<String, Value>;
#[macro_export]
macro_rules! re { ($p:expr) => {{ static R: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new($p).unwrap()); &*R }}; }

#[derive(Debug)]
pub enum Error { /** A mistake in what the user sent; shown to them */ Input(String), Other(String) }
pub type Res<T> = Result<T, Error>;
pub fn bad<T>(m: impl Into<String>) -> Res<T> { Err(Error::Input(m.into())) }
impl std::fmt::Display for Error { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { match self { Error::Input(m) | Error::Other(m) => f.write_str(m) } } }
impl From<rusqlite::Error> for Error { fn from(e: rusqlite::Error) -> Self { Error::Other(format!("Database: {e}")) } }
impl From<std::io::Error> for Error { fn from(e: std::io::Error) -> Self { Error::Other(e.to_string()) } }
impl From<serde_json::Error> for Error { fn from(e: serde_json::Error) -> Self { Error::Other(e.to_string()) } }

pub struct Field { pub key: String, pub label: String, pub kind: String, pub options: Vec<String> }
/// One part type. Forms, validation, search and detail pages follow from its entry in part-types.json.
pub struct Category { pub id: String, pub label: String, pub scored: bool, pub score_label: String, pub fields: Vec<Field>, pub json: Value }
static CATEGORIES: OnceLock<Vec<Category>> = OnceLock::new();
/// `extra` is an optional file of the same shape that adds part types, or fields to an existing type.
pub fn load_categories(extra: Option<&str>) -> Result<(), String> {
    let mut all: Vec<Value> = serde_json::from_str(include_str!("../assets/part-types.json")).unwrap();
    if let Some(t) = extra {
        for c in serde_json::from_str::<Vec<Value>>(t).map_err(|e| format!("part-types.json: {e}"))? {
            let id = c["id"].as_str().unwrap_or("").to_string();
            if !re!("^[a-z][a-z0-9-]{1,30}$").is_match(&id) || !c["fields"].is_array() || c["label"].as_str().is_none() { return Err(format!("part-types.json: \"{id}\" needs an id in small letters, a label and a list of fields")); }
            for f in c["fields"].as_array().unwrap() { if f["key"].as_str().is_none() || f["label"].as_str().is_none() || !matches!(f["type"].as_str(), Some("number" | "text" | "bool" | "list" | "select")) { return Err(format!("part-types.json: a field of \"{id}\" needs key, label and a type (number, text, bool, list or select)")); } }
            if let Some(old) = all.iter_mut().find(|o| o["id"] == c["id"]) { let more = c["fields"].as_array().unwrap().iter().filter(|f| !old["fields"].as_array().unwrap().iter().any(|o| o["key"] == f["key"])).cloned().collect::<Vec<_>>(); old["fields"].as_array_mut().unwrap().extend(more); }
            else { all.push(json!({"id": id, "label": c["label"], "scored": false, "scoreLabel": "", "fields": c["fields"]})); }
        }
    }
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    let _ = CATEGORIES.set(all.into_iter().map(|c| Category { id: s(&c["id"]), label: s(&c["label"]), scored: c["scored"] == true, score_label: s(&c["scoreLabel"]), fields: c["fields"].as_array().unwrap().iter().map(|f| Field { key: s(&f["key"]), label: s(&f["label"]), kind: s(&f["type"]), options: f["options"].as_array().into_iter().flatten().map(s).collect() }).collect(), json: c }).collect());
    Ok(())
}
pub fn categories() -> &'static [Category] { if CATEGORIES.get().is_none() { let _ = load_categories(None); } CATEGORIES.get().unwrap() }
pub fn category(id: &str) -> Option<&'static Category> { categories().iter().find(|c| c.id == id) }

/// 8.0 -> "8"
pub fn plain(n: f64) -> String { format!("{n}") }
/// Whole numbers are stored without a decimal point
pub fn jnum(n: f64) -> Value { if n.fract() == 0.0 && n.abs() < 9e15 { json!(n as i64) } else { json!(n) } }
pub fn tidy(v: Value) -> Value {
    match v { Value::Number(n) => n.as_f64().map_or(Value::Number(n), jnum), Value::Array(a) => a.into_iter().map(tidy).collect(), Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, tidy(v))).collect()), v => v }
}
pub fn compact(s: Specs) -> Specs { s.into_iter().filter(|(_, v)| !(v.is_null() || v == "" || v.as_array().is_some_and(Vec::is_empty))).collect() }
/// Python-like reading of loosely typed specs
pub trait Get { fn n(&self, k: &str) -> Option<f64>; /** a number above zero */ fn some(&self, k: &str) -> Option<f64> { self.n(k).filter(|v| *v != 0.0) } fn t(&self, k: &str) -> &str; fn yes(&self, k: &str) -> bool; fn all(&self, k: &str) -> Vec<String>; }
impl Get for Specs {
    fn n(&self, k: &str) -> Option<f64> { self.get(k)?.as_f64() }
    fn t(&self, k: &str) -> &str { self.get(k).and_then(Value::as_str).unwrap_or("") }
    fn yes(&self, k: &str) -> bool { self.get(k).is_some_and(|v| v == true) }
    fn all(&self, k: &str) -> Vec<String> { self.get(k).and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect() }
}
pub fn as_text(v: &Value) -> String { match v { Value::Null => String::new(), Value::String(s) => s.clone(), Value::Bool(b) => b.to_string(), Value::Number(n) => n.as_f64().map_or(n.to_string(), plain), v => v.to_string() } }
pub fn cut(s: &str, n: usize) -> String { s.trim().chars().take(n).collect::<String>().trim().into() }
pub fn number(v: &Value, label: &str) -> Res<f64> {
    let n = match v { Value::Number(n) => n.as_f64(), Value::String(s) => s.trim().parse().ok(), _ => None };
    match n { Some(n) if (0.0..f64::INFINITY).contains(&n) => Ok(n), _ => bad(format!("{label} must be a positive number")) }
}
/// Checks values against the part type's fields. Unknown keys are rejected so typing mistakes do not vanish.
pub fn validate(c: &Category, specs: &Specs) -> Res<Specs> {
    let mut out = Specs::new();
    for (k, v) in specs {
        if v.is_null() || v == "" { continue; }
        let Some(f) = c.fields.iter().find(|f| f.key == *k) else { return bad(format!("{} has no field \"{k}\"", c.label)) };
        out.insert(k.clone(), match f.kind.as_str() {
            "number" => jnum(number(v, &f.label)?),
            "bool" => json!(matches!(as_text(v).to_lowercase().as_str(), "true" | "yes" | "1")),
            "list" => { let all: Vec<String> = match v { Value::Array(a) => a.iter().map(as_text).collect(), v => as_text(v).split([',', ';']).map(String::from).collect() }; json!(all.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>()) }
            "select" => { let t = as_text(v); if !f.options.contains(&t) { return bad(format!("{} must be one of: {}", f.label, f.options.join(", "))); } json!(t) }
            _ => json!(cut(&as_text(v), 300)),
        });
    }
    Ok(compact(out))
}

fn civil(days: i64) -> (i64, i64, i64) { let z = days + 719_468; let era = z.div_euclid(146_097); let d = z.rem_euclid(146_097); let y = (d - d / 1460 + d / 36_524 - d / 146_096) / 365; let n = d - (365 * y + y / 4 - y / 100); let m = (5 * n + 2) / 153; (y + era * 400 + i64::from(m >= 10), if m < 10 { m + 3 } else { m - 9 }, n - (153 * m + 2) / 5 + 1) }
pub fn stamp(ms: i64) -> String { let (s, (y, m, d)) = (ms.div_euclid(1000), civil(ms.div_euclid(86_400_000))); format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", s.rem_euclid(86_400) / 3600, s.rem_euclid(3600) / 60, s.rem_euclid(60), ms.rem_euclid(1000)) }
pub fn millis() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64) }
pub fn now() -> String { stamp(millis()) }

/// First row = column names
pub fn read_csv(text: &str) -> Vec<HashMap<String, String>> {
    let (mut rows, mut row, mut cell, mut quoted, mut it) = (vec![], vec![], String::new(), false, text.trim_start_matches('\u{feff}').chars().peekable());
    while let Some(c) = it.next() {
        match c {
            '"' if quoted => if it.peek() == Some(&'"') { cell.push('"'); it.next(); } else { quoted = false; },
            '"' if cell.is_empty() => quoted = true,
            ',' if !quoted => row.push(std::mem::take(&mut cell)),
            '\r' | '\n' if !quoted => { row.push(std::mem::take(&mut cell)); rows.push(std::mem::take(&mut row)); }
            c => cell.push(c),
        }
    }
    row.push(cell); rows.push(row);
    let mut rows = rows.into_iter().filter(|r| r.iter().any(|c| !c.trim().is_empty()));
    let Some(head) = rows.next() else { return vec![] };
    rows.map(|r| head.iter().enumerate().map(|(i, h)| (h.trim().to_string(), r.get(i).map_or(String::new(), |c| c.trim().to_string()))).collect()).collect()
}
pub fn write_csv_row(cells: &[String]) -> String { cells.iter().map(|c| if c.contains([',', '"', '\n', '\r']) { format!("\"{}\"", c.replace('"', "\"\"")) } else { c.clone() }).collect::<Vec<_>>().join(",") + "\r\n" }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn helpers() {
        assert_eq!((stamp(0), stamp(1_798_243_200_123)), ("1970-01-01T00:00:00.000Z".into(), "2026-12-26T00:00:00.123Z".into()));
        assert_eq!(stamp(1_709_164_800_000), "2024-02-29T00:00:00.000Z");
        assert_eq!((plain(8.0), plain(8.5), jnum(26962.0).to_string()), ("8".into(), "8.5".into(), "26962".into()));
        let r = read_csv("\u{feff}a,b\r\n\"x, \"\"y\"\"\",2\r\n\r\nz\n");
        assert_eq!((r.len(), r[0]["a"].as_str(), r[1]["b"].as_str()), (2, "x, \"y\"", ""));
        let c = category("ram").unwrap();
        let v = |j: Value| validate(c, j.as_object().unwrap());
        assert_eq!(Value::Object(v(json!({"type": "DDR4", "totalGB": "16", "registered": "no", "cas": ""})).unwrap()), json!({"type": "DDR4", "totalGB": 16, "registered": false}));
        assert!(v(json!({"colour": "red"})).is_err() && v(json!({"totalGB": -1})).is_err() && v(json!({"form": "X"})).is_err());
    }
}
