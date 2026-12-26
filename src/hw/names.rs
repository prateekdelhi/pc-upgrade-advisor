//! Tables that turn identification numbers into code names, manufacturing process and makers.
use super::cpuid::Cpu;

/// (code name, manufacturing process)
pub fn cpu_codename(c: &Cpu) -> Option<(&'static str, &'static str)> {
    let s = c.stepping;
    Some(match (c.vendor.as_str(), c.family, c.model) {
        ("GenuineIntel", 6, m) => match m {
            0x0F | 0x16 => ("Conroe / Merom", "65 nm"), 0x17 | 0x1D => ("Penryn / Wolfdale / Yorkfield", "45 nm"), 0x1A | 0x1E | 0x1F | 0x2E => ("Nehalem", "45 nm"), 0x25 | 0x2C | 0x2F => ("Westmere", "32 nm"),
            0x2A => ("Sandy Bridge", "32 nm"), 0x2D => ("Sandy Bridge-E", "32 nm"), 0x3A => ("Ivy Bridge", "22 nm"), 0x3E => ("Ivy Bridge-E", "22 nm"), 0x3C | 0x46 => ("Haswell", "22 nm"), 0x45 => ("Haswell-U", "22 nm"), 0x3F => ("Haswell-E", "22 nm"),
            0x3D | 0x47 => ("Broadwell", "14 nm"), 0x4F | 0x56 => ("Broadwell-E", "14 nm"), 0x4E => ("Skylake-U", "14 nm"), 0x5E => ("Skylake", "14 nm"),
            0x55 => (if s >= 10 { "Cooper Lake" } else if s >= 5 { "Cascade Lake" } else { "Skylake-X" }, "14 nm"),
            0x8E => (match s { 9 => "Kaby Lake-U", 10 => "Kaby Lake Refresh / Coffee Lake-U", 11 => "Whiskey Lake", _ => "Comet Lake-U" }, "14 nm"), 0x9E => (if s <= 9 { "Kaby Lake" } else { "Coffee Lake" }, "14 nm"), 0xA5 => ("Comet Lake", "14 nm"), 0xA6 => ("Comet Lake-U", "14 nm"),
            0x66 => ("Cannon Lake", "10 nm"), 0x7D | 0x7E => ("Ice Lake", "10 nm"), 0x6A | 0x6C => ("Ice Lake-SP", "10 nm"), 0xA7 => ("Rocket Lake", "14 nm"), 0x8C | 0x8D => ("Tiger Lake", "10 nm SuperFin"),
            0x97 | 0x9A => ("Alder Lake", "Intel 7"), 0xBE => ("Alder Lake-N", "Intel 7"), 0xB7 | 0xBA | 0xBF => ("Raptor Lake", "Intel 7"), 0x8F => ("Sapphire Rapids", "Intel 7"), 0xCF => ("Emerald Rapids", "Intel 7"),
            0xAA | 0xAC => ("Meteor Lake", "Intel 4"), 0xB5 => ("Arrow Lake-U", "Intel 3"), 0xC5 => ("Arrow Lake-H", "TSMC N3B"), 0xC6 => ("Arrow Lake", "TSMC N3B"), 0xBD => ("Lunar Lake", "TSMC N3B"), 0xCC => ("Panther Lake", "Intel 18A"), 0xD5 => ("Wildcat Lake", "Intel 18A"),
            0x37 | 0x4A => ("Bay Trail", "22 nm"), 0x4C => ("Cherry Trail / Braswell", "14 nm"), 0x5C => ("Apollo Lake", "14 nm"), 0x7A => ("Gemini Lake", "14 nm"), 0x9C => ("Jasper Lake", "10 nm"), 0x96 => ("Elkhart Lake", "10 nm"),
            _ => return None,
        },
        ("AuthenticAMD", 0x15, m) => match m { 0x00..=0x01 => ("Zambezi", "32 nm"), 0x02 => ("Vishera", "32 nm"), 0x10..=0x1F => ("Trinity / Richland", "32 nm"), 0x30..=0x3F => ("Kaveri / Godavari", "28 nm"), 0x60..=0x7F => ("Carrizo / Bristol Ridge", "28 nm"), _ => return None },
        ("AuthenticAMD", 0x17, m) => match m {
            0x01 => ("Summit Ridge", "14 nm"), 0x08 => ("Pinnacle Ridge", "12 nm"), 0x11 => ("Raven Ridge", "14 nm"), 0x18 => ("Picasso", "12 nm"), 0x20 => ("Dali", "14 nm"), 0x31 => ("Castle Peak / Rome", "7 nm"),
            0x60 => ("Renoir", "7 nm"), 0x68 => ("Lucienne", "7 nm"), 0x71 => ("Matisse", "7 nm"), 0x90 => ("Van Gogh", "7 nm"), 0xA0 => ("Mendocino", "6 nm"), _ => return None },
        ("AuthenticAMD", 0x19, m) => match m {
            0x01 => ("Milan", "7 nm"), 0x08 => ("Chagall", "7 nm"), 0x11 => ("Genoa", "5 nm"), 0x18 => ("Storm Peak", "5 nm"), 0x21 => ("Vermeer", "7 nm"), 0x40..=0x4F => ("Rembrandt", "6 nm"), 0x50 => ("Cezanne", "7 nm"), 0x61 => ("Raphael", "5 nm"), 0x74 | 0x75 | 0x78 | 0x7C => ("Phoenix / Hawk Point", "4 nm"), _ => return None },
        ("AuthenticAMD", 0x1A, m) => match m { 0x02 => ("Turin", "4 nm"), 0x08 => ("Shimada Peak", "4 nm"), 0x20..=0x2F => ("Strix Point", "4 nm"), 0x44 => ("Granite Ridge", "4 nm"), 0x60..=0x6F => ("Krackan Point", "4 nm"), 0x70..=0x77 => ("Strix Halo", "4 nm"), _ => return None },
        _ => return None,
    })
}

