//! BuildCores OpenDB: https://github.com/buildcores/buildcores-open-db
use super::{catalog::NewPart, names::{gpu_key, socket_key}};
use crate::{models::*, re};
use serde_json::{Map, Value, json};
use std::{collections::{BTreeMap, BTreeSet, HashMap}, io::Read, path::Path};

const URL: &str = "https://codeload.github.com/buildcores/buildcores-open-db/tar.gz/refs/heads/main";
type Files = HashMap<String, BTreeMap<String, Vec<u8>>>;
type Convert = fn(&Value) -> Value;

fn nz(v: &Value) -> Value { v.as_f64().filter(|n| *n > 0.0).map_or(Value::Null, jnum) } // the source writes 0 for "unknown"
fn year(d: &Value) -> Option<i64> { d["metadata"]["releaseYear"].as_i64().filter(|y| (1991..2100).contains(y)) }
fn text(v: &Value) -> Value { v.as_str().filter(|s| !s.is_empty()).map_or(Value::Null, |s| json!(s)) }
fn total(d: &Value, keys: &[&str]) -> Value { nz(&json!(keys.iter().filter_map(|k| d[*k].as_f64()).sum::<f64>())) }
fn or(a: Value, b: Value) -> Value { if a.is_null() { b } else { a } }
fn arr(v: &Value) -> impl Iterator<Item = &Value> { v.as_array().into_iter().flatten() }

fn cpu(d: &Value) -> Value {
    let (s, c, n) = (&d["specifications"], &d["clocks"]["performance"], &d["cores"]);
    json!({"socket": socket_key(&as_text(&d["socket"])), "cores": nz(&n["total"]), "eCores": nz(&n["efficiency"]), "threads": nz(&n["threads"]), "baseGHz": nz(&c["base"]), "boostGHz": nz(&c["boost"]), "l3MB": nz(&d["cache"]["l3"]), "tdp": nz(&s["tdp"]), "ramTypes": s["memory"]["types"], "maxRamGB": nz(&s["memory"]["maxSupport"]),
        "igpu": text(&s["integratedGraphics"]["model"]), "architecture": text(&d["microarchitecture"]), "process": text(&s["lithography"]), "releaseYear": year(d)})
}
fn gpu_card(d: &Value) -> Value {
    let p = &d["power_connectors"];
    json!({"chip": d["chipset"], "vramGB": nz(&d["memory"]), "vramType": text(&d["memory_type"]), "boostMHz": nz(&d["core_boost_clock"]), "lengthMm": nz(&d["length"]), "slots": or(nz(&d["total_slot_width"]), nz(&d["case_expansion_slot_width"])), "tdp": nz(&d["tdp"]), "pcie8": nz(&p["pcie_8_pin"]), "pcie6": nz(&p["pcie_6_pin"]),
        "pcie16": total(p, &["pcie_12VHPWR", "pcie_12V_2x6"]), "interface": text(&d["interface"]), "cooling": text(&d["cooling"]), "releaseYear": year(d)})
}
fn motherboard(d: &Value) -> Value {
    let (m2, mem) = (&d["m2_slots"], &d["memory"]);
    let nvme = arr(m2).filter(|s| as_text(&s["interface"]).to_lowercase().contains("pcie") && as_text(&s["key"]).to_uppercase() != "E").count();
    let pcie: Vec<String> = arr(&d["pcie_slots"]).filter(|s| s["quantity"].as_f64().unwrap_or(0.0) > 0.0 && s["lanes"].as_f64().unwrap_or(0.0) > 0.0).map(|s| format!("{} x PCIe {} x{}", as_text(&s["quantity"]), as_text(&s["gen"]), as_text(&s["lanes"])).replace("  ", " ")).collect();
    json!({"socket": socket_key(&as_text(&d["socket"])), "chipset": text(&d["chipset"]), "formFactor": text(&d["form_factor"]), "ramType": text(&mem["ram_type"]), "ramSlots": nz(&mem["slots"]), "maxRamGB": nz(&mem["max"]), "m2Slots": m2.as_array().map(Vec::len), "m2Nvme": m2.as_array().map(|_| nvme),
        "sataPorts": total(&d["storage_devices"], &["sata_6_gb_s", "sata_3_gb_s"]), "pcie": pcie.join(", "), "ethernet": arr(&d["onboard_ethernet"]).map(|e| as_text(&e["speed"])).collect::<Vec<_>>().join(", "), "wifi": text(&d["wireless_networking"])})
}
fn ram(d: &Value) -> Value {
    json!({"type": text(&d["ram_type"]), "totalGB": nz(&d["capacity"]), "modules": nz(&d["modules"]["quantity"]), "speed": nz(&d["speed"]), "cas": nz(&d["cas_latency"]), "form": if re!("(?i)so-?dimm").is_match(&as_text(&d["form_factor"])) { "SODIMM" } else { "DIMM" }, "voltage": nz(&d["voltage"]), "ecc": text(&d["ecc"]),
        "registered": if re!("(?i)^(registered|buffered|load)").is_match(&as_text(&d["registered"])) { json!(true) } else { Value::Null }})
}
fn storage(d: &Value) -> Value { json!({"type": if d["nvme"] == true { "nvme" } else if as_text(&d["storage_type"]).to_lowercase().contains("ssd") { "sata" } else { "hdd" }, "capacityGB": nz(&d["capacity"]), "interface": text(&d["interface"]), "formFactor": as_text(&d["form_factor"]), "cacheMB": nz(&d["cache"])}) }
fn psu(d: &Value) -> Value { let c = &d["connectors"]; json!({"watts": nz(&d["wattage"]), "efficiency": text(&d["efficiency_rating"]), "modular": text(&d["modular"]), "formFactor": text(&d["form_factor"]), "pcie8": total(c, &["pcie_6_plus_2_pin", "pcie_8_pin"]), "pcie16": total(c, &["pcie_12vhpwr", "pcie_12v_2x6"]), "lengthMm": nz(&d["length"])}) }
fn case(d: &Value) -> Value { json!({"formFactor": text(&d["form_factor"]), "boards": d["supported_motherboard_form_factors"], "maxGpuMm": nz(&d["max_video_card_length"]), "maxCoolerMm": nz(&d["max_cpu_cooler_height"]), "expansionSlots": nz(&d["expansion_slots"]), "dimensions": text(&d["dimensions"])}) }
fn cooler(d: &Value) -> Value { json!({"sockets": arr(&d["cpu_sockets"]).map(|s| socket_key(&as_text(s))).collect::<Vec<_>>(), "heightMm": nz(&d["height"]), "liquid": if d["water_cooled"] == true { json!(true) } else { Value::Null }, "radiatorMm": nz(&d["radiator_size"]), "maxRpm": nz(&d["max_fan_rpm"]), "noiseDb": or(nz(&d["max_noise_level"]), nz(&d["min_noise_level"]))}) }

