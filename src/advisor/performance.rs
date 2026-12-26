use serde_json::{Value, json};

/// 100 = a current mid-range PC: Ryzen 5 7600 (CPU Mark 26962), RTX 5060 (G3D Mark 20570), 32 GB, NVMe SSD.
const REF: [f64; 2] = [26962.0, 20570.0];
pub const KINDS: [&str; 4] = ["cpu", "gpu", "ram", "disk"];
/// Below this gain an upgrade is not worth suggesting
pub const MIN_GAIN: f64 = 0.08;
/// weight = share of waiting time a part causes (cpu, gpu, ram, disk); exp = how much of the raw score this use exploits; cap = beyond this it is not felt
pub struct Profile { pub id: &'static str, pub label: &'static str, pub ram_gb: f64, pub suggest_gpu: bool, weight: [f64; 4], exp: [f64; 2], cap: [f64; 2] }
pub const PROFILES: [Profile; 3] = [
    Profile { id: "office", label: "Office & web", ram_gb: 16.0, suggest_gpu: false, weight: [0.35, 0.05, 0.25, 0.35], exp: [0.5, 0.3], cap: [1.0, 1.0] },
    Profile { id: "dev", label: "Development", ram_gb: 32.0, suggest_gpu: false, weight: [0.50, 0.05, 0.25, 0.20], exp: [0.8, 0.3], cap: [2.5, 1.0] },
    Profile { id: "gaming", label: "Gaming", ram_gb: 32.0, suggest_gpu: true, weight: [0.25, 0.60, 0.10, 0.05], exp: [0.6, 1.0], cap: [1.0, 2.0] }];
pub fn disk_factor(d: &str) -> Option<f64> { match d { "hdd" => Some(0.15), "sata" => Some(0.8), "nvme" => Some(1.0), _ => None } }

#[derive(Clone, Debug, Default)]
pub struct State { pub cpu: Option<f64>, pub gpu: Option<f64>, pub ram_gb: f64, pub sticks: usize, pub disk: Option<String> }
#[derive(Clone, Debug, Default)]
pub struct Patch { pub cpu: Option<f64>, pub gpu: Option<f64>, pub ram: Option<(f64, usize)>, pub disk: Option<String> }
impl State {
    pub fn with(&self, p: &Patch) -> State { State { cpu: p.cpu.or(self.cpu), gpu: p.gpu.or(self.gpu), ram_gb: p.ram.map_or(self.ram_gb, |r| r.0), sticks: p.ram.map_or(self.sticks, |r| r.1), disk: p.disk.clone().or(self.disk.clone()) } }
}
pub fn ram_factor(gb: f64, sticks: usize) -> f64 {
    const T: [(f64, f64); 5] = [(2.0, 0.1), (4.0, 0.2), (8.0, 0.5), (16.0, 0.85), (32.0, 1.0)];
    let v = if gb >= 32.0 { 1.0 } else if gb <= 2.0 { 0.1 } else { let w = T.windows(2).find(|w| gb <= w[1].0).unwrap(); w[0].1 + (w[1].1 - w[0].1) * (gb - w[0].0) / (w[1].0 - w[0].0) };
    if sticks == 1 { v * 0.92 } else { v } // one stick = half the memory bandwidth
}
fn factors(s: &State, p: &Profile) -> [Option<f64>; 4] {
    let chip = |v: Option<f64>, i: usize| v.filter(|v| *v > 0.0).map(|v| (v / REF[i]).powf(p.exp[i]).min(p.cap[i]));
    [chip(s.cpu, 0), chip(s.gpu, 1), (s.ram_gb > 0.0).then(|| ram_factor(s.ram_gb, s.sticks)), s.disk.as_deref().and_then(disk_factor)]
}
fn time(f: &[Option<f64>; 4], p: &Profile) -> f64 { f.iter().zip(p.weight).filter_map(|(v, w)| v.map(|v| w / v)).sum() }
/// Weighted harmonic mean: the slowest part holds the result down, as it does in use. Unknown parts are left out.
pub fn value(s: &State, p: &Profile) -> f64 {
    let f = factors(s, p);
    let t = time(&f, p);
    if t > 0.0 { 100.0 * f.iter().zip(p.weight).filter(|x| x.0.is_some()).map(|x| x.1).sum::<f64>() / t } else { 0.0 }
}
pub fn level(v: f64) -> &'static str { match v { v if v >= 95.0 => "High-end", v if v >= 70.0 => "Strong", v if v >= 45.0 => "Good", v if v >= 25.0 => "Basic", _ => "Slow" } }
/// Share of waiting time each known part causes
pub fn shares(s: &State, p: &Profile) -> [Option<f64>; 4] { let f = factors(s, p); let t = time(&f, p); std::array::from_fn(|i| f[i].map(|v| p.weight[i] / v / t)) }
pub fn performance(s: &State, p: &Profile) -> Value {
    let (f, sh, v) = (factors(s, p), shares(s, p), value(s, p));
    let parts: serde_json::Map<String, Value> = (0..4).map(|i| (KINDS[i].into(), f[i].map_or(Value::Null, |x| json!({"score": (x * 100.0 + 0.5) as i64, "share": sh[i]})))).collect();
    json!({"value": v, "level": level(v), "parts": parts})
}
