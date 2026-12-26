//! Direct access to processor registers, the memory controller and the memory chips.
//! Linux: /dev/cpu/*/msr and /dev/mem, opened as root at start and then used read-only.
//! Windows: the signed PawnIO driver with its official modules. This program never writes a register.
use super::cpuid::Cpu;
use std::sync::OnceLock;

/// Live settings of the memory controller
#[derive(Clone, Debug, PartialEq)]
pub struct Timing { pub mts: Option<u32>, pub cl: u32, pub rcd: u32, pub rp: u32, pub ras: u32, pub channels: usize }

#[cfg(windows)] pub use imp::modules_present;
pub struct Deep { inner: imp::Access, pub status: String }
static DEEP: OnceLock<Deep> = OnceLock::new();
pub fn get() -> &'static Deep { DEEP.get_or_init(|| { let (inner, status) = imp::open(); Deep { inner, status } }) }

impl Deep {
    /// True when at least one direct source answers
    pub fn ready(&self) -> bool { self.inner.ready() }
    pub fn msr(&self, cpu: usize, reg: u32) -> Option<u64> { self.inner.msr(cpu, reg) }
    pub fn smn(&self, address: u32) -> Option<u32> { self.inner.smn(address) }
    /// Raw contents of each memory chip: (address, bytes)
    pub fn spd(&self) -> Vec<(u8, Vec<u8>)> { self.inner.spd() }
    pub fn timing(&self, c: &Cpu) -> Option<Timing> {
        let t = if c.vendor == "GenuineIntel" { intel(c.model, &|o| self.inner.mchbar(o)) } else { zen(c.family, c.model, &|a| self.inner.smn(a)) }?;
        let sane = (4..=90).contains(&t.cl) && (4..=120).contains(&t.rcd) && (4..=120).contains(&t.rp) && (8..=300).contains(&t.ras) && t.mts.is_none_or(|m| (700..=13000).contains(&m));
        sane.then_some(t)
    }
}

