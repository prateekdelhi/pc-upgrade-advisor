//! Speed measurements of processor, memory, drive and graphics.
use crate::hw;
use serde_json::{Value, json};
use crate::load::GpuRun;
use std::{hint::black_box, io::Write, sync::atomic::{AtomicBool, Ordering::Relaxed}, time::{Duration, Instant}};

/// Units of work per second that give 1000 points: one core of the machine used for tuning. Changing these breaks comparison with saved results.
const REF: [f64; 4] = [813.0, 12763.0, 15277.0, 3723.0];
pub const TESTS: [&str; 4] = ["Compression", "Physics (decimal numbers)", "Matrix (AI and graphics style)", "Sorting"];

pub struct Work { text: Vec<u8>, a: Vec<f32>, b: Vec<f32>, numbers: Vec<u32> }
impl Work {
    pub fn new() -> Work {
        let mut x = 0x2545_F491u32;
        let mut next = || { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x };
        let words: Vec<Vec<u8>> = (0..600).map(|_| (0..3 + next() % 8).map(|_| b'a' + (next() % 26) as u8).collect()).collect();
        let mut text = Vec::with_capacity(70_000);
        while text.len() < 65_536 { text.extend(&words[(next() % 600).min(next() % 600) as usize]); text.push(b' '); }
        Work { text, a: (0..64 * 64).map(|_| (next() % 1000) as f32 / 1000.0).collect(), b: (0..64 * 64).map(|_| (next() % 1000) as f32 / 1000.0).collect(), numbers: (0..16_384).map(|_| next()).collect() }
    }
    /// Does one unit of a test and returns a checksum, which must be the same every time
    pub fn unit(&self, test: usize) -> u64 {
        match test {
            0 => { let mut e = flate2::write::DeflateEncoder::new(Vec::with_capacity(40_000), flate2::Compression::new(6)); e.write_all(black_box(&self.text)).unwrap(); let v = e.finish().unwrap(); v.iter().fold(v.len() as u64, |h, b| h.wrapping_mul(31).wrapping_add(u64::from(*b))) }
            1 => {
                let mut p = [[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 39.5], [4.84, -1.16, -0.10, 0.6, 2.8, -0.02, 0.0377], [8.34, 4.12, -0.40, -1.01, 1.8, 0.008, 0.0113], [12.9, -15.1, -0.22, 1.08, 0.87, -0.01, 0.0017], [15.4, -25.9, 0.18, 0.98, 0.59, -0.03, 0.002f64]];
                for _ in 0..2_000 {
                    for i in 0..5 { for j in i + 1..5 {
                        let d = [p[i][0] - p[j][0], p[i][1] - p[j][1], p[i][2] - p[j][2]];
                        let q = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
                        let m = 0.001 / (q * q.sqrt());
                        for k in 0..3 { let (mi, mj) = (p[i][6], p[j][6]); p[i][3 + k] -= d[k] * mj * m; p[j][3 + k] += d[k] * mi * m; }
                    } }
                    for b in &mut p { for k in 0..3 { b[k] += 0.001 * b[3 + k]; } }
                }
                black_box(p).iter().flatten().fold(0, |h, v| h ^ v.to_bits().rotate_left(7))
            }
            2 => {
                let mut c = vec![0f32; 64 * 64];
                for i in 0..64 { for k in 0..64 { let x = self.a[i * 64 + k]; for j in 0..64 { c[i * 64 + j] += x * self.b[k * 64 + j]; } } }
                black_box(&c).iter().fold(0u64, |h, v| h.rotate_left(5) ^ u64::from(v.to_bits()))
            }
            _ => { let mut v = black_box(&self.numbers).clone(); v.sort(); v.iter().step_by(97).fold(0u64, |h, x| h.rotate_left(9) ^ u64::from(*x)) }
        }
    }
}
/// Units per second of one test on `n` threads
fn rate(test: usize, n: usize, ms: u64, stop: &AtomicBool) -> f64 {
    let end = Instant::now() + Duration::from_millis(ms);
    std::thread::scope(|s| {
        let t: Vec<_> = (0..n).map(|_| s.spawn(move || { let (w, start, mut c) = (Work::new(), Instant::now(), 0u64); while Instant::now() < end && !stop.load(Relaxed) { for _ in 0..4 { black_box(w.unit(test)); } c += 4; } c as f64 / start.elapsed().as_secs_f64() })).collect();
        t.into_iter().map(|h| h.join().unwrap_or(0.0)).sum()
    })
}
/// Read and copy speed in GB/s, and delay of a random access in ns
fn memory(n: usize) -> (f64, f64, f64) {
    const MB: usize = 1 << 20;
    let (n, each) = (n.clamp(1, 8), 64 * MB / 8);
    let run = |copy: bool| -> f64 {
        std::thread::scope(|s| {
            let t: Vec<_> = (0..n).map(|k| s.spawn(move || {
                let (src, mut dst) = (vec![k as u64 + 1; each], vec![0u64; if copy { each } else { 0 }]);
                let (start, mut bytes) = (Instant::now(), 0f64);
                while start.elapsed().as_millis() < 700 {
                    if copy { dst.copy_from_slice(black_box(&src)); black_box(&dst); } else { black_box(black_box(&src).chunks_exact(8).fold([0u64; 8], |mut a, c| { for i in 0..8 { a[i] ^= c[i]; } a })); }
                    bytes += (each * 8) as f64;
                }
                bytes / start.elapsed().as_secs_f64() / 1e9
            })).collect();
            t.into_iter().map(|h| h.join().unwrap_or(0.0)).sum()
        })
    };
    // One endless loop through 128 MB in random order, one step per 64-byte line, so nothing can be guessed ahead
    let lines = 128 * MB / 64;
    let (mut next, mut x): (Vec<u32>, u64) = ((0..lines as u32).collect(), 88_172_645_463_325_252);
    for i in (1..lines).rev() { x ^= x << 13; x ^= x >> 7; x ^= x << 17; next.swap(i, (x % i as u64) as usize); }
    let mut ring = vec![[0u32; 16]; lines];
    for (r, n) in ring.iter_mut().zip(&next) { r[0] = *n; }
    drop(next);
    let (mut at, start) = (0u32, Instant::now());
    for _ in 0..3_000_000 { at = ring[at as usize][0]; }
    black_box(at);
    let delay = start.elapsed().as_nanos() as f64 / 3e6;
    drop(ring);
    (run(false), run(true), delay)
}


