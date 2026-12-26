//! Turns the many ways a part is written into one key: "12th Gen Intel(R) Core(TM) i5-12400F" -> "i5-12400f".
use crate::{models::{Get, Specs}, re};
use serde_json::json;

pub fn squash(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") }
pub fn clean(s: &str) -> String { squash(&re!(r"\((r|tm|c)\)|[®™]").replace_all(&s.to_lowercase(), " ")) }
pub fn simple_key(s: &str) -> String { re!(r"[^a-z0-9]+").replace_all(&clean(s), " ").trim().into() }
pub fn socket_key(s: &str) -> String { s.to_uppercase().split_whitespace().collect() }

pub fn cpu_key(name: &str) -> String {
    let s = squash(&re!(r"\bpro\b").replace_all(&clean(name), " "));
    let g = |c: &regex::Captures, i: usize| c.get(i).map_or(String::new(), |m| m.as_str().to_string());
    if let Some(m) = re!(r"\bultra (\d) (?:processor )?(\d{3}[a-z]*)( plus)?").captures(&s) { return format!("ultra {} {}{}", &m[1], &m[2], g(&m, 3)); }
    if let Some(m) = re!(r"\bi([3579])[- ](?:extreme )?(\d{3,5}[a-z]*\d?)").captures(&s) { return format!("i{}-{}", &m[1], &m[2]); }
    if let Some(m) = re!(r"\bcore (?:processor )?([3579]) (?:processor )?(\d{3}[a-z]*)").captures(&s) { return format!("core {} {}", &m[1], &m[2]); }
    if let Some(m) = re!(r"\bthreadripper (\d{4}[a-z]*)").captures(&s) { return format!("threadripper {}", &m[1]); }
    if let Some(m) = re!(r"\bryzen (ai )?(?:max\+? )?([3579]) (hx )?(\d{3,4}[a-z0-9]*)").captures(&s) { return format!("ryzen {}{} {}{}", g(&m, 1), &m[2], g(&m, 3), &m[4]); }
    if let Some(m) = re!(r"\bfx ?-? ?(\d{4}[a-z]?)").captures(&s) { return format!("fx-{}", &m[1]); }
    if let Some(m) = re!(r"\bxeon (.+?)(?: cpu| oem| @| \d(?:\.\d+)? ?ghz| \d+-core|$)").captures(&s) { return format!("xeon {}", re!("[ -]+").replace_all(&m[1], " ")); }
    if let Some(m) = re!(r"\b([njg]\d{3,4}t?)\b").captures(&s) { return m[1].into(); }
    squash(&re!(r" (oem|@).*$").replace(&re!(r"\b(intel|amd|cpu|processor)\b").replace_all(&s, " "), ""))
}
/// class: D desktop, H/P/U laptop
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CpuInfo { pub fam: &'static str, pub tier: i32, pub gen_: i32, pub cls: char }
pub fn parse_cpu(key: &str) -> Option<CpuInfo> {
    let int = |s: &str| s.parse::<i32>().unwrap_or(0);
    if let Some(m) = re!(r"^i([3579])-(\d+)([a-z]*)\d?$").captures(key) {
        let (d, x) = (&m[2], &m[3]);
        let g = if d.len() >= 5 || (d.len() == 4 && d.starts_with('1') && x.starts_with(['g', 'u', 'p'])) { int(&d[..2]) } else if d.len() == 4 { int(&d[..1]) } else { 1 };
        return Some(CpuInfo { fam: "i", tier: int(&m[1]), gen_: g, cls: match x.chars().next() { Some('u' | 'y' | 'g') => 'U', Some('p') => 'P', Some('h' | 'm' | 'q') => 'H', _ => 'D' } });
    }
    if let Some(m) = re!(r"^ryzen (?:ai )?([3579]) (?:hx )?(\d+)([a-z0-9]*)$").captures(key) {
        let three = m[2].len() == 3;
        return Some(CpuInfo { fam: "ryzen", tier: int(&m[1]), gen_: if three { 10 } else { int(&m[2][..1]) }, cls: if m[3].starts_with(['u', 'c']) { 'U' } else if m[3].starts_with('h') || three { 'H' } else { 'D' } });
    }
    if let Some(m) = re!(r"^ultra (\d) (\d)\d+([a-z]*)").captures(key) { return Some(CpuInfo { fam: "ultra", tier: int(&m[1]), gen_: int(&m[2]), cls: if m[3].starts_with('u') { 'U' } else if m[3].starts_with(['h', 'v']) || &m[2] != "2" { 'H' } else { 'D' } }); }
    if let Some(m) = re!(r"^core (\d)").captures(key) { return Some(CpuInfo { fam: "core", tier: int(&m[1]), gen_: 1, cls: if key.ends_with('u') { 'U' } else if key.ends_with('h') { 'H' } else { 'D' } }); }
    key.starts_with("fx-").then_some(CpuInfo { fam: "fx", tier: 0, gen_: 0, cls: 'D' })
}
/// Processors on one platform can replace each other. Stricter than the socket: LGA1151, 1200 and 1155 split by generation.
pub fn platform_of(key: &str) -> Option<(&'static str, &'static [&'static str])> {
    let p = parse_cpu(key).filter(|p| p.cls == 'D')?;
    const D3: &[&str] = &["DDR3"]; const D4: &[&str] = &["DDR4"]; const D5: &[&str] = &["DDR5"]; const D45: &[&str] = &["DDR4", "DDR5"];
    Some(match (p.fam, p.gen_) {
        ("i", 2) => ("LGA1155 (2nd gen)", D3), ("i", 3) => ("LGA1155 (3rd gen)", D3), ("i", 4) => ("LGA1150", D3), ("i", 6) => ("LGA1151 (6th gen)", D4), ("i", 7) => ("LGA1151 (7th gen)", D4), ("i", 8 | 9) => ("LGA1151 (300 series)", D4),
        ("i", 10) => ("LGA1200 (10th gen)", D4), ("i", 11) => ("LGA1200 (11th gen)", D4), ("i", 12..=14) => ("LGA1700", D45), ("i", _) => return None,
        ("ryzen", g) if g <= 5 => ("AM4", D4), ("ryzen", _) => ("AM5", D5), ("ultra", _) => ("LGA1851", D5), ("core", _) => ("LGA1700", D45), _ => ("AM3+", D3) })
}
pub fn gpu_key(name: &str) -> String {
    let c = clean(name);
    let s = squash(&re!(r"\b\d+ ?gb\b").replace_all(&re!(r"\b(nvidia|geforce|amd|ati|radeon|intel|graphics|series|gpu|family|with|max-q|design|edition|lhr)\b").replace_all(&c, " "), " "));
    if re!(r"^arc\b").is_match(&s) && !re!(r"\b(pro )?[ab]\d{2,3}").is_match(&s) { return "arc graphics".into(); }
    let s = re!(r"^rx (vega ([2-9]|1[01]))$").replace(&s, "$1").to_string();
    if s.is_empty() { return if c.contains("intel") { "intel graphics" } else if c.contains("radeon") || c.contains("amd") { "radeon graphics" } else { "unknown" }.into(); }
    s
}
pub fn vram_in_name(name: &str) -> Option<f64> { re!(r"\b(\d+) ?gb\b").captures(&clean(name))?[1].parse().ok() }
/// 610M-890M are AMD integrated graphics; 8xxM/9xxM from NVIDIA are not.
pub fn is_integrated(key: &str, name: &str) -> bool {
    re!(r"^(iris|uhd|hd (graphics )?(4[0246]00|5\d{3}|6000|[56]\d{2})$|vega ([2-9]|1[01])$|[678][0-9]0m$|intel graphics|radeon graphics|arc graphics)").is_match(key) && !(re!(r"^[89][3-7]0m$").is_match(key) && re!("(?i)geforce|nvidia").is_match(name))
}
pub fn key_for(cat: &str, name: &str) -> String { match cat { "cpu" => cpu_key(name), "gpu" => gpu_key(name), _ => simple_key(name) } }

/// Specs that follow from the name alone
pub fn derive(cat: &str, name: &str, specs: Specs) -> Specs {
    let mut s = specs;
    if cat == "cpu" {
        let key = cpu_key(name);
        if let Some(i) = parse_cpu(&key) && !s.contains_key("form") { s.insert("form".into(), json!(if i.cls == 'D' { "desktop" } else { "laptop" })); }
        if let Some((p, ram)) = platform_of(&key) && s.t("form") != "laptop" {
            for (k, v) in [("platform", json!(p)), ("socket", json!(p.split(' ').next())), ("ramTypes", json!(ram))] { if !s.contains_key(k) { s.insert(k.into(), v); } }
        }
    } else if cat == "gpu" {
        let key = gpu_key(name);
        if !s.contains_key("kind") { s.insert("kind".into(), json!(if is_integrated(&key, name) { "integrated" } else if re!(r"laptop|\d+m$|^mx").is_match(&key) { "laptop" } else { "desktop" })); }
        if !s.contains_key("vramGB") && let Some(g) = vram_in_name(name) { s.insert("vramGB".into(), crate::models::jnum(g)); }
    }
    s
}
/// Newly imported parts that wait for admin review
pub fn is_current(cat: &str, key: &str, s: &Specs) -> bool {
    match cat { "cpu" => s.n("releaseYear").unwrap_or(0.0) >= 2025.0 && !re!("xeon|threadripper|epyc").is_match(key), "gpu" => re!(r"^(rtx [5-9]0[5-9]0|rx (90|1\d\d)\d0|arc [b-z]\d{3})").is_match(key), _ => false }
}
/// Inputs for estimating a missing score
pub fn features(cat: &str, s: &Specs, brand: &str) -> Option<Vec<f64>> {
    let p = |k: &str| s.n(k).filter(|v| *v > 0.0);
    if cat == "cpu" {
        let (c, t, w, y, ghz) = (p("cores")?, p("threads")?, p("tdp")?, p("releaseYear")?, p("boostGHz").or_else(|| p("baseGHz"))?);
        if y >= 2100.0 { return None; }
        let age = (y - 2020.0) / 5.0;
        return Some(vec![1.0, c.ln(), (t / c).ln(), ghz.ln(), age, age * age, w.ln(), s.n("eCores").unwrap_or(0.0) / c]);
    }
    if cat != "gpu" || s.t("kind") != "desktop" { return None; }
    let b = brand.to_lowercase();
    Some(vec![1.0, p("coreCount")?.ln(), p("boostMHz")?.ln(), p("tdp")?.ln(), p("vramGB")?.ln(), f64::from(u8::from(b.contains("amd"))), f64::from(u8::from(b.contains("intel")))])
}
#[cfg(test)]
#[test]
fn keys() {
    for (n, k) in [("12th Gen Intel(R) Core(TM) i5-12400F", "i5-12400f"), ("Intel(R) Core(TM) i7-8565U CPU @ 1.80GHz", "i7-8565u"), ("AMD Ryzen 5 PRO 4650G with Radeon Graphics", "ryzen 5 4650g"), ("Intel(R) Core(TM) Ultra 7 155H", "ultra 7 155h"), ("AMD Ryzen AI 9 HX 370 w/ Radeon 890M", "ryzen ai 9 hx 370"), ("AMD FX(tm)-8350 Eight-Core Processor", "fx-8350"), ("Intel(R) N100", "n100")] { assert_eq!(cpu_key(n), k); }
    for (n, k) in [("NVIDIA GeForce RTX 3060 Ti", "rtx 3060 ti"), ("AMD Radeon(TM) Graphics", "radeon graphics"), ("Radeon RX 580 Series", "rx 580"), ("Intel(R) UHD Graphics 630", "uhd 630"), ("NVIDIA GeForce GTX 1060 6GB", "gtx 1060")] { assert_eq!(gpu_key(n), k); }
    assert_eq!(platform_of("i5-8400").unwrap().0, "LGA1151 (300 series)");
    assert!(platform_of("i7-8565u").is_none() && parse_cpu("i5-1135g7").unwrap().gen_ == 11);
}
