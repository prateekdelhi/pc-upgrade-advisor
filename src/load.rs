//! Load tests: every thread repeats known calculations and compares the answers. A wrong answer means unstable hardware.
use crate::{bench::Work, hw::{cpuid, sensors::Monitor}};
use serde_json::{Value, json};
use std::{hint::black_box, io::{BufRead, BufReader}, process::{Child, Command, Stdio}, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed}}, time::{Duration, Instant}};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Cpu, Heat, Cores, Memory, Gpu, Vram, Power }
impl Kind {
    pub const ALL: [Kind; 7] = [Kind::Cpu, Kind::Heat, Kind::Cores, Kind::Memory, Kind::Gpu, Kind::Vram, Kind::Power];
    pub fn id(self) -> &'static str { match self { Kind::Cpu => "cpu", Kind::Heat => "heat", Kind::Cores => "cores", Kind::Memory => "memory", Kind::Gpu => "gpu", Kind::Vram => "vram", Kind::Power => "power" } }
    pub fn from_id(s: &str) -> Option<Kind> { Kind::ALL.into_iter().find(|k| k.id() == s) }
    pub fn name(self) -> &'static str { match self { Kind::Cpu => "Processor", Kind::Heat => "Processor, maximum heat", Kind::Cores => "Core by core", Kind::Memory => "Memory", Kind::Gpu => "Graphics", Kind::Vram => "Graphics memory", Kind::Power => "Power supply" } }
    pub fn about(self) -> &'static str {
        match self {
            Kind::Cpu => "Mixed work on every thread: compression, physics, matrices, sorting. The best first test.",
            Kind::Heat => "Dense AVX2 calculations that draw the most power. Shows whether the cooler is enough.",
            Kind::Cores => "Loads one core at a time at its highest clock. Finds a single weak core.",
            Kind::Memory => "Fills free memory with patterns and reads them back. Finds bad or unstable sticks.",
            Kind::Gpu => "Heavy 3D work in its own window. Every picture is checked for wrong pixels.",
            Kind::Vram => "Fills graphics memory with patterns and checks them.",
            Kind::Power => "Processor and graphics at full load together. Finds a weak power supply. The hardest test: save your work first.",
        }
    }
    pub fn uses_gpu(self) -> bool { matches!(self, Kind::Gpu | Kind::Vram | Kind::Power) }
}
#[derive(Clone, Debug)]
pub struct Plan { pub kind: Kind, pub seconds: u64, pub threads: usize, /** 10 seconds of load, 3 of rest */ pub pulses: bool, pub stop_on_error: bool, pub max_temp: f64, pub memory_pct: f64, pub vram_mb: u64 }
impl Plan { pub fn new(kind: Kind, seconds: u64) -> Plan { Plan { kind, seconds, threads: cpuid::allowed().len(), pulses: false, stop_on_error: false, max_temp: 100.0, memory_pct: 80.0, vram_mb: 0 } } }

#[derive(Clone, Debug, Default)]
pub struct Status { pub running: bool, pub kind: Option<Kind>, pub seconds: f64, pub total: f64, pub speed: Option<f64>, pub gflops: Option<f64>, pub errors: Vec<u64>, pub gpu_errors: u64, pub fps: Option<f64>, pub renderer: String, pub detail: String, pub active: Option<usize>, pub result: Option<Value> }
#[derive(Clone, Default)]
pub struct Tester { state: Arc<Mutex<Status>>, busy: Arc<AtomicBool>, stop: Arc<AtomicBool> }

