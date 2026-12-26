//! Monitor description block
pub struct Screen { pub name: String, pub maker: String, pub inches: Option<f64>, pub native: Option<(u32, u32, f64)>, pub year: Option<u32> }
pub fn parse(b: &[u8]) -> Option<Screen> {
    if b.len() < 128 || b[..8] != [0, 255, 255, 255, 255, 255, 255, 0] || b[..128].iter().fold(0u8, |a, x| a.wrapping_add(*x)) != 0 { return None; }
    let id = u16::from(b[8]) << 8 | u16::from(b[9]);
    let maker = [10, 5, 0].iter().map(|s| (((id >> s) & 0x1F) as u8 + b'@') as char).collect();
    let (mut name, mut native) = (String::new(), None);
    for (i, d) in b[54..126].chunks(18).enumerate() {
        let clock = u32::from(d[0]) | u32::from(d[1]) << 8;
        if clock == 0 { if d[3] == 0xFC { name = d[5..].iter().take_while(|c| **c != b'\n').map(|c| *c as char).collect::<String>().trim().into(); } }
        else if i == 0 {
            let (w, hb, h, vb) = (u32::from(d[2]) | u32::from(d[4] >> 4) << 8, u32::from(d[3]) | u32::from(d[4] & 15) << 8, u32::from(d[5]) | u32::from(d[7] >> 4) << 8, u32::from(d[6]) | u32::from(d[7] & 15) << 8);
            if w > 0 && h > 0 { native = Some((w, h, f64::from(clock) * 10_000.0 / f64::from((w + hb) * (h + vb)))); }
        }
    }
    let (w, h) = (f64::from(b[21]), f64::from(b[22]));
    Some(Screen { name, maker, inches: (w > 0.0 && h > 0.0).then(|| (w * w + h * h).sqrt() / 2.54), native, year: (b[17] > 0).then(|| 1990 + u32::from(b[17])) })
}
#[cfg(test)]
#[test]
fn reads_a_monitor() {
    let mut e = vec![0u8; 128];
    e[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
    e[8..10].copy_from_slice(&[0x10, 0xAC]); e[17] = 31; e[21] = 60; e[22] = 34;
    e[54..72].copy_from_slice(&[0x02, 0x3A, 0x80, 0x18, 0x71, 0x38, 0x2D, 0x40, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    e[72..90].copy_from_slice(b"\0\0\0\xFC\0DELL P2722H\n ");
    e[127] = 0u8.wrapping_sub(e.iter().fold(0u8, |a, x| a.wrapping_add(*x)));
    let s = parse(&e).unwrap();
    assert_eq!((s.maker.as_str(), s.name.as_str(), s.year, s.inches.unwrap().round()), ("DEL", "DELL P2722H", Some(2021), 27.0));
    let n = s.native.unwrap(); assert_eq!((n.0, n.1, n.2.round()), (1920, 1080, 60.0));
    assert!(parse(&e[..100]).is_none());
}
