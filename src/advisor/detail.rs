//! Adds catalogue facts to the hardware pages where the hardware itself does not say.
use super::{catalog::Catalog, names::{gpu_key, parse_cpu, cpu_key}, pc::{Pc, find_gpu}};
use crate::{hw::names::gpu_memory, models::*};
use serde_json::{Value, json};

fn add(section: &mut Value, label: &str, value: Option<String>, source: &str) {
    let Some(rows) = section["rows"].as_array_mut() else { return };
    if let Some(v) = value.filter(|v| !v.is_empty()) && !rows.iter().any(|r| r[0] == label) { rows.push(json!([label, v, source])); }
}
/// Usual power class of Intel processors, from the letters at the end of the name
fn typical_tdp(name: &str) -> Option<&'static str> {
    let key = cpu_key(name);
    let i = parse_cpu(&key).filter(|i| i.fam == "i" && i.gen_ >= 6)?;
    let end = key.trim_end_matches('f');
    Some(match i.cls { 'U' => "15 W", 'P' => "28 W", 'H' => "45 W", _ if end.ends_with('t') => "35 W", _ if end.ends_with('k') || end.ends_with("ks") => match i.gen_ { 6 | 7 => "91 W", 8 | 9 => "95 W", _ => "125 W" }, _ if key.ends_with(|c: char| c.is_ascii_digit() || c == 'f') => "65 W", _ => return None })
}
pub fn sheet(cat: &Catalog, pc: &Pc) -> Res<Value> {
    let mut h = pc.scan["hw"].clone();
    let Some(tabs) = h["tabs"].as_array_mut() else { return Ok(Value::Null) };
    let w = |s: &Specs, k: &str, unit: &str| s.some(k).map(|v| format!("{} {unit}", plain(v)).trim().to_string());
    for t in tabs {
        match t["id"].as_str().unwrap_or("") {
            "cpu" => if let Some(s) = t["sections"].get_mut(0) {
                let c = pc.cpu.specs();
                add(s, "Socket", Some(c.t("socket").into()), "from the parts catalogue");
                add(s, "Code name", Some(c.t("architecture").into()), "from the parts catalogue");
                add(s, "Process", Some(c.t("process").into()), "from the parts catalogue");
                add(s, "Power (TDP)", w(c, "tdp", "W"), "from the parts catalogue");
                add(s, "Power (TDP)", typical_tdp(&pc.cpu.name).map(Into::into), "typical for this model line");
                add(s, "Integrated graphics", Some(c.t("igpu").into()), "from the parts catalogue");
                add(s, "CPU Mark", pc.cpu.score.map(plain), if pc.cpu.estimated { "estimated" } else { "from the parts catalogue" });
            },
            "board" => if let (Some(s), Some(b)) = (t["sections"].get_mut(0), &pc.board) {
                for (l, k) in [("Chipset", "chipset"), ("Size", "formFactor"), ("Memory type", "ramType"), ("PCIe slots", "pcie"), ("Ethernet", "ethernet"), ("Wi-Fi", "wifi")] { add(s, l, Some(b.specs.t(k).into()), "from the parts catalogue"); }
                for (l, k, u) in [("Memory slots", "ramSlots", ""), ("Maximum memory", "maxRamGB", "GB"), ("M.2 slots", "m2Slots", ""), ("SATA ports", "sataPorts", "")] { add(s, l, w(&b.specs, k, u), "from the parts catalogue"); }
            },
            "gpu" => for s in t["sections"].as_array_mut().into_iter().flatten() {
                let name = as_text(&s["title"]);
                let vram = s["rows"].as_array().and_then(|r| r.iter().find(|r| r[0] == "Memory size")).and_then(|r| r[1].as_str()?.split(' ').next()?.parse().ok());
                let f = find_gpu(cat, &name, vram)?;
                let (g, built) = (f.specs(), f.integrated);
                for (l, k, u) in [("Memory size", "vramGB", "GB"), ("Memory bus", "busBits", "bit"), ("Shader cores", "coreCount", ""), ("Base clock", "baseMHz", "MHz"), ("Boost clock", "boostMHz", "MHz"), ("Power (TDP)", "tdp", "W")] { if l != "Memory size" || !built { add(s, l, w(g, k, u), "from the parts catalogue"); } }
                add(s, "Memory type", Some(g.t("vramType").into()), "from the parts catalogue");
                if built { add(s, "Memory type", Some("Shares the system memory".into()), "integrated graphics"); }
                else if let Some((t, b)) = gpu_memory(&gpu_key(&name)) { add(s, "Memory type", Some(t.into()), "typical for this model"); add(s, "Memory bus", Some(format!("{b} bit")), "typical for this model"); }
                add(s, "G3D Mark", f.score.map(plain), if f.estimated { "estimated" } else { "from the parts catalogue" });
            },
            _ => {}
        }
    }
    Ok(h)
}