// ---- processor work ----
/// Fused multiply-add over a block of memory, 24 operations per step. Returns a checksum and the number of calculations.
#[target_feature(enable = "avx2,fma")]
fn burn_avx2(data: &[f64], rounds: usize) -> (u64, f64) {
    use std::arch::x86_64::*;
    let n = data.len() / 48 * 48;
    unsafe {
        let mut r = [_mm256_set1_pd(1.0); 12];
        let k = _mm256_set1_pd(0.999_999);
        for _ in 0..rounds {
            let mut i = 0;
            while i < n { let p = data.as_ptr().add(i); for (j, x) in r.iter_mut().enumerate() { *x = _mm256_fmadd_pd(*x, k, _mm256_load_pd(p.add(4 * j))); } i += 48; }
        }
        let mut o = [0f64; 4];
        let mut h = 0u64;
        for x in r { _mm256_storeu_pd(o.as_mut_ptr(), x); for v in o { h = h.rotate_left(11) ^ v.to_bits(); } }
        (h, (n * rounds * 2) as f64)
    }
}
fn burn_plain(data: &[f64], rounds: usize) -> (u64, f64) {
    let n = data.len() / 16 * 16;
    let mut r = [1.0f64; 16];
    for _ in 0..rounds { for c in data[..n].chunks_exact(16) { for (x, v) in r.iter_mut().zip(c) { *x = *x * 0.999_999 + v; } } }
    (black_box(r).iter().fold(0, |h: u64, v| h.rotate_left(11) ^ v.to_bits()), (n * rounds * 2) as f64)
}
/// AVX loads need 32-byte alignment
#[repr(C, align(32))] struct Line([f64; 4]);
struct Burner { data: Vec<Line>, fast: bool, rounds: usize }
impl Burner {
    /// Most threads stay in the fast cache for heat; every eighth thread walks through 32 MB to load the memory path as well
    fn new(thread: usize) -> Burner {
        let n = if thread % 8 == 7 { 1 << 20 } else { 768 };
        Burner { data: (0..n).map(|i| Line([0, 1, 2, 3].map(|j| ((i * 4 + j) % 1013) as f64 / 1013.0 + 0.001))).collect(), fast: is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma"), rounds: if n > 768 { 1 } else { 1200 } }
    }
    fn unit(&self) -> (u64, f64) {
        let flat = unsafe { std::slice::from_raw_parts(self.data.as_ptr() as *const f64, self.data.len() * 4) };
        if self.fast { unsafe { burn_avx2(flat, self.rounds) } } else { burn_plain(flat, self.rounds) }
    }
}
/// The answer most of five runs agree on
fn majority(mut f: impl FnMut() -> u64) -> u64 { let v: Vec<u64> = (0..5).map(|_| f()).collect(); *v.iter().max_by_key(|x| v.iter().filter(|y| y == x).count()).unwrap() }

struct Shared { stop: AtomicBool, rest: AtomicBool, done: AtomicU64, flops: AtomicU64, errors: Vec<AtomicU64>, turn: AtomicU32 }
fn worker(kind: Kind, i: usize, cpu: usize, s: &Shared) {
    cpuid::pin(cpu);
    let (w, b) = (Work::new(), Burner::new(i));
    let right: Vec<u64> = (0..4).map(|t| majority(|| w.unit(t))).collect();
    let hot = majority(|| b.unit().0);
    let mut k = 0usize;
    while !s.stop.load(Relaxed) {
        if s.rest.load(Relaxed) || (kind == Kind::Cores && s.turn.load(Relaxed) as usize != i) { std::thread::sleep(Duration::from_millis(20)); continue; }
        let bad = if kind == Kind::Cpu || (kind == Kind::Cores && k % 2 == 1) {
            const ORDER: [usize; 7] = [1, 2, 0, 2, 3, 2, 1];
            let t = ORDER[k / 2 % 7];
            w.unit(t) != right[t]
        } else { let (h, f) = b.unit(); s.flops.fetch_add(f as u64, Relaxed); h != hot };
        if bad { s.errors[i].fetch_add(1, Relaxed); }
        s.done.fetch_add(1, Relaxed);
        k += 1;
    }
}

// ---- memory ----
/// One pass over this thread's share: write a pattern, read it back, then the same with every bit flipped
fn memory_pass(m: &mut [u64], pass: u64, stop: &AtomicBool, bytes: &AtomicU64) -> u64 {
    let value = |i: usize| -> u64 { match pass % 6 { 0 => (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15), 1 => 0x5555_5555_5555_5555, 2 => 0, 3 => 1u64 << ((i as u64 + pass) % 64), 4 => i as u64, _ => { let x = (i as u64 ^ pass).wrapping_mul(0xBF58_476D_1CE4_E5B9); x ^ x >> 29 } } };
    let mut bad = 0;
    for flip in [0u64, u64::MAX] {
        for (k, c) in m.chunks_mut(1 << 17).enumerate() { if stop.load(Relaxed) { return bad; } for (i, x) in c.iter_mut().enumerate() { *x = value((k << 17) + i) ^ flip; } }
        for (k, c) in m.chunks_mut(1 << 17).enumerate() { if stop.load(Relaxed) { return bad; } let c = black_box(&*c); bad += c.iter().enumerate().filter(|(i, x)| **x != value((k << 17) + i) ^ flip).count() as u64; bytes.fetch_add(c.len() as u64 * 16, Relaxed); }
    }
    bad
}

// ---- graphics, in a process of its own: a crash of the driver does not take this program down ----
#[derive(Clone, Default)]
pub struct GpuState { pub renderer: String, pub fps: f64, pub gflops: f64, pub errors: u64, pub mb: f64, pub failed: String, pub done: bool }
pub struct GpuRun { child: Child, pub state: Arc<Mutex<GpuState>> }
impl GpuRun {
    pub fn start(mode: &str, seconds: u64, mb: u64) -> Result<GpuRun, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut c = Command::new(exe);
        c.args(["--gpu-worker", mode, &seconds.to_string(), &mb.to_string()]).stdout(Stdio::piped()).stderr(Stdio::null()).stdin(Stdio::null());
        // Laptops with two graphics chips: ask for the fast one
        #[cfg(unix)] { c.env("DRI_PRIME", std::env::var("DRI_PRIME").unwrap_or("1".into())); if std::path::Path::new("/proc/driver/nvidia/version").exists() { c.env("__NV_PRIME_RENDER_OFFLOAD", "1").env("__GLX_VENDOR_LIBRARY_NAME", "nvidia"); } }
        let mut child = c.spawn().map_err(|e| format!("The graphics test could not start: {e}"))?;
        let (state, out) = (Arc::new(Mutex::new(GpuState::default())), child.stdout.take().unwrap());
        let s = state.clone();
        std::thread::spawn(move || for l in BufReader::new(out).lines().map_while(Result::ok) {
            let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
            let mut s = s.lock().unwrap_or_else(|e| e.into_inner());
            let n = |k: &str, old: f64| v[k].as_f64().unwrap_or(old);
            *s = GpuState { renderer: v["renderer"].as_str().map_or(s.renderer.clone(), Into::into), fps: n("fps", s.fps), gflops: n("gflops", s.gflops), errors: n("errors", s.errors as f64) as u64, mb: n("mb", s.mb), failed: v["failed"].as_str().map_or(s.failed.clone(), Into::into), done: v["done"] == true || s.done };
        });
        Ok(GpuRun { child, state })
    }
    pub fn get(&self) -> GpuState { self.state.lock().unwrap_or_else(|e| e.into_inner()).clone() }
    /// None while it runs; else whether it ended as planned
    pub fn ended(&mut self) -> Option<bool> { match self.child.try_wait() { Ok(None) => None, Ok(Some(s)) => { std::thread::sleep(Duration::from_millis(50)); Some(s.success()) } Err(_) => Some(false) } }
}
impl Drop for GpuRun { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); } }

