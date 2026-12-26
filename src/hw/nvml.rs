//! NVIDIA's own management library, installed with the graphics driver on Windows and Linux.
use libloading::Library;
use std::{ffi::{c_char, c_int, c_uint, c_void}, sync::OnceLock};
type Dev = *mut c_void;
pub struct Nvml { lib: Library, pub driver: String }
static NVML: OnceLock<Option<Nvml>> = OnceLock::new();
#[repr(C)] struct Pci { legacy: [c_char; 16], domain: c_uint, bus: c_uint, device: c_uint, id: c_uint, sub: c_uint, text: [c_char; 32] }
pub struct Card { dev: Dev, pub bus: String }
fn text(b: &[u8]) -> String { String::from_utf8_lossy(b).split('\0').next().unwrap_or("").to_string() }

pub fn get() -> Option<&'static Nvml> {
    NVML.get_or_init(|| unsafe {
        #[cfg(unix)] let lib = Library::new("libnvidia-ml.so.1").ok()?;
        #[cfg(windows)] let lib: Library = libloading::os::windows::Library::load_with_flags("nvml.dll", libloading::os::windows::LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?.into();
        if lib.get::<unsafe extern "C" fn() -> c_int>(b"nvmlInit_v2\0").ok()?() != 0 { return None; }
        let mut b = [0u8; 80];
        if let Ok(f) = lib.get::<unsafe extern "C" fn(*mut u8, c_uint) -> c_int>(b"nvmlSystemGetDriverVersion\0") { f(b.as_mut_ptr(), 80); }
        Some(Nvml { lib, driver: text(&b) })
    }).as_ref()
}
impl Nvml {
    pub fn cards(&self) -> Vec<Card> {
        unsafe {
            let (Ok(count), Ok(at), Ok(pci)) = (self.lib.get::<unsafe extern "C" fn(*mut c_uint) -> c_int>(b"nvmlDeviceGetCount_v2\0"), self.lib.get::<unsafe extern "C" fn(c_uint, *mut Dev) -> c_int>(b"nvmlDeviceGetHandleByIndex_v2\0"), self.lib.get::<unsafe extern "C" fn(Dev, *mut Pci) -> c_int>(b"nvmlDeviceGetPciInfo_v3\0")) else { return vec![] };
            let mut n = 0;
            if count(&mut n) != 0 { return vec![]; }
            (0..n.min(16)).filter_map(|i| { let (mut dev, mut p): (Dev, Pci) = (std::ptr::null_mut(), std::mem::zeroed()); (at(i, &mut dev) == 0 && pci(dev, &mut p) == 0).then(|| Card { dev, bus: format!("{:02x}:{:02x}.0", p.bus, p.device) }) }).collect()
        }
    }
    fn n(&self, c: &Card, name: &[u8]) -> Option<u32> { unsafe { let f = self.lib.get::<unsafe extern "C" fn(Dev, *mut c_uint) -> c_int>(name).ok()?; let mut v = 0; (f(c.dev, &mut v) == 0).then_some(v) } }
    fn kind(&self, c: &Card, name: &[u8], k: c_uint) -> Option<u32> { unsafe { let f = self.lib.get::<unsafe extern "C" fn(Dev, c_uint, *mut c_uint) -> c_int>(name).ok()?; let mut v = 0; (f(c.dev, k, &mut v) == 0).then_some(v) } }
    fn memory(&self, c: &Card) -> Option<(u64, u64)> { unsafe { let f = self.lib.get::<unsafe extern "C" fn(Dev, *mut [u64; 3]) -> c_int>(b"nvmlDeviceGetMemoryInfo\0").ok()?; let mut v = [0u64; 3]; (f(c.dev, &mut v) == 0).then_some((v[0], v[2])) } }
    /// Facts that do not change: (label, value)
    pub fn facts(&self, c: &Card) -> Vec<(String, String)> {
        let mut o = vec![];
        let mut add = |l: &str, v: Option<String>| if let Some(v) = v { o.push((l.to_string(), v)); };
        add("Shader cores", self.n(c, b"nvmlDeviceGetNumGpuCores\0").map(|v| v.to_string()));
        add("Memory bus", self.n(c, b"nvmlDeviceGetMemoryBusWidth\0").map(|v| format!("{v} bit")));
        add("Memory size", self.memory(c).map(|m| format!("{:.0} MB", m.0 as f64 / 1048576.0)));
        add("Highest core clock", self.kind(c, b"nvmlDeviceGetMaxClockInfo\0", 0).map(|v| format!("{v} MHz")));
        add("Highest memory clock", self.kind(c, b"nvmlDeviceGetMaxClockInfo\0", 2).map(|v| format!("{v} MHz")));
        add("Power limit", self.n(c, b"nvmlDeviceGetPowerManagementLimit\0").map(|v| format!("{} W", v / 1000)));
        let mut b = [0u8; 32];
        unsafe { if let Ok(f) = self.lib.get::<unsafe extern "C" fn(Dev, *mut u8, c_uint) -> c_int>(b"nvmlDeviceGetVbiosVersion\0") && f(c.dev, b.as_mut_ptr(), 32) == 0 { add("VBIOS", Some(text(&b))); } }
        add("Driver", (!self.driver.is_empty()).then(|| self.driver.clone()));
        o
    }
    pub fn now(&self, c: &Card) -> super::sensors::GpuNow {
        let mhz = |k| self.kind(c, b"nvmlDeviceGetClockInfo\0", k).map(f64::from);
        let load = unsafe { self.lib.get::<unsafe extern "C" fn(Dev, *mut [c_uint; 2]) -> c_int>(b"nvmlDeviceGetUtilizationRates\0").ok().and_then(|f| { let mut u = [0; 2]; (f(c.dev, &mut u) == 0).then_some(f64::from(u[0])) }) };
        let why = unsafe { self.lib.get::<unsafe extern "C" fn(Dev, *mut u64) -> c_int>(b"nvmlDeviceGetCurrentClocksThrottleReasons\0").ok().and_then(|f| { let mut u = 0; (f(c.dev, &mut u) == 0).then_some(u) }) }.unwrap_or(0);
        let mem = self.memory(c).map(|m| (m.0 as f64 / 1048576.0, m.1 as f64 / 1048576.0));
        super::sensors::GpuNow {
            bus: c.bus.clone(), name: "NVIDIA graphics".into(), temp: self.kind(c, b"nvmlDeviceGetTemperature\0", 0).map(f64::from), hot: None, load, core_mhz: mhz(0), mem_mhz: mhz(2), total_mb: mem.map(|m| m.0), used_mb: mem.map(|m| m.1), watts: self.n(c, b"nvmlDeviceGetPowerUsage\0").map(|v| f64::from(v) / 1000.0), fan: self.n(c, b"nvmlDeviceGetFanSpeed\0").map(|v| format!("{v}%")),
            limit: if why & 0x60 != 0 { Some("heat") } else if why & 0x88 != 0 { Some("power supply or hardware limit") } else if why & 4 != 0 { Some("power limit") } else { None },
        }
    }
    /// (memory rows repaired after errors, repair failed), on cards that report it
    pub fn repaired(&self, c: &Card) -> Option<(u32, bool)> { unsafe { let f = self.lib.get::<unsafe extern "C" fn(Dev, *mut c_uint, *mut c_uint, *mut c_uint, *mut c_uint) -> c_int>(b"nvmlDeviceGetRemappedRows\0").ok()?; let (mut a, mut b, mut p, mut x) = (0, 0, 0, 0); (f(c.dev, &mut a, &mut b, &mut p, &mut x) == 0).then_some((a + b, x != 0)) } }
}