type Read<'a> = &'a dyn Fn(u32) -> Option<u32>;
/// Register positions per memory controller generation (reference: memtest86+ and coreboot documentation)
fn intel(model: u32, r: Read) -> Option<Timing> {
    let used = |a: u32, b: u32, m: u32| { let f = |v: Option<u32>| v.is_some_and(|v| v != u32::MAX && v & m != 0); (f(r(a)), f(r(b))) };
    let count = |c: (bool, bool)| usize::from(c.0) + usize::from(c.1);
    let mts = |ratio: f64| Some(ratio.round() as u32).filter(|x| *x > 0);
    match model {
        0x2A | 0x3A | 0x3C | 0x45 | 0x46 | 0x3D | 0x47 => {
            let old = matches!(model, 0x2A | 0x3A);
            let ch = used(0x5004, 0x5008, 0xFFFF);
            let o = if ch.0 { 0 } else { 0x400 };
            let cfg = r(0x5E04)?;
            let rate = mts(f64::from(cfg & 0x1F) * if cfg >> 8 & 1 == 1 { 200.0 } else { 800.0 / 3.0 });
            let t = r(0x4000 + o)?;
            Some(if old { Timing { mts: rate, cl: t >> 8 & 0xF, rcd: t & 0xF, rp: t >> 4 & 0xF, ras: t >> 16 & 0xFF, channels: count(ch) } }
                else { Timing { mts: rate, cl: r(0x4014 + o)? & 0x1F, rcd: t & 0x1F, rp: t >> 5 & 0x1F, ras: t >> 10 & 0x3F, channels: count(ch) } })
        }
        0x4E | 0x5E | 0x8E | 0x9E | 0xA5 | 0xA6 | 0x7D | 0x7E | 0xA7 => {
            let ch = used(0x500C, 0x5010, 0x003F_003F);
            let o = if ch.0 { 0 } else { 0x400 };
            let t = r(0x4000 + o)?;
            let newer = matches!(model, 0x7D | 0x7E | 0xA7);
            let rate = if newer {
                let (b, q) = (f64::from(r(0x5F60)?) / 1000.0, r(0x5E04)?);
                mts(f64::from(q & 0xFF) * b * if q & 0x10000 != 0 { 2.0 } else { 1.0 } * if q & 0xF00 == 0 { 4.0 / 3.0 } else { 1.0 })
            } else { let q = r(0x5918)?; mts(f64::from(q & 0x7F) * if q & 0x80 != 0 { 100.0 } else { 400.0 / 3.0 }) };
            Some(Timing { mts: rate, cl: r(0x4070 + o)? >> 16 & 0x1F, rcd: t & 0x3F, rp: t & 0x3F, ras: t >> if newer { 9 } else { 8 } & 0x7F, channels: count(ch) })
        }
        0x97 | 0x9A | 0xB7 | 0xBA | 0xBF | 0xBE => {
            let ch = used(0xD80C, 0x1D80C, 0x007F_007F);
            let o = if ch.0 { 0 } else { 0x10000 };
            let (b, q, g) = (f64::from(r(0x5F60)?) / 1000.0, r(0x5918)? >> 2 & 0xFF, r(0x5E04)?);
            let hi = r(0xE004 + o)?;
            Some(Timing { mts: mts(f64::from(q) * b * f64::from(1u32 << (g >> 12 & 3)) * if g & 0xF00 == 0 { 4.0 / 3.0 } else { 1.0 }), cl: r(0xE070 + o)? >> 16 & 0x7F, rp: r(0xE000 + o)? & 0xFF, ras: hi >> 10 & 0x1FF, rcd: hi >> 19 & 0xFF, channels: count(ch) })
        }
        0xAA | 0xAC | 0xB5 | 0xC5 | 0xC6 | 0xBD | 0xCC => {
            let there = |v: Option<u32>| v.is_some_and(|v| v != u32::MAX);
            let ch = (there(r(0xD80C)), there(r(0x1D80C)));
            let mut o = if ch.0 { 0 } else { 0x10000 };
            if r(0xD80C + o)? & 0x007F_007F == 0 && r(0xD810 + o)? & 0x007F_007F != 0 { o += 0x800; }
            let p = r(0x13D98)?;
            let base = match p >> 20 & 0xF { 2 => 100.0, 0xA => 400.0 / 3.0, 0xB => 200.0 / 3.0, 0xC => 100.0 / 3.0, _ => 200.0 };
            Some(Timing { mts: mts(base * f64::from(p >> 12 & 0xFF) * f64::from((p >> 24 & 1) + 1) * 2.0), cl: r(0xE070 + o)? >> 16 & 0x7F, rcd: r(0xE138 + o)? >> 22 & 0xFF, rp: r(0xE000 + o)? & 0xFF, ras: r(0xE004 + o)? >> 13 & 0x1FF, channels: count(ch) })
        }
        _ => None,
    }
}
fn zen(family: u32, model: u32, r: Read) -> Option<Timing> {
    if !(0x17..=0x1A).contains(&family) { return None; }
    let on = |base: u32| (0..4).any(|i| r(base + 4 * i).is_some_and(|v| v != u32::MAX && v & 1 == 1));
    let ch = (on(0x50000), on(0x150000));
    let o = if ch.0 { 0 } else { 0x100000 };
    let (cfg, kind) = (r(0x50200 + o)?, r(0x50100 + o)? & 7);
    let new = family == 0x1A || (family == 0x19 && model >= 0x40 && model != 0x50);
    let mts = if new { if kind == 6 { (cfg & 0xFFFF) << ((cfg >> 26 & 3) + 1) } else { (cfg & 0xFFFF) * if cfg >> 18 & 1 == 1 { 2 } else { 1 } } } else { (f64::from(cfg & 0x7F) * 200.0 / 3.0).round() as u32 };
    let (a, b) = (r(0x50204 + o)?, r(0x50208 + o)?);
    Some(Timing { mts: Some(mts), cl: a & 0x3F, ras: a >> 8 & 0x7F, rcd: a >> 16 & 0x3F, rp: b >> 16 & 0x3F, channels: usize::from(ch.0) + usize::from(ch.1) })
}

#[cfg(unix)]
mod imp {
    use std::{collections::BTreeMap, fs::File, os::unix::fs::FileExt, path::Path};
    pub struct Access { msr: BTreeMap<usize, File>, bar: Option<(usize, usize)>, spd: Vec<(u8, Vec<u8>)> }
    unsafe impl Sync for Access {}
    unsafe impl Send for Access {}
    fn root() -> bool { unsafe { libc::geteuid() == 0 } }