/// Source folder -> part type and converter
const FOLDERS: [(&str, &str, Convert); 8] = [("CPU", "cpu", cpu), ("GPU", "gpu-card", gpu_card), ("Motherboard", "motherboard", motherboard), ("RAM", "ram", ram), ("Storage", "storage", storage), ("PSU", "psu", psu), ("PCCase", "case", case), ("CPUCooler", "cooler", cooler)];
fn object(v: Value) -> Specs { match tidy(v) { Value::Object(o) => o, _ => Map::new() } }

/// The source lists retail cards. Performance belongs to the chip, so build one chip entry from all its cards.
fn chips(cards: &[Value]) -> Vec<NewPart> {
    let (mut groups, mut sizes): (Vec<((String, String), Vec<&Value>)>, HashMap<String, BTreeSet<String>>) = (vec![], HashMap::new());
    for c in cards {
        let chip = as_text(&c["chipset"]);
        if chip.is_empty() { continue; }
        let gb = c["memory"].as_f64().unwrap_or(0.0);
        let k = (gpu_key(&chip), plain(gb));
        if gb > 0.0 { sizes.entry(k.0.clone()).or_default().insert(k.1.clone()); }
        match groups.iter_mut().find(|g| g.0 == k) { Some(g) => g.1.push(c), None => groups.push((k, vec![c])) }
    }
    groups.into_iter().map(|((key, gb), g)| {
        let base = re!(r"(?i)\s*\b(LHR|\d+ ?GB)\b").replace_all(&as_text(&g[0]["chipset"]), "").trim().to_string();
        let mid = |k: &str| { let mut v: Vec<f64> = g.iter().filter_map(|c| c[k].as_f64().filter(|n| *n > 0.0)).collect(); v.sort_by(f64::total_cmp); v.get(v.len() / 2).map(|x| jnum(*x)) };
        let common = |k: &str| { let v: Vec<String> = g.iter().map(|c| as_text(&c[k])).filter(|s| !s.is_empty()).collect(); let mut best: Option<(usize, &String)> = None; for x in &v { let n = v.iter().filter(|y| *y == x).count(); if best.is_none_or(|b| n > b.0) { best = Some((n, x)); } } best.map(|b| b.1.clone()) };
        let many = sizes.get(&key).is_some_and(|s| s.len() > 1) && gb != "0";
        NewPart { category: "gpu".into(), brand: common("chipset_manufacturer").unwrap_or_default(), name: if many { format!("{base} {gb} GB") } else { base }, source_id: Some(format!("chip:{key}|{gb}")),
            specs: object(json!({"vramGB": nz(&jnum(gb.parse().unwrap_or(0.0))), "vramType": common("memory_type"), "busBits": mid("memory_bus"), "coreCount": mid("core_count"), "baseMHz": mid("core_base_clock"), "boostMHz": mid("core_boost_clock"), "tdp": mid("tdp"), "interface": common("interface"), "releaseYear": g.iter().filter_map(|c| year(c)).min()})), ..Default::default() }
    }).collect()
}
fn from_folder(folder: &str) -> Res<Files> {
    let mut root = Path::new(folder).to_path_buf();
    if root.join("open-db").is_dir() { root = root.join("open-db"); }
    let mut out = Files::new();
    for (d, ..) in FOLDERS {
        if !root.join(d).is_dir() { continue; }
        let mut m = BTreeMap::new();
        for e in std::fs::read_dir(root.join(d))?.flatten() { let n = e.file_name().to_string_lossy().into_owned(); if n.ends_with(".json") { m.insert(n, std::fs::read(e.path())?); } }
        out.insert(d.into(), m);
    }
    if out.values().all(BTreeMap::is_empty) { return bad("No OpenDB data in that folder. Choose the folder that contains \"open-db\"."); }
    Ok(out)
}
/// Reads the archive straight from the network; nothing is written to disk.
fn download(previous: Option<&str>) -> Res<Option<(Files, Option<String>)>> {
    let fail = |e: String| Error::Other(format!("Download failed: {e}"));
    let agent = ureq::AgentBuilder::new().timeout_connect(std::time::Duration::from_secs(20)).timeout_read(std::time::Duration::from_secs(120)).build();
    let mut q = agent.get(&std::env::var("OPENDB_URL").unwrap_or(URL.into())).set("User-Agent", "pc-upgrade-advisor");
    if let Some(p) = previous { q = q.set("If-None-Match", p); }
    let r = match q.call() { Ok(r) if r.status() == 304 => return Ok(None), Ok(r) => r, Err(ureq::Error::Status(c, _)) => return Err(fail(format!("the server answered {c}"))), Err(e) => return Err(fail(e.to_string())) };
    let (tag, mut files) = (r.header("ETag").map(String::from), Files::new());
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(r.into_reader()));
    for e in tar.entries().map_err(|e| fail(e.to_string()))? {
        let mut e = e.map_err(|e| fail(e.to_string()))?;
        let path = e.path().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
        let p: Vec<&str> = path.split('/').collect();
        if e.header().entry_type().is_file() && p.len() == 4 && p[1] == "open-db" && p[3].ends_with(".json") && FOLDERS.iter().any(|f| f.0 == p[2]) && e.size() < 4 << 20 {
            let mut b = vec![];
            e.read_to_end(&mut b).map_err(|e| fail(e.to_string()))?;
            files.entry(p[2].into()).or_default().insert(p[3].into(), b);
        }
    }
    Ok(Some((files, tag)))
}
/// None = nothing new since the last import
pub fn run(folder: Option<&str>, previous: Option<&str>, progress: &dyn Fn(&str)) -> Res<Option<(Vec<NewPart>, Option<String>)>> {
    let (files, version) = if let Some(f) = folder { (from_folder(f)?, None) } else { progress("Downloading parts"); match download(previous)? { Some(x) => x, None => return Ok(None) } };
    if files.values().all(BTreeMap::is_empty) { return Err(Error::Other("The download held no parts. The source may have changed its layout.".into())); }
    let mut out = vec![];
    for (dir, category, convert) in FOLDERS {
        progress(&format!("Reading {dir}"));
        let mut cards = vec![];
        for raw in files.get(dir).into_iter().flat_map(BTreeMap::values) {
            let Ok(d) = serde_json::from_slice::<Value>(raw) else { continue };
            let (Some(name), Some(id)) = (d["metadata"]["name"].as_str(), d["opendb_id"].as_str()) else { continue };
            let url = as_text(&d["general_product_information"]["manufacturer_url"]);
            let extra = d.as_object().unwrap().iter().filter(|(k, _)| !["identifiers", "opendb_id", "metadata", "general_product_information", "ports"].contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
            out.push(NewPart { category: category.into(), name: name.into(), brand: as_text(&d["metadata"]["manufacturer"]), specs: object(convert(&d)), source_id: Some(id.into()), url: if re!("^https?://").is_match(&url) { url } else { String::new() }, extra, ..Default::default() });
            if dir == "GPU" { cards.push(d); }
        }
        out.extend(chips(&cards));
    }
    Ok(Some((out, version)))
}
