//! Decodes the small memory chip on each stick (SPD): JEDEC, XMP and EXPO profiles, maker, part number and date.
use super::names::maker;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile { pub name: String, pub mts: u32, pub cl: u32, pub rcd: u32, pub rp: u32, pub ras: u32, pub rc: u32, pub volts: Option<f64> }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spd { pub kind: &'static str, pub form: &'static str, pub gb: f64, pub ranks: u32, pub width: u32, pub ecc: bool, pub maker: String, pub dram_maker: String, pub part: String, pub date: String, pub profiles: Vec<Profile>, pub complete: bool }

struct Bytes<'a>(&'a [u8]);
impl Bytes<'_> {
    fn u(&self, i: usize) -> u32 { u32::from(self.0.get(i).copied().unwrap_or(0)) }
    /// Fine adjustment in picoseconds, stored as a signed byte
    fn fine(&self, i: usize) -> i32 { i32::from(self.0.get(i).copied().unwrap_or(0) as i8) }
    /// Time in picoseconds: units of 125 ps plus the fine adjustment
    fn ps(&self, coarse: usize, fine: usize) -> i32 { self.u(coarse) as i32 * 125 + self.fine(fine) }
    fn u16(&self, i: usize) -> i32 { (self.u(i) | self.u(i + 1) << 8) as i32 }
    fn maker(&self, i: usize) -> String { maker((self.u(i) & 0x7F) as u8, self.u(i + 1) as u8).map_or(String::new(), Into::into) }
    fn text(&self, i: usize, n: usize) -> String { (i..i + n).map(|k| self.u(k) as u8 as char).filter(|c| c.is_ascii_graphic() || *c == ' ').collect::<String>().trim().into() }
    fn date(&self, i: usize) -> String { let d = |b: u32| (b >> 4) * 10 + (b & 0xF); let (y, w) = (d(self.u(i)), d(self.u(i + 1))); if (1..=53).contains(&w) && y < 60 { format!("Week {w}, 20{y:02}") } else { String::new() } }
}
pub fn crc16(data: &[u8]) -> u16 { data.iter().fold(0u16, |c, b| (0..8).fold(c ^ u16::from(*b) << 8, |c, _| if c & 0x8000 != 0 { c << 1 ^ 0x1021 } else { c << 1 })) }

/// Data rates sold on boxes; cycle times are rounded in the chip, so 2933 is stored as 2930 or so.
fn rate(ck_ps: i32) -> u32 {
    let raw = 2_000_000.0 / f64::from(ck_ps);
    let steps = [100.0 / 3.0 * 2.0, 100.0 / 3.0, 100.0];
    let near = steps.iter().map(|s| (raw / s).round() * s).min_by(|a, b| (a - raw).abs().total_cmp(&(b - raw).abs())).unwrap_or(raw);
    if (near - raw).abs() < raw * 0.006 { (near + 0.001).floor() as u32 } else { raw.round() as u32 }
}
fn cycles(ps: i32, ck: i32, tolerance: i32) -> u32 { (((ps * 1000 / ck) + tolerance) / 1000).max(0) as u32 }

fn profile(name: String, ck: i32, t: [i32; 5], volts: Option<f64>, ddr5: bool) -> Option<Profile> {
    if !(180..=3000).contains(&ck) || t[0] <= 0 { return None; }
    let n = |ps: i32| cycles(ps, ck, if ddr5 { 997 } else { 974 }); // JEDEC rounding rules: ignore the last 0.3% / 2.5% of a cycle
    let mut cl = n(t[0]);
    if ddr5 { cl += cl % 2; } // DDR5 only has even CAS latencies
    let p = Profile { name, mts: rate(ck), cl, rcd: n(t[1]), rp: n(t[2]), ras: n(t[3]), rc: n(t[4]), volts };
    ((3..=80).contains(&p.cl) && (3..=90).contains(&p.rcd) && (3..=90).contains(&p.rp)).then_some(p)
}