/// Buffer on a 4096-byte border, which reading past the system's file cache requires
#[repr(C, align(4096))] #[derive(Clone)] struct Page([u8; 4096]);
fn bytes(v: &mut [Page]) -> &mut [u8] { unsafe { std::slice::from_raw_parts_mut(v.as_mut_ptr() as *mut u8, v.len() * 4096) } }
fn open_raw(p: &std::path::Path, write: bool) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true).write(write).create(write);
    #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt; if let Ok(f) = o.clone().custom_flags(libc::O_DIRECT).open(p) { return Ok(f); } }
    #[cfg(windows)] { use std::os::windows::fs::OpenOptionsExt; o.custom_flags(0x2000_0000 | if write { 0x8000_0000 } else { 0 }); } // no buffering, write through
    o.open(p)
}
fn read_at(f: &std::fs::File, b: &mut [u8], at: u64) -> std::io::Result<usize> { #[cfg(unix)] { std::os::unix::fs::FileExt::read_at(f, b, at) } #[cfg(windows)] { std::os::windows::fs::FileExt::seek_read(f, b, at) } }
/// Speed of the drive that holds `folder`: a 1 GB test file is written, read and deleted.
fn drive(folder: &std::path::Path, stop: &AtomicBool) -> Option<Value> {
    struct Gone(std::path::PathBuf);
    impl Drop for Gone { fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); } }
    let path = Gone(folder.join("speed-test.tmp"));
    const CHUNK: usize = 4 << 20;
    let limit = Duration::from_secs(8);
    let mut b = vec![Page([0; 4096]); CHUNK / 4096];
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    for c in bytes(&mut b).chunks_exact_mut(8) { x ^= x << 13; x ^= x >> 7; x ^= x << 17; c.copy_from_slice(&x.to_le_bytes()); } // cannot be compressed by the drive
    let f = open_raw(&path.0, true).ok()?;
    let (t, mut size) = (Instant::now(), 0u64);
    while size < 1 << 30 && t.elapsed() < limit && !stop.load(Relaxed) { (&f).write_all(bytes(&mut b)).ok()?; size += CHUNK as u64; }
    f.sync_all().ok()?;
    let write = size as f64 / t.elapsed().as_secs_f64() / 1e6;
    drop(f);
    let f = open_raw(&path.0, false).ok()?;
    let (t, mut n) = (Instant::now(), 0u64);
    while n < size && t.elapsed() < limit && !stop.load(Relaxed) { if read_at(&f, bytes(&mut b), n).ok()? == 0 { break; } n += CHUNK as u64; }
    let read = n as f64 / t.elapsed().as_secs_f64() / 1e6;
    let random = |threads: usize| -> f64 {
        std::thread::scope(|s| {
            let h: Vec<_> = (0..threads).map(|k| { let f = &f; s.spawn(move || {
                let (mut p, mut x, mut n, t) = (vec![Page([0; 4096]); 1], 0x2545_F491_4F6C_DD1Du64.wrapping_mul(k as u64 + 1), 0u64, Instant::now());
                while t.elapsed().as_millis() < 1500 && !stop.load(Relaxed) { x ^= x << 13; x ^= x >> 7; x ^= x << 17; if read_at(f, bytes(&mut p), x % (size / 4096) * 4096).is_err() { break; } n += 1; }
                n as f64 / t.elapsed().as_secs_f64()
            }) }).collect();
            h.into_iter().map(|h| h.join().unwrap_or(0.0)).sum()
        })
    };
    let (one, many) = (random(1), random(32));
    let r = |v: f64| (v * 10.0).round() / 10.0;
    Some(json!({"readMBs": read.round(), "writeMBs": write.round(), "random1MBs": r(one * 4096.0 / 1e6), "random32MBs": r(many * 4096.0 / 1e6), "iops": many.round()}))
}