impl Tester {
    pub fn status(&self) -> Status { self.state.lock().unwrap_or_else(|e| e.into_inner()).clone() }
    pub fn stop(&self) { self.stop.store(true, Relaxed); }
    pub fn busy(&self) -> bool { self.busy.load(Relaxed) }
    /// Runs in the background; `done` gets the result. False when a test is already running.
    pub fn start(&self, plan: Plan, monitor: Monitor, done: impl FnOnce(&Value) + Send + 'static) -> bool {
        if self.busy.swap(true, Relaxed) { return false; }
        self.stop.store(false, Relaxed);
        let me = self.clone();
        std::thread::spawn(move || { let r = me.run(&plan, &monitor); done(&r); me.busy.store(false, Relaxed); });
        true
    }
    /// Runs the test here and returns its result
    pub fn run(&self, p: &Plan, monitor: &Monitor) -> Value {
        let threads = p.threads.clamp(1, cpuid::allowed().len());
        let cpus: Vec<usize> = cpuid::allowed().into_iter().take(threads).collect();
        let put = |f: &dyn Fn(&mut Status)| f(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()));
        put(&|s| *s = Status { running: true, kind: Some(p.kind), total: p.seconds as f64, detail: "Preparing".into(), errors: vec![0; if matches!(p.kind, Kind::Gpu | Kind::Vram) { 0 } else { threads }], ..Default::default() });
        let sh = Shared { stop: false.into(), rest: false.into(), done: 0.into(), flops: 0.into(), errors: (0..threads).map(|_| 0.into()).collect(), turn: 0.into() };
        let bytes = AtomicU64::new(0);
        let (mut why, mut speeds, mut gpu, mut size) = (String::new(), vec![], None, 0.0);
        let (mut hot_cpu, mut hot_gpu, mut watts, mut slowed, mut first_events, mut last_events) = (None::<f64>, None::<f64>, None::<f64>, 0u32, None::<u64>, None::<u64>);
        let (mut clocks, mut elapsed, mut gpu_seen) = (vec![], 0.0, GpuState::default());
        if p.kind.uses_gpu() {
            // The window needs a moment to open, and must outlast the time counted here
            match GpuRun::start(if p.kind == Kind::Vram { "vram" } else { "3d" }, p.seconds + 30, p.vram_mb) { Ok(g) => gpu = Some(g), Err(e) => why = e }
        }
        std::thread::scope(|scope| {
            match p.kind {
                Kind::Gpu | Kind::Vram => {}
                Kind::Memory => {
                    let free = available_bytes();
                    let take = ((free as f64 * p.memory_pct / 100.0) as u64).min(free.saturating_sub(700 << 20)).max(64 << 20);
                    size = take as f64 / 1e9;
                    let each = (take / 8 / threads as u64) as usize;
                    for i in 0..threads { let (sh, bytes) = (&sh, &bytes); scope.spawn(move || {
                        let mut m: Vec<u64> = Vec::new();
                        if m.try_reserve_exact(each).is_err() { return; }
                        m.resize(each, 0);
                        let mut pass = 0;
                        while !sh.stop.load(Relaxed) { let e = memory_pass(&mut m, pass, &sh.stop, bytes); sh.errors[i].fetch_add(e, Relaxed); pass += 1; }
                    }); }
                }
                k => for (i, c) in cpus.iter().enumerate() { let sh = &sh; scope.spawn(move || worker(if k == Kind::Power { Kind::Heat } else { k }, i, *c, sh)); },
            }
            let (mut start, mut at, mut last, mut last_flops, mut last_bytes) = (Instant::now(), Instant::now(), 0, 0, 0);
            if let Some(g) = &mut gpu { // wait for the first picture
                let t = Instant::now();
                while why.is_empty() && g.get().fps == 0.0 && g.get().mb == 0.0 { if let Some(_e) = g.ended() { let f = g.get().failed; why = if f.is_empty() { "The graphics test closed at once. Install the driver of your graphics card and try again.".into() } else { f }; } if t.elapsed().as_secs() > 60 { why = "The graphics test did not start within a minute.".into(); } if self.stop.load(Relaxed) { break; } std::thread::sleep(Duration::from_millis(100)); }
                start = Instant::now();
            }
            let mut ran = 0u32;
            while why.is_empty() && start.elapsed().as_secs_f64() < p.seconds as f64 && !self.stop.load(Relaxed) {
                std::thread::sleep(Duration::from_millis(1000));
                elapsed = start.elapsed().as_secs_f64();
                ran += 1;
                let phase = elapsed % 13.0;
                let rest = p.pulses && phase > 10.0;
                sh.rest.store(rest, Relaxed);
                if p.kind == Kind::Cores { sh.turn.store((elapsed / 5.0) as u32 % threads as u32, Relaxed); }
                let dt = at.elapsed().as_secs_f64(); at = Instant::now();
                let (d, f, b) = (sh.done.load(Relaxed), sh.flops.load(Relaxed), bytes.load(Relaxed));
                let speed = if p.kind == Kind::Memory { (b - last_bytes) as f64 / dt } else { (d - last) as f64 / dt };
                let gflops = (f > last_flops).then(|| (f - last_flops) as f64 / dt / 1e9);
                (last, last_flops, last_bytes) = (d, f, b);
                if let Some(g) = &mut gpu {
                    gpu_seen = g.get();
                    if let Some(ok) = g.ended() { why = if !gpu_seen.failed.is_empty() { gpu_seen.failed.clone() } else if ok { "The graphics window was closed.".into() } else { "The graphics test crashed. The graphics card, its driver or its power is not stable.".into() }; if !ok && gpu_seen.failed.is_empty() { gpu_seen.errors += 1; } }
                }
                let speed = if matches!(p.kind, Kind::Gpu | Kind::Vram) { gpu_seen.fps } else { speed };
                if !rest && !(p.pulses && phase < 1.5) { speeds.push(speed); }
                let s = monitor.last().unwrap_or_default();
                let up = |a: &mut Option<f64>, b: Option<f64>| if let Some(b) = b { *a = Some(a.unwrap_or(b).max(b)); };
                up(&mut hot_cpu, s.temp); up(&mut watts, s.watts); if let Some(g) = s.gpu() { up(&mut hot_gpu, g.temp); if g.limit == Some("heat") && p.kind.uses_gpu() { slowed += 1; } }
                if s.hot == Some(true) { slowed += 1; }
                first_events = first_events.or(s.throttle_events); last_events = s.throttle_events.or(last_events);
                if let Some(m) = s.mhz.filter(|_| ran > 2) { clocks.push(m); }
                let errors: Vec<u64> = sh.errors.iter().map(|e| e.load(Relaxed)).collect();
                let bad = errors.iter().sum::<u64>() + gpu_seen.errors;
                if s.temp_source == "processor" && s.temp.is_some_and(|t| t >= p.max_temp) && ran > 1 { why = format!("Stopped: the processor reached your limit of {} °C.", p.max_temp); }
                if p.stop_on_error && bad > 0 && why.is_empty() { why = "Stopped at the first error.".into(); }
                let detail = match p.kind {
                    Kind::Cores => format!("Core thread {} of {threads}", sh.turn.load(Relaxed) + 1),
                    Kind::Memory => format!("{size:.1} GB under test, {:.0} GB checked", b as f64 / 1e9),
                    Kind::Vram => format!("{:.1} GB under test", gpu_seen.mb / 1024.0),
                    _ if rest => "Rest phase".into(), _ => String::new(),
                };
                let first = mean(&speeds[..speeds.len().min(5)]);
                let pct = (first > 0.0 && speeds.len() > 2).then(|| 100.0 * mean(&speeds[speeds.len().saturating_sub(3)..]) / first);
                put(&|x| { x.seconds = elapsed; x.speed = pct.filter(|_| p.kind != Kind::Cores); x.gflops = gflops.or((gpu_seen.gflops > 0.0 && p.kind == Kind::Gpu).then_some(gpu_seen.gflops)); if !matches!(p.kind, Kind::Gpu | Kind::Vram) { x.errors = errors.clone(); } x.gpu_errors = gpu_seen.errors; x.fps = (gpu_seen.fps > 0.0).then_some(gpu_seen.fps); x.renderer = gpu_seen.renderer.clone(); x.detail = detail.clone(); x.active = (p.kind == Kind::Cores).then(|| sh.turn.load(Relaxed) as usize); });
            }
            sh.stop.store(true, Relaxed);
        });
        drop(gpu);
        let errors: Vec<u64> = sh.errors.iter().map(|e| e.load(Relaxed)).collect();
        let total = errors.iter().sum::<u64>() + gpu_seen.errors;
        let k = (speeds.len() / 4).clamp(1, 20);
        let (a, z) = (mean(&speeds[1.min(speeds.len())..(1 + k).min(speeds.len())]), mean(&speeds[speeds.len().saturating_sub(k)..]));
        let held = (a > 0.0 && speeds.len() >= 10 && p.kind != Kind::Cores).then(|| (100.0 * z / a).round());
        let events = first_events.zip(last_events).map_or(0, |(a, b)| b.saturating_sub(a));
        let stopped = self.stop.load(Relaxed);
        let could_not_start = elapsed == 0.0 && !stopped;
        let slow = slowed > 2 || events > 0;
        if why.is_empty() && p.kind.uses_gpu() && software(&gpu_seen.renderer) { why = "This did not test a graphics card: no graphics driver is active, so the processor drew the pictures. Install the driver first.".into(); }
        let (state, text) = verdict(p.kind, total, held, slow, stopped, could_not_start, &why, elapsed);
        let r = json!({"kind": p.kind.id(), "seconds": elapsed.round(), "asked": p.seconds, "threads": if matches!(p.kind, Kind::Gpu | Kind::Vram) { 0 } else { threads }, "errors": total, "perThread": errors, "held": held, "cpuHottest": hot_cpu.map(f64::round), "gpuHottest": hot_gpu.map(f64::round), "watts": watts.map(f64::round), "heatSlowdown": slow, "clock": (!clocks.is_empty()).then(|| mean(&clocks).round()), "stopped": stopped, "gigabytes": if p.kind == Kind::Memory { json!((bytes.load(Relaxed) as f64 / 1e9).round()) } else { Value::Null }, "renderer": gpu_seen.renderer, "state": state, "text": text});
        let out = r.clone();
        put(&|s| { s.running = false; s.active = None; s.result = Some(out.clone()); });
        r
    }
}
fn verdict(k: Kind, errors: u64, held: Option<f64>, slow: bool, stopped: bool, no_start: bool, why: &str, seconds: f64) -> (&'static str, String) {
    if no_start { return ("unknown", if why.is_empty() { "The test could not start.".into() } else { why.into() }); }
    if errors > 0 {
        let advice = match k { Kind::Memory => "Turn off XMP or EXPO in the BIOS and test again. If errors stay, test one stick at a time and replace the bad one.", Kind::Gpu | Kind::Vram => "Remove any graphics overclock, clean the card and update its driver, then test again. If errors stay, the card is failing.", Kind::Power => "Test the processor and the graphics card separately. If both pass alone, the power supply is too weak.", _ => "Turn off overclocking, undervolting and XMP/EXPO in the BIOS, check the cooler, then test again." };
        return ("bad", format!("{errors} wrong result{}. {why}{}{advice}", if errors == 1 { "" } else { "s" }, if why.is_empty() { "" } else { " " }));
    }
    if why.starts_with("Stopped: the processor") { return ("warn", format!("{why} Clean the cooler, check its fan and renew the thermal paste.")); }
    if !why.is_empty() { return ("unknown", why.into()); }
    if slow || held.is_some_and(|h| h < 85.0) { return ("warn", format!("No wrong results, but the PC slowed down{}. {}", held.filter(|h| *h < 97.0).map_or(String::new(), |h| format!(" to {h}% of its starting speed")), if slow { "It got too hot. Clean the cooler, check the fans and the airflow." } else { "The usual reasons are heat or a power limit." })); }
    if stopped && seconds < 30.0 { return ("unknown", "Stopped too early to judge.".into()); }
    ("ok", format!("Passed: no wrong results{}.", held.map_or(String::new(), |h| format!(", and speed stayed at {h}%"))))
}
/// Names of renderers that run on the processor
pub fn software(renderer: &str) -> bool { ["llvmpipe", "softpipe", "swrast", "SwiftShader", "GDI Generic", "Basic Render"].iter().any(|n| renderer.contains(n)) }
fn mean(v: &[f64]) -> f64 { if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 } }
pub fn available_bytes() -> u64 {
    #[cfg(unix)] { crate::hw::linux::read("/proc/meminfo").lines().find_map(|l| l.strip_prefix("MemAvailable:")?.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(1 << 20) << 10 }
    #[cfg(windows)] { crate::hw::win::free_memory() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn work_repeats_and_errors_are_found() {
        for t in [0, 7] { let b = Burner::new(t); let a = b.unit(); assert_eq!(a, b.unit()); assert!(a.1 > 1e5); }
        let (stop, n) = (AtomicBool::new(false), AtomicU64::new(0));
        let mut m = vec![0u64; 300_000];
        for p in 0..6 { assert_eq!(memory_pass(&mut m, p, &stop, &n), 0); }
        assert_eq!(n.load(Relaxed), 6 * 2 * 300_000 * 16);
        assert_eq!(verdict(Kind::Memory, 2, None, false, false, false, "", 60.0).0, "bad");
        assert_eq!(verdict(Kind::Cpu, 0, Some(70.0), false, false, false, "", 60.0).0, "warn");
        assert_eq!(verdict(Kind::Cpu, 0, Some(99.0), true, false, false, "", 60.0).0, "warn");
        assert_eq!(verdict(Kind::Cpu, 0, Some(99.0), false, false, false, "", 60.0).0, "ok");
        assert_eq!(verdict(Kind::Gpu, 0, None, false, false, true, "No driver", 0.0), ("unknown", "No driver".into()));
    }
    #[test]
    fn processor_and_memory_tests_run() {
        let (t, m) = (Tester::default(), Monitor::start(|| {}));
        for k in [Kind::Cpu, Kind::Heat, Kind::Cores] { let r = t.run(&Plan::new(k, 3), &m); assert_eq!((r["errors"].as_u64(), r["seconds"].as_f64()), (Some(0), Some(3.0)), "{r}"); }
        let r = t.run(&Plan { memory_pct: 5.0, ..Plan::new(Kind::Memory, 3) }, &m);
        assert!(r["errors"] == 0 && r["gigabytes"].as_f64().unwrap() > 0.0, "{r}");
        let r = t.run(&Plan { max_temp: -1.0, ..Plan::new(Kind::Cpu, 3) }, &m); // no processor sensor here: the limit must not fire on a guess
        assert!(r["state"] == "ok" || r["text"].as_str().unwrap().contains("limit"), "{r}");
    }
}