pub fn parse(raw: &[u8]) -> Option<Spd> {
    let b = Bytes(raw);
    match b.u(2) { 0x0B if raw.len() >= 128 => ddr3(&b), 0x0C | 0x0E if raw.len() >= 128 => ddr4(&b), 0x12 | 0x14 if raw.len() >= 128 => ddr5(&b), _ => None }
}
fn ddr3(b: &Bytes) -> Option<Spd> {
    let covered = if b.u(0) & 0x80 != 0 { 117 } else { 126 };
    if crc16(&b.0[..covered]) as i32 != b.u16(126) { return None; }
    let hi = |at: usize, lo: usize, shift: u32| ((((b.u(at) >> shift) & 0xF) << 8 | b.u(lo)) * 125) as i32;
    let mut profiles: Vec<Profile> = profile("JEDEC".into(), b.ps(12, 34), [b.ps(16, 35), b.ps(18, 36), b.ps(20, 37), hi(21, 22, 0), hi(21, 23, 4) + b.fine(38)], Some(if b.u(6) & 2 != 0 { 1.35 } else { 1.5 }), false).into_iter().collect();
    if b.u(176) == 0x0C && b.u(177) == 0x4A {
        for (i, o) in [185usize, 220].into_iter().enumerate() {
            if b.u(178) >> i & 1 == 0 { continue; }
            let (num, den) = (b.u(180 + 2 * i), b.u(181 + 2 * i));
            let unit = |x: u32| if den == 0 { 0 } else { (x * num * 1000 / den) as i32 };
            let ck = unit(b.u(o + 1)) + if b.u(179) >= 0x13 { b.fine(211 + 16 * i) } else { 0 };
            let v = b.u(o);
            let volts = f64::from((v >> 5 & 3) * 100 + (v & 0x1F) * 5) / 100.0;
            profiles.extend(profile(format!("XMP {}", i + 1), ck, [unit(b.u(o + 2)), unit(b.u(o + 7)), unit(b.u(o + 6)), unit((b.u(o + 9) & 0xF) << 8 | b.u(o + 10)), unit((b.u(o + 9) >> 4) << 8 | b.u(o + 11))], Some(volts).filter(|v| *v > 1.0), false));
        }
    }
    let (ranks, width, bus) = ((b.u(7) >> 3 & 7) + 1, 4 << (b.u(7) & 7), 8 << (b.u(8) & 7));
    Some(Spd { kind: "DDR3", form: if b.u(3) & 0xF == 3 { "SODIMM" } else { "DIMM" }, gb: f64::from(256u32 << (b.u(4) & 0xF)) / 8.0 * f64::from(bus) / f64::from(width) * f64::from(ranks) / 1024.0, ranks, width, ecc: b.u(8) >> 3 & 3 == 1,
        maker: b.maker(117), dram_maker: b.maker(148), part: b.text(128, 18), date: b.date(120), profiles, complete: b.0.len() >= 256 })
}
fn ddr4(b: &Bytes) -> Option<Spd> {
    if crc16(&b.0[..126]) as i32 != b.u16(126) { return None; }
    let long = |hi: usize, lo: usize, shift: u32| ((((b.u(hi) >> shift) & 0xF) << 8 | b.u(lo)) * 125) as i32;
    let complete = b.0.len() >= 512;
    let mut profiles: Vec<Profile> = profile("JEDEC".into(), b.ps(18, 125), [b.ps(24, 123), b.ps(25, 122), b.ps(26, 121), long(27, 28, 0), long(27, 29, 4) + b.fine(120)], Some(1.2), false).into_iter().collect();
    if complete && b.u(384) == 0x0C && b.u(385) == 0x4A {
        for (i, o) in [393usize, 440].into_iter().enumerate() {
            if b.u(386) >> i & 1 == 0 { continue; }
            let v = b.u(o);
            profiles.extend(profile(format!("XMP {}", i + 1), b.ps(o + 3, o + 38), [b.ps(o + 8, o + 37), b.ps(o + 9, o + 36), b.ps(o + 10, o + 35), long(o + 11, o + 12, 0), long(o + 11, o + 13, 4) + b.fine(o + 34)], Some(f64::from(v >> 7) + f64::from(v & 0x7F) / 100.0).filter(|v| *v > 1.0), false));
        }
    }
    let (ranks, width, bus) = ((b.u(12) >> 3 & 7) + 1, 4 << (b.u(12) & 7), 8 << (b.u(13) & 7));
    let density = match b.u(4) & 0xF { n @ 0..=7 => 256u32 << n, 8 => 12288, 9 => 24576, _ => 0 };
    let dies = if b.u(6) & 3 == 2 { (b.u(6) >> 4 & 7) + 1 } else { 1 };
    Some(Spd { kind: "DDR4", form: if matches!(b.u(3) & 0xF, 3 | 9) { "SODIMM" } else { "DIMM" }, gb: f64::from(density) / 8.0 * f64::from(bus) / f64::from(width) * f64::from(ranks * dies) / 1024.0, ranks, width, ecc: b.u(13) >> 3 & 1 == 1,
        maker: b.maker(320), dram_maker: b.maker(350), part: b.text(329, 20), date: b.date(323), profiles, complete })
}
fn ddr5(b: &Bytes) -> Option<Spd> {
    let complete = b.0.len() >= 1024;
    // Only a full read carries the checksum; a partial read is judged by plausible timings
    if b.0.len() >= 512 && crc16(&b.0[..510]) as i32 != b.u16(510) { return None; }
    let five = |o: usize| [b.u16(o), b.u16(o + 2), b.u16(o + 4), b.u16(o + 6), b.u16(o + 8)];
    let volt = |x: u32| Some(f64::from(x >> 5) + f64::from(x & 0x1F) * 0.05).filter(|v| *v > 0.8);
    let mut profiles: Vec<Profile> = profile("JEDEC".into(), b.u16(20), five(30), Some(1.1), true).into_iter().collect();
    if complete && b.u(640) == 0x0C && b.u(641) == 0x4A {
        for i in 0..3usize { let o = 704 + 64 * i; if b.u(643) >> i & 1 == 1 { profiles.extend(profile(format!("XMP {}", i + 1), b.u16(o + 5), five(o + 13), volt(b.u(o + 1)), true)); } }
    }
    if complete && b.0[832..836] == *b"EXPO" {
        for i in 0..2usize { let o = 842 + 40 * i; { profiles.extend(profile(format!("EXPO {}", i + 1), b.u16(o + 4), five(o + 6), volt(b.u(o)), true)); } }
    }
    if profiles.is_empty() { return None; }
    let gbit = [0u32, 4, 8, 12, 16, 24, 32, 48, 64].get((b.u(4) & 0x1F) as usize).copied().unwrap_or(0);
    let dies = match b.u(4) >> 5 { n @ 2..=5 => 1 << (n - 1), _ => 1 };
    let (ranks, width) = ((b.u(234) >> 3 & 7) + 1, 4 << (b.u(6) >> 5 & 3));
    let (subs, bus) = (if b.u(235) >> 5 & 3 == 1 { 2 } else { 1 }, 8 << (b.u(235) & 7));
    Some(Spd { kind: "DDR5", form: if matches!(b.u(3) & 0xF, 3 | 5 | 6) { "SODIMM" } else { "DIMM" }, gb: if b.0.len() >= 512 { f64::from(gbit * dies * ranks * subs * bus / width) / 8.0 } else { 0.0 }, ranks: if b.0.len() >= 512 { ranks } else { 0 }, width, ecc: b.u(235) >> 3 & 3 > 0,
        maker: if complete { b.maker(512) } else { String::new() }, dram_maker: if complete { b.maker(552) } else { String::new() }, part: if complete { b.text(521, 30) } else { String::new() }, date: if complete { b.date(515) } else { String::new() }, profiles, complete })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    fn put(d: &mut [u8], o: usize, v: &[u8]) { d[o..o + v.len()].copy_from_slice(v); }
    /// 8 GB DDR4-2666 stick with a 3200 CL16-18-18-36 profile at 1.35 V, as printed on common kits
    pub fn ddr4_kit() -> Vec<u8> {
        let mut d = vec![0u8; 512];
        put(&mut d, 0, &[0x23, 0x11, 0x0C, 0x02, 0x85, 0x21, 0, 0]);
        d[12] = 0x01; d[13] = 0x03; d[18] = 6; // 0.75 ns = 2666
        put(&mut d, 24, &[0x6E, 0x6E, 0x6E, 0x11, 0x00, 0x6E]); // 13.75 ns; tRAS 32 ns; tRC 45.75 ns
        let c = crc16(&d[..126]).to_le_bytes(); put(&mut d, 126, &c);
        put(&mut d, 320, &[0x01, 0x98, 0, 0x21, 0x14]); put(&mut d, 329, b"KHX3200C16D4/8GX    "); put(&mut d, 350, &[0x80, 0xAD]);
        put(&mut d, 384, &[0x0C, 0x4A, 0x01, 0x20]);
        d[393] = 0x80 | 35; d[396] = 5; // 0.625 ns
        put(&mut d, 401, &[80, 90, 90, 0x10, 180, 0xC0]); // 10 / 11.25 / 11.25 / 22.5 / 56 ns
        d
    }
    #[test]
    fn ddr4_with_xmp() {
        let s = parse(&ddr4_kit()).unwrap();
        assert_eq!((s.kind, s.form, s.gb, s.ranks, s.width, s.ecc), ("DDR4", "DIMM", 8.0, 1, 8, false));
        assert_eq!((s.maker.as_str(), s.dram_maker.as_str(), s.part.as_str(), s.date.as_str()), ("Kingston", "SK hynix", "KHX3200C16D4/8GX", "Week 14, 2021"));
        let (j, x) = (&s.profiles[0], &s.profiles[1]);
        assert_eq!((j.mts, j.cl, j.rcd, j.rp, j.ras), (2666, 19, 19, 19, 43));
        assert_eq!((x.name.as_str(), x.mts, x.cl, x.rcd, x.rp, x.ras, x.volts), ("XMP 1", 3200, 16, 18, 18, 36, Some(1.35)));
        let half = parse(&ddr4_kit()[..256]).unwrap(); // only the first page could be read
        assert_eq!((half.profiles.len(), half.complete, half.part.as_str()), (1, false, ""));
    }
    #[test]
    fn ddr5_with_xmp_and_expo() {
        let mut d = vec![0u8; 1024];
        d[2] = 0x12; d[3] = 0x02; d[4] = 0x04; d[6] = 0x20; d[234] = 0; d[235] = 0x22; // 16 Gbit x8, 1 rank, 2 x 32 bit
        let t = |d: &mut [u8], o: usize, ck: u16, at: usize, v: [u16; 5]| { put(d, o, &ck.to_le_bytes()); for (i, x) in v.iter().enumerate() { put(d, at + 2 * i, &x.to_le_bytes()); } };
        t(&mut d, 20, 416, 30, [16640, 16640, 16640, 32000, 48640]); // 4800 CL40-40-40-77
        let c = crc16(&d[..510]).to_le_bytes(); put(&mut d, 510, &c);
        put(&mut d, 512, &[0x04, 0xCD]); put(&mut d, 515, &[0x23, 0x40]); put(&mut d, 521, b"F5-6000J3038F16G"); put(&mut d, 552, &[0x80, 0xAD]);
        put(&mut d, 640, &[0x0C, 0x4A, 0x30, 1]); d[705] = 0x27; t(&mut d, 709, 333, 717, [9990, 12654, 12654, 31968, 44622]);
        put(&mut d, 832, b"EXPO"); d[837] = 1; d[842] = 0x27; t(&mut d, 846, 333, 848, [9990, 12654, 12654, 31968, 44622]);
        let s = parse(&d).unwrap();
        assert_eq!((s.gb, s.maker.as_str(), s.part.as_str(), s.dram_maker.as_str()), (16.0, "G.Skill", "F5-6000J3038F16G", "SK hynix"));
        assert_eq!(s.profiles.iter().map(|p| (p.name.as_str(), p.mts, p.cl, p.rcd, p.rp, p.ras, p.volts)).collect::<Vec<_>>(), [("JEDEC", 4800, 40, 40, 40, 77, Some(1.1)), ("XMP 1", 6000, 30, 38, 38, 96, Some(1.35)), ("EXPO 1", 6000, 30, 38, 38, 96, Some(1.35))]);
        assert_eq!(parse(&d[..128]).unwrap().profiles[0].cl, 40);
    }
    #[test]
    fn damaged_data_is_rejected() {
        let mut d = ddr4_kit(); d[24] ^= 4; assert!(parse(&d).is_none());
        for n in 0..512 { let _ = parse(&ddr4_kit()[..n]); }
        assert!(parse(&[0xFF; 512]).is_none());
        let mut x = 9u32;
        for k in 0..400 { let mut j: Vec<u8> = (0..1024).map(|_| { x = x.wrapping_mul(1664525).wrapping_add(1013904223); (x >> 24) as u8 }).collect(); j[2] = [0x0B, 0x0C, 0x12][k % 3]; if k % 3 == 1 { let c = crc16(&j[..126]).to_le_bytes(); put(&mut j, 126, &c); } if k % 3 == 2 { let c = crc16(&j[..510]).to_le_bytes(); put(&mut j, 510, &c); } let _ = parse(&j); }
    }
}