    pub fn open() -> (Access, String) {
        if root() { for m in ["msr", "ee1004", "spd5118"] { let _ = std::process::Command::new("modprobe").arg("-q").arg(m).status(); } }
        let msr: BTreeMap<usize, File> = super::super::cpuid::allowed().into_iter().filter_map(|c| Some((c, File::open(format!("/dev/cpu/{c}/msr")).ok()?))).collect();
        let bar = root().then(map).flatten();
        let mut spd = vec![];
        if let Ok(d) = std::fs::read_dir("/sys/bus/i2c/devices") {
            for e in d.flatten() {
                let (name, p) = (e.file_name().into_string().unwrap_or_default(), e.path());
                let Some(a) = name.split('-').nth(1).and_then(|h| u8::from_str_radix(h, 16).ok()).filter(|a| (0x50..=0x57).contains(a)) else { continue };
                let kind = std::fs::read_to_string(p.join("name")).unwrap_or_default();
                if !["ee1004", "spd5118", "spd"].contains(&kind.trim()) { continue; }
                // spd5118 keeps the contents in an nvmem folder
                let nested = std::fs::read_dir(&p).ok().into_iter().flatten().flatten().map(|x| x.path().join("nvmem")).find(|x| x.exists());
                if let Some(b) = [Some(p.join("eeprom")), nested].into_iter().flatten().find_map(|f| std::fs::read(f).ok()).filter(|b| b.len() >= 128) { spd.push((a, b)); }
            }
        }
        spd.sort();
        let status = if !msr.is_empty() { "Direct access is on (processor registers).".into() }
            else if root() { "This kernel does not allow reading processor registers (no msr module, or Secure Boot lockdown).".into() }
            else { "Core voltage and live memory timings need root. Close the app and start it with: sudo -E ./pc-advisor".into() };
        (Access { msr, bar, spd }, status)
    }
    /// Maps the memory controller's registers for reading
    fn map() -> Option<(usize, usize)> {
        let pci = std::fs::read("/sys/bus/pci/devices/0000:00:00.0/config").ok().filter(|b| b.len() >= 0x50 && b[..2] == [0x86, 0x80])?;
        let q = u64::from_le_bytes(pci[0x48..0x50].try_into().ok()?);
        let (base, len) = (q & 0x3FF_FFFE_0000, 0x20000usize);
        if q & 1 == 0 || base == 0 { return None; }
        let f = File::open(Path::new("/dev/mem")).ok()?;
        use std::os::fd::AsRawFd;
        // Older chips only have 32 KB here, so ask for less when the large window is refused
        for (b, l) in [(base, len), (q & 0x3FF_FFFF_8000, 0x8000)] {
            let p = unsafe { libc::mmap(std::ptr::null_mut(), l, libc::PROT_READ, libc::MAP_SHARED, f.as_raw_fd(), b as libc::off_t) };
            if p != libc::MAP_FAILED { return Some((p as usize, l)); }
        }
        None
    }
    impl Access {
        pub fn ready(&self) -> bool { !self.msr.is_empty() || self.bar.is_some() }
        pub fn msr(&self, cpu: usize, reg: u32) -> Option<u64> { let mut b = [0u8; 8]; self.msr.get(&cpu)?.read_exact_at(&mut b, u64::from(reg)).ok()?; Some(u64::from_le_bytes(b)) }
        pub fn mchbar(&self, o: u32) -> Option<u32> { let (p, l) = self.bar?; (o as usize + 4 <= l).then(|| unsafe { std::ptr::read_volatile((p + o as usize) as *const u32) }) }
        pub fn smn(&self, _: u32) -> Option<u32> { None } // needs a write to a shared PCI register, which could disturb the kernel's own driver
        pub fn spd(&self) -> Vec<(u8, Vec<u8>)> { self.spd.clone() }
    }
}

#[cfg(windows)]
mod imp {
    use super::super::win::{program_files, wide};
    use libloading::{Library, os::windows as lw};
    use std::{path::PathBuf, sync::Mutex};
    use windows_sys::Win32::{Foundation::*, System::Threading::*};
    type Handle = *mut core::ffi::c_void;
    type Open = unsafe extern "system" fn(*mut Handle) -> i32;
    type Load = unsafe extern "system" fn(Handle, *const u8, usize) -> i32;
    type Exec = unsafe extern "system" fn(Handle, *const u8, *const u64, usize, *mut u64, usize, *mut usize) -> i32;
    struct Module(Handle);
    unsafe impl Send for Module {}
    pub struct Access { exec: Option<Exec>, _lib: Option<Library>, msr: Option<Mutex<Module>>, bar: Option<Mutex<Module>>, smbus: Option<Mutex<Module>>, amd: bool }