/// Manufacturing process from a graphics chip code such as "GA104" or "Navi 23"
pub fn gpu_process(code: &str) -> Option<&'static str> {
    const T: &[(&str, &str)] = &[("GB2", "TSMC 4N"), ("AD10", "TSMC 4N"), ("GA100", "TSMC 7 nm"), ("GA10", "Samsung 8 nm"), ("TU1", "TSMC 12 nm"), ("GP107", "Samsung 14 nm"), ("GP108", "Samsung 14 nm"), ("GP10", "TSMC 16 nm"), ("GM", "TSMC 28 nm"), ("GK", "TSMC 28 nm"), ("GF", "TSMC 40 nm"),
        ("Navi 4", "TSMC 4 nm"), ("Navi 31", "TSMC 5 nm + 6 nm"), ("Navi 32", "TSMC 5 nm + 6 nm"), ("Navi 33", "TSMC 6 nm"), ("Navi 24", "TSMC 6 nm"), ("Navi 2", "TSMC 7 nm"), ("Navi 1", "TSMC 7 nm"), ("Vega 20", "TSMC 7 nm"), ("Vega 10", "GF 14 nm"), ("Ellesmere", "GF 14 nm"), ("Baffin", "GF 14 nm"), ("Lexa", "GF 14 nm"), ("Polaris", "GF 14 nm"),
        ("Battlemage", "TSMC N5"), ("DG2", "TSMC N6")];
    T.iter().find(|(k, _)| code.starts_with(k)).map(|x| x.1)
}

/// JEDEC maker codes: (bank, number without the parity bit)
pub fn maker(bank: u8, id: u8) -> Option<&'static str> {
    const T: &[(u16, &str)] = &[(0x02C, "Micron"), (0x02D, "SK hynix"), (0x04E, "Samsung"), (0x114, "Smart Modular"), (0x118, "Kingston"), (0x13A, "PNY"), (0x14F, "Transcend"), (0x17A, "Apacer"), (0x21E, "Corsair"), (0x27E, "Elpida"), (0x30B, "Nanya"), (0x314, "Mushkin"), (0x325, "Kingmax"),
        (0x443, "Ramaxel"), (0x44B, "ADATA"), (0x44D, "G.Skill"), (0x46F, "Team Group"), (0x502, "Patriot"), (0x51B, "Crucial"), (0x653, "Silicon Power"), (0x65E, "Lexar"), (0x66D, "V-Color"), (0x746, "Gloway"), (0x818, "KLEVV"), (0x871, "Asgard"), (0x977, "Netac"), (0xA02, "KingSpec"), (0xA11, "CXMT"), (0xA76, "Lexar"), (0x100F, "Essencore")];
    let k = u16::from(bank) << 8 | u16::from(id & 0x7F);
    T.iter().find(|x| x.0 == k).map(|x| x.1)
}
/// Some firmware writes the maker as hex, e.g. "0198" or "859B0000802C". Turns it into a name when known.
pub fn maker_from_text(s: &str) -> String {
    let t = s.trim().trim_start_matches("0x");
    if t.len() >= 4 && t.chars().all(|c| c.is_ascii_hexdigit())
        && let (Ok(a), Ok(b)) = (u8::from_str_radix(&t[..2], 16), u8::from_str_radix(&t[2..4], 16))
        && let Some(n) = maker(a & 0x7F, b).or_else(|| maker(b & 0x7F, a)) { return n.into(); }
    s.trim().into()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_numbers() {
        assert_eq!(maker(0x01, 0x98), Some("Kingston"));
        assert_eq!(maker_from_text("859B"), "Crucial");
        assert_eq!(maker_from_text("0x2C00"), "Micron");
        assert_eq!(maker_from_text("Samsung"), "Samsung");
        let c = |f, m, s| cpu_codename(&Cpu { vendor: "GenuineIntel".into(), family: f, model: m, stepping: s, ..Default::default() }).unwrap().0;
        assert_eq!((c(6, 0x9E, 9), c(6, 0x9E, 10), c(6, 0xA5, 5), c(6, 0x97, 2)), ("Kaby Lake", "Coffee Lake", "Comet Lake", "Alder Lake"));
        assert_eq!(gpu_process("GA104"), Some("Samsung 8 nm"));
    }
}

