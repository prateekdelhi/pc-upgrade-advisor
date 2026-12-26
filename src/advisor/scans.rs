use crate::{models::*, re};
use serde_json::{Value, json};

/// Keeps only known fields, so uploaded files cannot store anything unexpected.
pub fn check(s: &Value) -> Res<Value> {
    if !s["ram"].is_object() || s["cpu"]["name"].as_str().unwrap_or("").is_empty() { return bad("This is not a scan file from this app"); }
    let text = |v: &Value, n: usize| as_text(v).chars().take(n).collect::<String>();
    let num = |v: &Value| match v { Value::Number(n) => n.as_f64(), Value::String(t) => t.trim().parse().ok(), Value::Bool(b) => Some(f64::from(u8::from(*b))), _ => None }.filter(|n| n.is_finite()).map(|n| n.max(0.0));
    let some = |v: &Value| num(v).filter(|n| *n > 0.0).map(jnum);
    let items = |v: &Value| -> Vec<Value> { match v { Value::Array(a) => a.iter().take(32).filter(|x| x.is_object()).cloned().collect(), Value::Object(_) => vec![v.clone()], _ => vec![] } };
    let when = as_text(&s["scannedAt"]);
    let when = if re!(r"^\d{4}-\d\d-\d\dT\d\d:\d\d(:\d\d(\.\d{1,9})?)?(Z|[+-]\d\d:\d\d)?$").is_match(&when) { when } else { now() };
    let (d, v, r) = (&s["systemDisk"], &s["systemVolume"], &s["ram"]);
    let sticks: Vec<Value> = items(&r["sticks"]).iter().filter(|x| num(&x["gb"]).is_some_and(|g| g > 0.0)).map(|x| json!({"gb": some(&x["gb"]), "type": text(&x["type"], 12), "rated": num(&x["rated"]).map(jnum), "speed": num(&x["speed"]).map(jnum), "sodimm": x["sodimm"] == true})).collect();
    Ok(json!({
        "scannedAt": when, "host": text(&s["host"], 80), "os": text(&s["os"], 200), "laptop": s["laptop"] == true, "board": {"brand": text(&s["board"]["brand"], 200), "model": text(&s["board"]["model"], 200)},
        "cpu": {"name": text(&s["cpu"]["name"], 200), "cores": num(&s["cpu"]["cores"]).map(jnum), "threads": num(&s["cpu"]["threads"]).map(jnum)}, "gpus": items(&s["gpus"]).iter().map(|g| json!({"name": text(&g["name"], 200), "vramGB": some(&g["vramGB"])})).collect::<Vec<_>>(),
        "ram": {"totalGB": jnum(num(&r["totalGB"]).unwrap_or(0.0)), "usedPct": num(&r["usedPct"]).map(jnum), "slots": some(&r["slots"]), "sticks": sticks},
        "systemDisk": d.as_object().filter(|d| !d.is_empty()).map(|_| json!({"model": text(&d["model"], 200), "media": text(&d["media"], 30), "bus": text(&d["bus"], 30), "health": text(&d["health"], 40), "sizeGB": num(&d["sizeGB"]).map(jnum)})),
        "notes": s["notes"].as_array().into_iter().flatten().take(10).map(|n| text(n, 400)).collect::<Vec<_>>(),
        "systemVolume": v.as_object().filter(|v| !v.is_empty()).map(|_| json!({"letter": text(&v["letter"], 40), "sizeGB": jnum(num(&v["sizeGB"]).unwrap_or(0.0)), "freeGB": jnum(num(&v["freeGB"]).unwrap_or(0.0))})),
        "hw": sheet(&s["hw"])}))
}
/// The detail pages hold only text, in a fixed shape
fn sheet(h: &Value) -> Value {
    let t = |v: &Value| json!(as_text(v).chars().take(500).collect::<String>());
    let line = |v: &Value| -> Value { v.as_array().into_iter().flatten().take(12).map(t).collect() };
    let lines = |v: &Value, n: usize| -> Value { v.as_array().into_iter().flatten().take(n).map(line).collect() };
    let table = |v: &Value| json!({"head": line(&v["head"]), "rows": lines(&v["rows"], 64)});
    if !h["tabs"].is_array() { return Value::Null; }
    let tabs: Vec<Value> = h["tabs"].as_array().unwrap().iter().take(16).map(|x| {
        let sections: Vec<Value> = x["sections"].as_array().into_iter().flatten().take(64).map(|s| { let mut o = json!({"title": t(&s["title"])}); if s["rows"].is_array() { o["rows"] = lines(&s["rows"], 80); } if s["table"].is_object() { o["table"] = table(&s["table"]); } if s["bus"].is_string() { o["bus"] = t(&s["bus"]); } o }).collect();
        let mut o = json!({"id": t(&x["id"]), "label": t(&x["label"]), "sections": sections, "notes": line(&x["notes"])});
        for k in ["live", "choose"] { if x[k].is_string() { o[k] = t(&x[k]); } }
        o
    }).collect();
    json!({"tabs": tabs, "access": t(&h["access"]), "machine": t(&h["machine"])})
}
