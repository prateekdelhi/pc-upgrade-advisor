//! Reads the table the firmware (BIOS) leaves for the operating system.
use super::names::maker_from_text;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stick { pub slot: String, pub bank: String, pub gb: f64, pub kind: String, pub form: String, pub maker: String, pub part: String, pub rated: Option<u32>, pub configured: Option<u32>, pub volts: Option<f64>, pub ranks: Option<u32>, pub data_bits: Option<u32>, pub total_bits: Option<u32> }
#[derive(Clone, Debug, Default)]
pub struct Slot { pub name: String, pub kind: String, pub used: bool }
#[derive(Clone, Debug, Default)]
pub struct Smbios {
    pub version: String, pub bios_vendor: String, pub bios_version: String, pub bios_date: String, pub uefi: bool,
    pub system_maker: String, pub system_model: String, pub board_maker: String, pub board_model: String, pub board_version: String, pub chassis: u8,
    pub cpu_socket: String, pub cpu_upgrade: u8, pub cpu_max_mhz: Option<u32>, pub cpu_ext_clock: Option<u32>,
    pub max_gb: Option<f64>, pub slot_count: usize, pub sticks: Vec<Stick>, pub slots: Vec<Slot>,
}

struct Rec<'a> { kind: u8, data: &'a [u8], strings: Vec<String> }
impl Rec<'_> {
    fn u8(&self, o: usize) -> u8 { self.data.get(o).copied().unwrap_or(0) }
    fn u16(&self, o: usize) -> u16 { u16::from(self.u8(o)) | u16::from(self.u8(o + 1)) << 8 }
    fn u32(&self, o: usize) -> u32 { u32::from(self.u16(o)) | u32::from(self.u16(o + 2)) << 16 }
    fn u64(&self, o: usize) -> u64 { u64::from(self.u32(o)) | u64::from(self.u32(o + 4)) << 32 }
    fn s(&self, o: usize) -> String {
        (self.u8(o) as usize).checked_sub(1).and_then(|i| self.strings.get(i)).map_or(String::new(), |s| meaningful(s))
    }
}
/// Text without the placeholders firmware makers leave behind
pub fn meaningful(t: &str) -> String {
    let t = t.trim();
    let l = t.to_lowercase();
    let junk = ["to be filled", "default string", "not specified", "unknown", "no dimm", "undefined", "system manufacturer", "system product name", "o.e.m.", "not available"];
    if junk.iter().any(|j| l.contains(j)) || t.chars().all(|c| matches!(c, '0' | ' ' | '.' | '-')) { String::new() } else { t.into() }
}
fn records(t: &[u8]) -> Vec<Rec<'_>> {
    let (mut out, mut at) = (vec![], 0);
    while at + 4 <= t.len() {
        let len = t[at + 1] as usize;
        if len < 4 || at + len > t.len() { break; }
        let (data, mut p, mut strings) = (&t[at..at + len], at + len, vec![]);
        if t.get(p) == Some(&0) && t.get(p + 1) == Some(&0) { p += 2; } else {
            while p < t.len() && t[p] != 0 { let e = t[p..].iter().position(|b| *b == 0).map_or(t.len(), |i| p + i); strings.push(String::from_utf8_lossy(&t[p..e]).into_owned()); p = e + 1; }
            p += 1;
        }
        out.push(Rec { kind: data[0], data, strings });
        if data[0] == 127 { break; }
        at = p;
    }
    out
}
pub fn parse(table: &[u8], version: &str) -> Smbios {
    let mut s = Smbios { version: version.into(), ..Default::default() };
    let mut system_arrays = vec![];
    for r in records(table) {
        match r.kind {
            0 => { s.bios_vendor = r.s(4); s.bios_version = r.s(5); s.bios_date = r.s(8); s.uefi = r.u8(0x13) >> 3 & 1 == 1; }
            1 => { s.system_maker = r.s(4); s.system_model = r.s(5); }
            2 if s.board_model.is_empty() => { s.board_maker = r.s(4); s.board_model = r.s(5); s.board_version = r.s(6); }
            3 if s.chassis == 0 => s.chassis = r.u8(5) & 0x7F,
            4 if s.cpu_socket.is_empty() => { s.cpu_socket = r.s(4); s.cpu_upgrade = r.u8(0x19); s.cpu_ext_clock = Some(u32::from(r.u16(0x12))).filter(|x| *x > 0); s.cpu_max_mhz = Some(u32::from(r.u16(0x14))).filter(|x| *x > 0); }
            9 => s.slots.push(Slot { name: r.s(4), kind: slot_kind(r.u8(5)), used: r.u8(7) == 4 }),
            16 if r.u8(5) == 3 => {
                system_arrays.push(r.u16(2));
                let kb = match r.u32(7) { 0x8000_0000 => r.u64(0x0F) / 1024, k => u64::from(k) };
                if kb > 0 { s.max_gb = Some(s.max_gb.unwrap_or(0.0) + kb as f64 / 1048576.0); }
                s.slot_count += r.u16(0x0D) as usize;
            }
            17 => {
                if !system_arrays.is_empty() && !system_arrays.contains(&r.u16(4)) { continue; }
                let gb = match r.u16(0x0C) { 0 | 0xFFFF => 0.0, 0x7FFF => f64::from(r.u32(0x1C) & 0x7FFF_FFFF) / 1024.0, n if n & 0x8000 != 0 => f64::from(n & 0x7FFF) / 1048576.0, n => f64::from(n) / 1024.0 };
                if gb <= 0.0 { continue; }
                let speed = |o: usize, ext: usize| match r.u16(o) { 0 => None, 0xFFFF => Some(r.u32(ext) & 0x7FFF_FFFF), n => Some(u32::from(n)) };
                let bits = |o: usize| Some(u32::from(r.u16(o))).filter(|n| (8..=512).contains(n));
                s.sticks.push(Stick {
                    slot: r.s(0x10), bank: r.s(0x11), gb, kind: mem_kind(r.u8(0x12)).into(), form: form(r.u8(0x0E)).into(), maker: maker_from_text(&r.s(0x17)), part: r.s(0x1A), rated: speed(0x15, 0x54), configured: speed(0x20, 0x58),
                    volts: Some(f64::from(r.u16(0x26)) / 1000.0).filter(|v| *v > 0.5 && *v < 4.0), ranks: Some(u32::from(r.u8(0x1B) & 0xF)).filter(|n| *n > 0), data_bits: bits(0x0A), total_bits: bits(0x08) });
            }
            _ => {}
        }
    }
    s
}
fn mem_kind(t: u8) -> &'static str { match t { 0x12 => "DDR", 0x13 => "DDR2", 0x18 => "DDR3", 0x1A => "DDR4", 0x1B => "LPDDR", 0x1C => "LPDDR2", 0x1D => "LPDDR3", 0x1E => "LPDDR4", 0x22 => "DDR5", 0x23 => "LPDDR5", _ => "" } }
fn form(t: u8) -> &'static str { match t { 0x09 => "DIMM", 0x0D => "SODIMM", 0x0B => "Soldered", 0x10 => "Die", 0x11 => "CAMM", _ => "" } }
fn slot_kind(t: u8) -> String {
    match t {
        0x06 => "PCI".into(), 0x0F => "AGP".into(), 0x14 => "M.2 socket 1".into(), 0x15 => "M.2 socket 2".into(), 0x16 | 0x17 => "M.2 socket 3".into(),
        0xA5..=0xAA => format!("PCIe 1.0{}", lanes(t - 0xA5)), 0xAB..=0xB0 => format!("PCIe 2.0{}", lanes(t - 0xAB)), 0xB1..=0xB6 => format!("PCIe 3.0{}", lanes(t - 0xB1)), 0xB8..=0xBD => format!("PCIe 4.0{}", lanes(t - 0xB8)), 0xBE..=0xC3 => format!("PCIe 5.0{}", lanes(t - 0xBE)), _ => String::new(),
    }
}
fn lanes(i: u8) -> &'static str { ["", " x1", " x2", " x4", " x8", " x16"].get(i as usize).copied().unwrap_or("") }

