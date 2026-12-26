//! Live values. `Monitor` takes one sample a second on its own thread and keeps the last 15 minutes.
use super::{cpuid, deep, nvml, os};
use std::{collections::VecDeque, sync::{Arc, LazyLock, Mutex, MutexGuard}, time::{Duration, Instant}};

#[derive(Clone, Debug, Default)]
pub struct Core { pub load: Option<f64>, pub mhz: Option<f64>, pub temp: Option<f64> }
#[derive(Clone, Debug, Default)]
pub struct GpuNow { pub bus: String, pub name: String, pub temp: Option<f64>, pub hot: Option<f64>, pub load: Option<f64>, pub core_mhz: Option<f64>, pub mem_mhz: Option<f64>, pub used_mb: Option<f64>, pub total_mb: Option<f64>, pub watts: Option<f64>, pub fan: Option<String>, pub limit: Option<&'static str> }
#[derive(Clone, Debug, Default)]
pub struct Extra { pub group: String, pub label: String, pub value: f64, pub unit: &'static str }
/// What the operating system can tell; the parts are filled in by `linux` or `win`
#[derive(Clone, Debug, Default)]
pub struct Basic { pub cores: Vec<Core>, pub load: Option<f64>, pub temp: Option<f64>, pub temp_source: &'static str, pub temp_limit: Option<f64>, pub throttle_events: Option<u64>, pub ram_used: Option<f64>, pub gpus: Vec<GpuNow>, pub drives: Vec<(String, f64)>, pub busy: Vec<(String, f64)>, pub extra: Vec<Extra> }
#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub at: f64, pub temp: Option<f64>, pub temp_source: &'static str, pub temp_limit: f64, pub cores: Vec<Core>, pub load: f64, pub mhz: Option<f64>, pub multiplier: Option<f64>, pub volts: Option<f64>, pub watts: Option<f64>,
    /// the processor is slowing itself down because of heat right now
    pub hot: Option<bool>, pub power_limited: Option<bool>, pub throttle_events: Option<u64>,
    pub ram_used: Option<f64>, pub gpus: Vec<GpuNow>, pub drives: Vec<(String, f64)>, pub busy: Vec<(String, f64)>, pub extra: Vec<Extra>,
}
impl Sample {
    /// The graphics chip that works hardest, or the one with the most sensors
    pub fn gpu(&self) -> Option<&GpuNow> { self.gpus.iter().max_by(|a, b| { let k = |g: &GpuNow| (u8::from(g.temp.is_some()), g.total_mb.unwrap_or(0.0) as u64); k(a).cmp(&k(b)) }) }
}

#[derive(Default)]
struct Registers { temp: Option<f64>, limit: Option<f64>, volts: Option<f64>, energy: Option<(u64, f64)>, hot: Option<bool>, power: Option<bool>, cores: Vec<Option<f64>> }
static CPU: LazyLock<cpuid::Cpu> = LazyLock::new(cpuid::detect);
pub fn cpu() -> &'static cpuid::Cpu { &CPU }
/// Processor registers, when direct access is on
fn registers() -> Registers {
    let (d, c) = (deep::get(), cpu());
    if !d.ready() { return Registers::default(); }
    // Reading a register moves the thread to one core, so it runs on a thread of its own
    std::thread::spawn(move || {
        let all = cpuid::allowed();
        let n = all.first().copied().unwrap_or(0);
        let unit = |r: u32| d.msr(n, r).map(|u| 1.0 / (1u64 << (u >> 8 & 0x1F)) as f64);
        if c.vendor == "GenuineIntel" {
            let max = d.msr(n, 0x1A2).map(|v| (v >> 16 & 0xFF) as f64).filter(|t| (60.0..=125.0).contains(t));
            let below = |v: u64| (v >> 31 & 1 == 1).then(|| max.unwrap_or(100.0) - (v >> 16 & 0x7F) as f64);
            let pack = d.msr(n, 0x1B1);
            Registers {
                temp: pack.and_then(below).or_else(|| d.msr(n, 0x19C).and_then(below)), limit: max, volts: d.msr(n, 0x198).map(|v| (v >> 32 & 0xFFFF) as f64 / 8192.0),
                energy: unit(0x606).zip(d.msr(n, 0x611)).map(|(u, e)| (e & 0xFFFF_FFFF, u)), hot: pack.map(|v| v & 1 == 1), power: pack.map(|v| v >> 10 & 1 == 1), cores: all.iter().map(|i| d.msr(*i, 0x19C).and_then(below)).collect(),
            }
        } else {
            Registers {
                temp: d.smn(0x59800).map(|v| f64::from(v >> 21) * 0.125 - if v >> 19 & 1 == 1 { 49.0 } else { 0.0 }), volts: d.msr(n, 0xC001_0293).filter(|_| matches!(c.family, 0x17 | 0x19)).map(|v| 1.55 - 0.00625 * (v >> 14 & 0xFF) as f64),
                energy: unit(0xC001_0299).zip(d.msr(n, 0xC001_029B)).map(|(u, e)| (e & 0xFFFF_FFFF, u)), ..Default::default()
            }
        }
    }).join().unwrap_or_default()
}
#[derive(Default)]
struct Reader { energy: Option<(Instant, u64)>, os: os::Reader }
impl Reader {
    fn sample(&mut self, start: Instant) -> Sample {
        let r = registers();
        let mut b = self.os.sample();
        let near = |t: &f64| (1.0..130.0).contains(t);
        let watts = self.energy.zip(r.energy).map(|(old, (e, unit))| (e.wrapping_sub(old.1) & 0xFFFF_FFFF) as f64 * unit / old.0.elapsed().as_secs_f64().max(0.05)).filter(|w| *w > 0.0 && *w < 1500.0);
        self.energy = r.energy.map(|e| (Instant::now(), e.0));
        for (c, t) in b.cores.iter_mut().zip(&r.cores) { if let Some(t) = t.filter(near) { c.temp = Some(t); } }
        if let Some(n) = nvml::get() {
            for c in n.cards() { let g = n.now(&c); match b.gpus.iter_mut().find(|x| x.bus.ends_with(&c.bus)) { Some(old) => { let (bus, name) = (old.bus.clone(), old.name.clone()); *old = GpuNow { bus, name, ..g }; } None => b.gpus.push(g) } }
        }
        #[cfg(debug_assertions)] demo(&mut b, start.elapsed().as_secs_f64());
        let direct = r.temp.filter(near);
        let mhz = b.cores.iter().filter_map(|c| c.mhz).fold(None, |a: Option<f64>, m| Some(a.map_or(m, |a| a.max(m)))).or_else(|| Some(cpuid::measured_mhz(8)));
        Sample {
            at: start.elapsed().as_secs_f64(), temp: direct.or(b.temp.filter(near)), temp_source: if direct.is_some() { "processor" } else { b.temp_source }, temp_limit: r.limit.or(b.temp_limit).unwrap_or(if cpu().vendor == "AuthenticAMD" { 95.0 } else { 100.0 }),
            load: b.load.unwrap_or(0.0), multiplier: mhz.map(|m| m / cpu().bus_mhz.unwrap_or(100.0)), mhz, volts: r.volts.filter(|v| (0.2..2.0).contains(v)), watts, hot: r.hot, power_limited: r.power, throttle_events: b.throttle_events, cores: b.cores, ram_used: b.ram_used, gpus: b.gpus, drives: b.drives, busy: b.busy, extra: b.extra,
        }
    }
}
/// Made-up values for looking at the window on a PC without sensors; not part of the finished program
#[cfg(debug_assertions)]
fn demo(b: &mut Basic, t: f64) {
    if std::env::var_os("DEMO").is_none() { return; }
    let (l, w) = (b.load.unwrap_or(0.0), (t / 7.0).sin() * 3.0);
    (b.temp, b.temp_source, b.temp_limit, b.throttle_events) = (Some(42.0 + l * 0.42 + w), "processor", Some(100.0), Some(3));
    b.cores = (0..12).map(|i| Core { load: Some((l + f64::from(i) * 3.0).min(100.0)), mhz: Some(4100.0 + 20.0 * f64::from(i)), temp: Some(40.0 + l * 0.42 + f64::from(i % 5)) }).collect();
    b.gpus = vec![GpuNow { bus: "0000:01:00.0".into(), name: "NVIDIA GeForce RTX 3060 Ti".into(), temp: Some(55.0 + w * 2.0), hot: Some(66.0), load: Some(30.0 + w * 5.0), core_mhz: Some(1750.0), mem_mhz: Some(1750.0), used_mb: Some(2100.0), total_mb: Some(8192.0), watts: Some(96.0), fan: Some("38%".into()), limit: None }];
    b.drives = vec![("Samsung SSD 980".into(), 44.0)];
}
/// One reading, for the command line
pub fn once() -> Sample { let (mut r, t) = (Reader::default(), Instant::now()); r.sample(t); std::thread::sleep(Duration::from_millis(800)); r.sample(t) }

const KEEP: usize = 900;
#[derive(Clone)]
pub struct Monitor { data: Arc<Mutex<VecDeque<Sample>>> }
impl Monitor {
    /// `wake` is called after every sample, to repaint the window
    pub fn start(wake: impl Fn() + Send + 'static) -> Monitor {
        let me = Monitor { data: Default::default() };
        let m = me.clone();
        std::thread::spawn(move || {
            let (mut r, start) = (Reader::default(), Instant::now());
            r.sample(start);
            loop {
                let t = Instant::now();
                std::thread::sleep(Duration::from_millis(400));
                let s = r.sample(start);
                { let mut d = m.lock(); d.push_back(s); while d.len() > KEEP { d.pop_front(); } }
                wake();
                std::thread::sleep(Duration::from_secs(1).saturating_sub(t.elapsed()));
            }
        });
        me
    }
    pub fn lock(&self) -> MutexGuard<'_, VecDeque<Sample>> { self.data.lock().unwrap_or_else(|e| e.into_inner()) }
    pub fn last(&self) -> Option<Sample> { self.lock().back().cloned() }
}