pub struct Progress<'a> { pub stop: &'a AtomicBool, pub tell: &'a (dyn Fn(f64, &str) + Sync) }
/// Measures processor, memory, drive and graphics. `with` can leave out the slower parts.
pub fn measure(p: &Progress, folder: &std::path::Path, with_gpu: bool) -> Option<Value> {
    let (threads, mut single, mut multi, mut clock) = (hw::cpuid::allowed().len(), vec![], vec![], 0f64);
    for (k, list, from) in [(1, &mut single, 0), (threads, &mut multi, 4)] {
        for t in 0..4 {
            (p.tell)((from + t) as f64 / 11.0, &format!("Processor: {}, {}", TESTS[t].to_lowercase(), if k == 1 { "one thread".into() } else { format!("{k} threads") }));
            list.push(rate(t, k, 1200, p.stop) / REF[t] * 1000.0);
            if k == 1 { clock = clock.max(hw::cpuid::measured_mhz(20)); }
            if p.stop.load(Relaxed) { return None; }
        }
    }
    (p.tell)(8.0 / 11.0, "Memory");
    let (read, copy, delay) = memory(threads);
    let mean = |v: &[f64]| (v.iter().map(|x| x.ln()).sum::<f64>() / v.len() as f64).exp().round();
    let one = |x: f64| (x * 10.0).round() / 10.0;
    let mut out = json!({"single": mean(&single), "multi": mean(&multi), "threads": threads, "tests": (0..4).map(|i| json!([TESTS[i], single[i].round(), multi[i].round()])).collect::<Vec<_>>(), "readGBs": one(read), "copyGBs": one(copy), "latencyNs": one(delay), "clockMHz": clock.round()});
    if p.stop.load(Relaxed) { return None; }
    (p.tell)(9.0 / 11.0, "Drive");
    out["drive"] = drive(folder, p.stop).unwrap_or(Value::Null);
    if with_gpu && !p.stop.load(Relaxed) {
        (p.tell)(10.0 / 11.0, "Graphics");
        if let Ok(mut g) = GpuRun::start("bench", 6, 0) {
            let t = Instant::now();
            while g.ended().is_none() && t.elapsed().as_secs() < 40 && !p.stop.load(Relaxed) { std::thread::sleep(Duration::from_millis(100)); }
            let s = g.get();
            if s.gflops > 0.0 && !crate::load::software(&s.renderer) { out["gpu"] = json!({"gflops": s.gflops.round(), "name": s.renderer}); }
        }
    }
    (!p.stop.load(Relaxed)).then_some(out)
}
#[cfg(test)]
#[test]
fn work_repeats_exactly() { let (a, b) = (Work::new(), Work::new()); for t in 0..4 { assert_eq!(a.unit(t), b.unit(t)); } }