/// Socket name from the firmware's number for it
pub fn socket(code: u8) -> Option<&'static str> {
    Some(match code { 0x19 => "LGA1366", 0x1B => "AM3", 0x1D => "LGA1156", 0x24 => "LGA1155", 0x26 => "LGA2011", 0x28 => "FS2", 0x29 => "FM1", 0x2A => "FM2", 0x2B => "LGA2011-3", 0x2D => "LGA1150", 0x2E => "BGA1168", 0x30 => "BGA1364", 0x31 => "AM4", 0x32 => "LGA1151", 0x33 => "BGA1356", 0x34 => "BGA1440", 0x35 => "BGA1515", 0x37 => "SP3", 0x39 => "LGA2066", 0x3C => "BGA1528", 0x3E => "LGA1200", 0x40 => "LGA1700", 0x41 => "BGA1744", 0x42 => "BGA1781", 0x49 => "AM5", 0x4A => "SP5", _ => return None })
}
/// Memory type and bus width of common graphics cards, used when neither the driver nor the catalogue says
pub fn gpu_memory(key: &str) -> Option<(&'static str, u32)> {
    const T: &[(&str, u32, &str)] = &[
        ("GDDR5", 64, "gt 1030"), ("GDDR5", 128, "gtx 750|gtx 750 ti|gtx 950|gtx 960|gtx 1050|gtx 1050 ti|rx 460|rx 550|rx 560"), ("GDDR5", 192, "gtx 1060|gtx 1660"), ("GDDR5", 256, "gtx 970|gtx 980|gtx 1070|gtx 1070 ti|rx 470|rx 480|rx 570|rx 580|rx 590"), ("GDDR5", 384, "gtx 980 ti"),
        ("GDDR5X", 256, "gtx 1080"), ("GDDR5X", 352, "gtx 1080 ti"), ("HBM2", 2048, "rx vega 56|rx vega 64"),
        ("GDDR6", 64, "gtx 1630|rx 6400|rx 6500 xt"), ("GDDR6", 96, "arc a380"), ("GDDR6", 128, "gtx 1650 super|rtx 3050|rtx 4060|rtx 4060 ti|rtx 5050|rx 5500 xt|rx 6600|rx 6600 xt|rx 6650 xt|rx 7600|rx 7600 xt|rx 9060 xt"), ("GDDR6", 160, "arc b570"),
        ("GDDR6", 192, "gtx 1660 super|gtx 1660 ti|rtx 2060|rtx 3060|rx 5600 xt|rx 6700 xt|rx 6750 xt|rx 7700 xt|arc b580"), ("GDDR6", 256, "rtx 2060 super|rtx 2070|rtx 2070 super|rtx 2080|rtx 2080 super|rtx 3060 ti|rtx 3070|rx 5700|rx 5700 xt|rx 6800|rx 6800 xt|rx 6900 xt|rx 6950 xt|rx 7800 xt|rx 7900 gre|rx 9070|rx 9070 xt|arc a580|arc a750|arc a770"),
        ("GDDR6", 320, "rx 7900 xt"), ("GDDR6", 352, "rtx 2080 ti"), ("GDDR6", 384, "rx 7900 xtx"), ("GDDR6X", 320, "rtx 3080"), ("GDDR6X", 192, "rtx 4070|rtx 4070 super|rtx 4070 ti"), ("GDDR6X", 256, "rtx 3070 ti|rtx 4070 ti super|rtx 4080|rtx 4080 super"), ("GDDR6X", 384, "rtx 3080 ti|rtx 3090|rtx 3090 ti|rtx 4090"),
        ("GDDR7", 128, "rtx 5060|rtx 5060 ti"), ("GDDR7", 192, "rtx 5070"), ("GDDR7", 256, "rtx 5070 ti|rtx 5080"), ("GDDR7", 512, "rtx 5090")];
    T.iter().find(|t| t.2.split('|').any(|k| k == key)).map(|t| (t.0, t.1))
}