    /// Shared lock names that hardware tools agree on, so two of them never use the same bus at once
    struct Lock(HANDLE);
    impl Lock {
        fn take(name: &str) -> Option<Lock> {
            unsafe {
                let h = CreateMutexW(std::ptr::null(), 0, wide(name).as_ptr());
                if h.is_null() { return None; }
                if matches!(WaitForSingleObject(h, 2000), WAIT_OBJECT_0 | WAIT_ABANDONED) { Some(Lock(h)) } else { CloseHandle(h); None }
            }
        }
    }
    impl Drop for Lock { fn drop(&mut self) { unsafe { ReleaseMutex(self.0); CloseHandle(self.0); } } }

    fn module_file(name: &str) -> Option<Vec<u8>> {
        let exe = std::env::current_exe().ok()?;
        let near = exe.parent()?;
        [super::super::data_folder().join("pawnio").join(name), near.join("pawnio").join(name), near.join(name), program_files().join("PawnIO").join("modules").join(name)].into_iter().find_map(|p| std::fs::read(p).ok())
    }
    pub fn modules_present() -> bool { let n: &[&str] = if super::super::sensors::cpu().vendor == "GenuineIntel" { &["IntelMSR.bin"] } else { &["AMDFamily17.bin"] }; n.iter().all(|n| module_file(n).is_some()) }
    pub fn open() -> (Access, String) {
        let none = |s: &str| (Access { exec: None, _lib: None, msr: None, bar: None, smbus: None, amd: false }, s.to_string());
        let dll: PathBuf = program_files().join("PawnIO").join("PawnIOLib.dll");
        if !dll.exists() { return none("Core voltage, temperature and live memory timings need the free PawnIO driver. Set it up on the Settings page."); }
        if !super::super::win::is_admin() { return none("PawnIO is installed. Start this app as administrator to use it."); }
        unsafe {
            // Only the copy in Program Files is loaded, because ordinary programs cannot replace that one
            let Ok(lib) = lw::Library::load_with_flags(&dll, lw::LOAD_LIBRARY_SEARCH_SYSTEM32 | lw::LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR) else { return none("PawnIO is installed but could not be loaded.") };
            let lib: Library = lib.into();
            let (Ok(o), Ok(l), Ok(e)) = (lib.get::<Open>(b"pawnio_open\0"), lib.get::<Load>(b"pawnio_load\0"), lib.get::<Exec>(b"pawnio_execute\0")) else { return none("This PawnIO version is not supported.") };
            let (o, l, e) = (*o, *l, *e);
            let (mut missing, start) = (vec![], |name: &str, tell: bool| -> Option<Mutex<Module>> {
                let Some(blob) = module_file(name) else { return if tell { Some(Mutex::new(Module(std::ptr::null_mut()))) } else { None } };
                let mut h: Handle = std::ptr::null_mut();
                if o(&mut h) < 0 || h.is_null() { return None; }
                (l(h, blob.as_ptr(), blob.len()) >= 0).then(|| Mutex::new(Module(h)))
            });
            let amd = super::super::cpuid::detect().vendor != "GenuineIntel";
            let mut need = |n: &'static str| { let m = start(n, true); if m.as_ref().is_some_and(|m| m.lock().is_ok_and(|m| m.0.is_null())) { missing.push(n); None } else { m } };
            let msr = need(if amd { "AMDFamily17.bin" } else { "IntelMSR.bin" });
            let bar = if amd { None } else { need("IntelMCHBAR.bin") };
            let smbus = need(if amd { "SmbusPIIX4.bin" } else { "SmbusI801.bin" });
            let status = if missing.is_empty() { "Direct access is on (PawnIO).".into() } else { format!("PawnIO works, but these module files are missing: {}. Get them on the Settings page.", missing.join(", ")) };
            (Access { exec: Some(e), _lib: Some(lib), msr, bar, smbus, amd }, status)
        }
    }
    impl Access {
        pub fn ready(&self) -> bool { self.msr.is_some() || self.bar.is_some() }
        fn call(&self, m: &Option<Mutex<Module>>, name: &[u8], input: &[u64]) -> Option<u64> {
            let (m, exec) = (m.as_ref()?.lock().ok()?, self.exec?);
            let (mut out, mut n) = ([0u64; 1], 0usize);
            (unsafe { exec(m.0, name.as_ptr(), input.as_ptr(), input.len(), out.as_mut_ptr(), 1, &mut n) } >= 0 && n >= 1).then_some(out[0])
        }
        pub fn msr(&self, cpu: usize, reg: u32) -> Option<u64> {
            self.msr.as_ref()?;
            if !super::super::cpuid::pin(cpu) { return None; } // callers run on their own short-lived thread
            self.call(&self.msr, b"ioctl_read_msr\0", &[u64::from(reg)])
        }
        pub fn mchbar(&self, o: u32) -> Option<u32> { self.call(&self.bar, b"ioctl_read_dword\0", &[u64::from(o)]).map(|v| v as u32) }
        pub fn smn(&self, a: u32) -> Option<u32> {
            if !self.amd { return None; }
            let _l = Lock::take("Global\\Access_PCI")?;
            self.call(&self.msr, b"ioctl_read_smn\0", &[u64::from(a)]).map(|v| v as u32)
        }
        /// Reads the first page of each memory chip, one byte at a time. It never changes the page or writes to the
        /// stick, so DDR4 and DDR5 profiles beyond that page (XMP, EXPO) are not available on Windows.
        pub fn spd(&self) -> Vec<(u8, Vec<u8>)> {
            if self.smbus.is_none() { return vec![]; }
            let Some(_l) = Lock::take("Global\\Access_SMBUS.HTP.Method") else { return vec![] };
            let byte = |a: u8, c: u8| self.call(&self.smbus, b"ioctl_smbus_xfer\0", &[u64::from(a), 1, u64::from(c), 2]).map(|v| v as u8);
            (0x50..=0x57u8).filter_map(|a| {
                let kind = byte(a, 2)?;
                // DDR5 sticks answer with a hub whose memory starts at 0x80
                let (from, len) = if matches!(kind, 0x0B | 0x0C | 0x0E) { (0u8, 256usize) } else if byte(a, 0)? == 0x51 && byte(a, 1)? == 0x18 && byte(a, 0x0B)? & 7 == 0 { (0x80, 128) } else { return None };
                let data: Vec<u8> = (0..len).map_while(|i| byte(a, from.wrapping_add(i as u8))).collect();
                (data.len() == len).then_some((a, data))
            }).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fake(v: &'static [(u32, u32)]) -> impl Fn(u32) -> Option<u32> { move |a| Some(v.iter().find(|x| x.0 == a).map_or(0, |x| x.1)) }
    #[test]
    fn register_layouts() {
        // Comet Lake, DDR4-3200 16-18-18-36, one stick in channel B
        let t = intel(0xA5, &fake(&[(0x5010, 0x10), (0x5918, 24), (0x4400, 36 << 8 | 18), (0x4470, 16 << 16)])).unwrap();
        assert_eq!(t, Timing { mts: Some(3200), cl: 16, rcd: 18, rp: 18, ras: 36, channels: 1 });
        // Haswell, DDR3-1600 11-11-11-28, two channels
        let t = intel(0x3C, &fake(&[(0x5004, 1), (0x5008, 1), (0x5E04, 6), (0x4000, 28 << 10 | 11 << 5 | 11), (0x4014, 11)])).unwrap();
        assert_eq!(t, Timing { mts: Some(1600), cl: 11, rcd: 11, rp: 11, ras: 28, channels: 2 });
        // Zen 3, DDR4-3600 16-19-19-39
        let t = zen(0x19, 0x21, &fake(&[(0x50000, 1), (0x150000, 1), (0x50200, 27 * 2), (0x50204, 19 << 16 | 39 << 8 | 16), (0x50208, 19 << 16)])).unwrap();
        assert_eq!(t, Timing { mts: Some(3600), cl: 16, rcd: 19, rp: 19, ras: 39, channels: 2 });
        assert!(intel(0x55, &fake(&[])).is_none());
    }
}
