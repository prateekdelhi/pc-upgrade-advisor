//! Device names from the PCI ID list (https://pci-ids.ucw.cz, used under its BSD licence)
use std::{collections::HashMap, sync::LazyLock};
static DEVICES: LazyLock<HashMap<u32, (char, &'static str)>> = LazyLock::new(|| include_str!("../../assets/devices.txt").lines().filter_map(|l| Some((u32::from_str_radix(l.get(..8)?, 16).ok()?, (l.as_bytes()[8] as char, l.get(9..)?)))).collect());
fn find(vendor: u16, device: u16, kind: char) -> Option<&'static str> { DEVICES.get(&(u32::from(vendor) << 16 | u32::from(device))).filter(|x| x.0 == kind).map(|x| x.1) }
pub fn maker(vendor: u16) -> Option<&'static str> { match vendor { 0x10DE => Some("NVIDIA"), 0x1002 => Some("AMD"), 0x8086 => Some("Intel"), _ => None } }

/// 'GA106M [GeForce RTX 3060 Mobile / Max-Q]' -> 'NVIDIA GeForce RTX 3060 Laptop GPU'
pub fn tidy(maker: &str, label: &str) -> String {
    let re = |p: &str| regex::Regex::new(p).unwrap();
    let mut s = re(r"\[([^\]]+)\]").captures_iter(label).last().map_or(label.to_string(), |c| c[1].to_string());
    if maker == "NVIDIA" {
        let mobile = re("Mobile|Max-Q").is_match(&s);
        s = re(r"\s*(/|Mobile|Max-Q|Lite Hash Rate|LHR)").replace_all(&s, "").trim().into();
        if mobile && re(r"RTX [345]0\d0").is_match(&s) { s += " Laptop GPU"; }
    } else if s.contains('/') { s = if s.contains("Vega") { "Radeon Graphics".into() } else { s.split('/').next().unwrap_or("").trim().into() }; }
    s = re(r"\s+(Rev\. \w+|Refresh|Engineering Sample|OEM|GDDR6X|\d+SP)\b").replace_all(&s, "").into();
    if s.to_lowercase().contains(&maker.to_lowercase()) { s } else { format!("{maker} {s}") }
}
pub struct GpuName { pub name: Option<String>, pub code: Option<String>, #[cfg_attr(windows, allow(dead_code))] pub unsure: Option<String> }
pub fn gpu(vendor: u16, device: u16) -> GpuName {
    let m = maker(vendor).unwrap_or("");
    let old = match (vendor, device) { (0x8086, 0x0412 | 0x0416) => Some("Intel HD Graphics 4600"), (0x8086, 0x0A16) => Some("Intel HD Graphics 4400"), (0x8086, 0x0162 | 0x0166) => Some("Intel HD Graphics 4000"), _ => None };
    let label = find(vendor, device, 'G');
    let code = label.and_then(|l| l.split('[').next()).map(|c| c.trim().to_string()).filter(|c| !c.is_empty() && c.len() < 40 && !c.contains("Core"));
    let unsure = label.filter(|l| vendor == 0x1002 && l.contains('/') && !l.contains("Vega Series")).and_then(|l| l.split('[').nth(1)).map(|l| l.trim_end_matches(']').to_string());
    GpuName { name: old.map(Into::into).or_else(|| label.map(|l| tidy(m, l))), code, unsure }
}
pub fn chipset(vendor: u16, device: u16) -> Option<String> {
    let l = find(vendor, device, 'C')?;
    let c = regex::Regex::new(r"\b((?:[BHQZWXCP]|HM|QM|CM|WM|HMQ)\d{2,3}[A-Z]?)\b").unwrap().captures_iter(l).last()?[1].to_string();
    Some(format!("Intel {c}"))
}
/// The model name on most retail boards contains the chipset: "PRIME H410M-E" -> H410
pub fn chipset_from_board(model: &str) -> Option<String> {
    let c = regex::Regex::new(r"(?i)\b(TRX\d0|WRX\d0|[BHZQXAW]\d{2,3}E?)(?:M|I|E|T|D|-|_|\b)").unwrap().captures(model)?[1].to_uppercase();
    let n: u32 = c.trim_start_matches(|x: char| x.is_alphabetic()).trim_end_matches('E').parse().ok()?;
    let amd = c.starts_with("TRX") || c.starts_with("WRX") || c.starts_with('X') && (n >= 370 && n != 299) || c.starts_with('A') || c.starts_with('B') && matches!(n, 350 | 450 | 550 | 650 | 840 | 850);
    Some(format!("{} {c}", if amd { "AMD" } else { "Intel" }))
}
#[cfg(test)]
#[test]
fn names() {
    assert_eq!(gpu(0x10DE, 0x2560).name.unwrap(), "NVIDIA GeForce RTX 3060 Laptop GPU");
    assert_eq!((gpu(0x10DE, 0x2489).name.unwrap(), gpu(0x10DE, 0x2489).code.unwrap()), ("NVIDIA GeForce RTX 3060 Ti".into(), "GA104".into()));
    assert_eq!(gpu(0x8086, 0x9BC8).name.unwrap(), "Intel UHD Graphics 630");
    assert_eq!(gpu(0x8086, 0x0412).name.unwrap(), "Intel HD Graphics 4600");
    assert!(gpu(0x1002, 0x73FF).unsure.unwrap().contains("6600 XT"));
    assert_eq!(chipset_from_board("PRIME H410M-E").unwrap(), "Intel H410");
    assert_eq!(chipset_from_board("B550 AORUS ELITE V2").unwrap(), "AMD B550");
    assert_eq!(chipset_from_board("TUF GAMING B760M-PLUS WIFI").unwrap(), "Intel B760");
    assert_eq!(chipset_from_board("0XHGX6"), None);
    assert_eq!(chipset(0x8086, 0xA305).unwrap(), "Intel Z390");
}