/// How many memory channels hold a stick, judged by slot names such as "ChannelA-DIMM0", "DIMM_B2" or "P0 CHANNEL A".
pub fn channels(sticks: &[Stick]) -> Option<usize> {
    let find = |t: &str| -> Option<String> {
        let u = t.to_uppercase().replace(['_', '-'], " ");
        let re = |p: &str| regex::Regex::new(p).unwrap().captures(&u).map(|c| c[1].to_string());
        re(r"CHANNEL ?([A-H0-7])\b").or_else(|| re(r"CHANNEL ?([A-H])")).or_else(|| re(r"\bDIMM ?([A-H])\d?\b")).or_else(|| re(r"\bDDR\d ?([A-H])\d\b")).or_else(|| re(r"\b([A-H])[1-4]\b")).or_else(|| re(r"\bCH ?([A-H0-7])\b"))
    };
    let named: Vec<String> = sticks.iter().filter_map(|s| find(&s.bank).or_else(|| find(&s.slot))).collect();
    if sticks.is_empty() || named.len() != sticks.len() { return None; }
    let same_controller = |s: &Stick| regex::Regex::new(r"(?i)controller ?(\d)").unwrap().captures(&format!("{} {}", s.slot, s.bank)).map_or(String::new(), |c| c[1].into());
    Some(sticks.iter().zip(named).map(|(s, n)| if s.kind == "DDR5" && !same_controller(s).is_empty() { same_controller(s) } else { format!("{}{n}", same_controller(s)) }).collect::<std::collections::BTreeSet<_>>().len())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    pub fn record(kind: u8, len: usize, set: &[(usize, &[u8])], strings: &[&str]) -> Vec<u8> {
        let mut d = vec![0u8; len];
        d[0] = kind; d[1] = len as u8;
        for (o, b) in set { d[*o..o + b.len()].copy_from_slice(b); }
        if strings.is_empty() { d.extend([0, 0]); } else { for s in strings { d.extend(s.as_bytes()); d.push(0); } d.push(0); }
        d
    }
    pub fn desktop() -> Vec<u8> {
        let mut t = record(0, 0x18, &[(4, &[1, 2]), (8, &[3]), (0x13, &[8])], &["American Megatrends Inc.", "1620", "08/12/2022"]);
        t.extend(record(2, 0x0F, &[(4, &[1, 2, 3])], &["ASUSTeK COMPUTER INC.", "PRIME H410M-E", "Rev X.0x"]));
        t.extend(record(3, 0x16, &[(5, &[3])], &[]));
        t.extend(record(4, 0x30, &[(4, &[1]), (0x12, &[100, 0]), (0x14, &[0xCC, 0x10]), (0x19, &[0x3E])], &["LGA1200"]));
        t.extend(record(9, 0x13, &[(4, &[1]), (5, &[0xB6]), (7, &[4]), (0x0F, &[1, 0])], &["PCIEX16"]));
        t.extend(record(16, 0x17, &[(2, &[0x40, 0]), (5, &[3]), (7, &[0, 0, 0, 4]), (0x0D, &[2, 0])], &[]));
        let stick = |slot, part, mb: u16| record(17, 0x28, &[(4, &[0x40, 0]), (8, &[64, 0, 64, 0]), (0x0C, &mb.to_le_bytes()), (0x0E, &[9]), (0x10, &[1, 2, 0x1A]), (0x15, &3200u16.to_le_bytes()), (0x17, &[3]), (0x1A, &[4, 1]), (0x20, &2666u16.to_le_bytes()), (0x26, &1200u16.to_le_bytes())], &[slot, "BANK 0", "0198", part]);
        t.extend(stick("ChannelA-DIMM0", "KHX3200C16D4/8GX", 8192));
        t.extend(stick("ChannelB-DIMM0", "NO DIMM", 0));
        t.extend(record(127, 4, &[], &[]));
        t
    }
    #[test]
    fn reads_a_desktop_table() {
        let s = parse(&desktop(), "3.2");
        assert_eq!((s.board_model.as_str(), s.bios_version.as_str(), s.bios_date.as_str(), s.uefi, s.chassis, s.cpu_socket.as_str()), ("PRIME H410M-E", "1620", "08/12/2022", true, 3, "LGA1200"));
        assert_eq!((s.slot_count, s.max_gb, s.sticks.len()), (2, Some(64.0), 1));
        let k = &s.sticks[0];
        assert_eq!((k.gb, k.kind.as_str(), k.form.as_str(), k.maker.as_str(), k.part.as_str(), k.rated, k.configured, k.volts, k.ranks), (8.0, "DDR4", "DIMM", "Kingston", "KHX3200C16D4/8GX", Some(3200), Some(2666), Some(1.2), Some(1)));
        assert_eq!((s.slots[0].kind.as_str(), s.slots[0].used), ("PCIe 3.0 x16", true));
    }
    #[test]
    fn channel_names() {
        let of = |names: &[&str]| channels(&names.iter().map(|n| Stick { slot: (*n).into(), ..Default::default() }).collect::<Vec<_>>());
        assert_eq!(of(&["ChannelA-DIMM0", "ChannelB-DIMM0"]), Some(2));
        assert_eq!(of(&["DIMM_A2", "DIMM_B2"]), Some(2));
        assert_eq!(of(&["DIMM_A1", "DIMM_A2"]), Some(1));
        assert_eq!(of(&["DIMM 0", "DIMM 1"]), None);
    }
    #[test]
    fn broken_tables_do_not_crash() {
        let t = desktop();
        for n in 0..t.len() { parse(&t[..n], ""); }
        let mut x = 7u32;
        for _ in 0..300 { let junk: Vec<u8> = (0..400).map(|_| { x = x.wrapping_mul(1664525).wrapping_add(1013904223); (x >> 24) as u8 }).collect(); parse(&junk, ""); }
    }
}
