//! Reads Windows directly through its system calls. No PowerShell or WMI, and no administrator rights needed.
#![allow(non_upper_case_globals)] // names of Windows constants
use super::{Battery, Disk, Gpu, Net, Snapshot, Volume, sensors::{Basic, Core, Extra, GpuNow}, cpuid, edid, pci, smbios};
use std::{ffi::c_void, path::PathBuf, ptr::{null, null_mut}};
use windows_sys::Wdk::Graphics::Direct3D::*;
use windows_sys::Win32::{Devices::{DeviceAndDriverInstallation::*}, Foundation::*, NetworkManagement::IpHelper::*, Storage::FileSystem::*, System::{EventLog::*, IO::DeviceIoControl, Ioctl::*, Performance::*, Power::*, Registry::*, SystemInformation::*, Threading::GetSystemTimes}, UI::Shell::*};
use windows_sys::{Win32::Foundation::DEVPROPKEY, core::{GUID, PCWSTR}};

pub fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
fn narrow(p: &[u16]) -> String { String::from_utf16_lossy(&p[..p.iter().position(|c| *c == 0).unwrap_or(p.len())]) }
unsafe fn from_ptr(p: *const u16) -> String { if p.is_null() { return String::new(); } let mut n = 0; unsafe { while *p.add(n) != 0 { n += 1; } String::from_utf16_lossy(std::slice::from_raw_parts(p, n)) } }
const GB: f64 = 1073741824.0;
/// Link speed and width of a PCI device (pciprop.h)
const fn pci_key(pid: u32) -> DEVPROPKEY { DEVPROPKEY { fmtid: GUID { data1: 0x3ab22e31, data2: 0x8264, data3: 0x4b4e, data4: [0x9a, 0xf5, 0xa8, 0xd2, 0xd8, 0xe3, 0x3e, 0x62] }, pid } }
const PDH_FMT_NOCAP100: u32 = 0x8000;

pub fn program_files() -> PathBuf {
    unsafe {
        let mut p: *mut u16 = null_mut();
        let ok = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, null_mut(), &mut p) >= 0;
        let s = if ok { from_ptr(p) } else { String::new() };
        windows_sys::Win32::System::Com::CoTaskMemFree(p as *const c_void);
        PathBuf::from(if s.is_empty() { "C:\\Program Files".into() } else { s })
    }
}
pub fn is_admin() -> bool { unsafe { IsUserAnAdmin() != 0 } }

// ---- registry ----
struct Key(HKEY);
impl Drop for Key { fn drop(&mut self) { unsafe { RegCloseKey(self.0); } } }
impl Key {
    fn open(path: &str) -> Option<Key> { let mut h = null_mut(); (unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, wide(path).as_ptr(), 0, KEY_READ, &mut h) } == 0).then_some(Key(h)) }
    fn bytes(&self, name: &str) -> Option<Vec<u8>> {
        let (w, mut n) = (wide(name), 0u32);
        unsafe {
            if RegQueryValueExW(self.0, w.as_ptr(), null(), null_mut(), null_mut(), &mut n) != 0 || n > 1 << 20 { return None; }
            let mut b = vec![0u8; n as usize];
            (RegQueryValueExW(self.0, w.as_ptr(), null(), null_mut(), b.as_mut_ptr(), &mut n) == 0).then(|| { b.truncate(n as usize); b })
        }
    }
    fn text(&self, name: &str) -> String { self.bytes(name).map(|b| narrow(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())).unwrap_or_default() }
    fn number(&self, name: &str) -> Option<u64> { let b = self.bytes(name)?; if b.len() > 8 || b.is_empty() { return None; } let mut a = [0u8; 8]; a[..b.len()].copy_from_slice(&b); Some(u64::from_le_bytes(a)) }
}

// ---- devices that are present now ----
#[derive(Default)]
struct Device { name: String, ids: Vec<String>, driver: String, bus: Option<(u32, u32)>, link: Option<String>, max_link: Option<String>, edid: Option<Vec<u8>> }
fn devices(class: &GUID) -> Vec<Device> {
    let mut out = vec![];
    unsafe {
        let set = SetupDiGetClassDevsW(class, null(), null_mut(), DIGCF_PRESENT);
        if set == INVALID_HANDLE_VALUE as isize { return out; }
        for i in 0..512 {
            let mut d: SP_DEVINFO_DATA = std::mem::zeroed();
            d.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
            if SetupDiEnumDeviceInfo(set, i, &mut d) == 0 { break; }
            let reg = |p| -> Vec<u8> { let (mut b, mut n) = (vec![0u8; 4096], 0u32); if SetupDiGetDeviceRegistryPropertyW(set, &d, p, null_mut(), b.as_mut_ptr(), 4096, &mut n) == 0 { return vec![]; } b.truncate(n.min(4096) as usize); b };
            let strings = |p| -> Vec<String> { let w: Vec<u16> = reg(p).chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect(); w.split(|c| *c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect() };
            let one = |p| strings(p).into_iter().next().unwrap_or_default();
            let dword = |p| { let b = reg(p); (b.len() == 4).then(|| u32::from_le_bytes([b[0], b[1], b[2], b[3]])) };
            let prop = |k: &DEVPROPKEY| { let (mut v, mut t, mut n) = (0u32, 0, 0); (SetupDiGetDevicePropertyW(set, &d, k, &mut t, &mut v as *mut u32 as *mut u8, 4, &mut n, 0) != 0 && n == 4).then_some(v) };
            let link = |s, w| super::link(prop(s).and_then(|g| [0.0, 2.5, 5.0, 8.0, 16.0, 32.0, 64.0].get(g as usize).copied()).filter(|x| *x > 0.0), prop(w));
            let mut edid = None;
            let k = SetupDiOpenDevRegKey(set, &d, DICS_FLAG_GLOBAL, 0, DIREG_DEV, KEY_READ);
            if k != INVALID_HANDLE_VALUE { edid = Key(k).bytes("EDID"); }
            let name = one(SPDRP_FRIENDLYNAME);
            out.push(Device { name: if name.is_empty() { one(SPDRP_DEVICEDESC) } else { name }, ids: strings(SPDRP_HARDWAREID), driver: one(SPDRP_DRIVER), bus: dword(SPDRP_BUSNUMBER).zip(dword(SPDRP_ADDRESS)),
                link: link(&pci_key(9), &pci_key(10)), max_link: link(&pci_key(11), &pci_key(12)), edid });
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    out
}
fn pci_ids(ids: &[String]) -> Option<(u16, u16, u16)> {
    let id = ids.first()?.to_uppercase();
    let h = |k: &str| id.split(k).nth(1).and_then(|t| u16::from_str_radix(t.split(['&', '\\']).next()?, 16).ok());
    Some((h("VEN_")?, h("DEV_")?, h("REV_").unwrap_or(0)))
}
fn graphics() -> Vec<Gpu> {
    devices(&GUID_DEVCLASS_DISPLAY).into_iter().filter_map(|d| {
        let ids = pci_ids(&d.ids)?;
        let maker = pci::maker(ids.0)?;
        let found = pci::gpu(ids.0, ids.1);
        let key = Key::open(&format!("SYSTEM\\CurrentControlSet\\Control\\Class\\{}", d.driver));
        let t = |n: &str| key.as_ref().map(|k| k.text(n)).unwrap_or_default();
        let bytes = key.as_ref().and_then(|k| k.number("HardwareInformation.qwMemorySize").or_else(|| k.number("HardwareInformation.MemorySize")));
        // Without a graphics driver Windows only says "Microsoft Basic Display Adapter"
        let name = if d.name.contains("Basic Display") || d.name.is_empty() { found.name.clone().unwrap_or(d.name) } else { d.name };
        Some(Gpu { name, maker: maker.into(), code: found.code, vram_gb: bytes.map(|b| (b as f64 / GB).round()).filter(|g| *g > 0.0), ids, bus: d.bus.map(|(b, a)| format!("{b:02x}:{:02x}.{}", a >> 16, a & 7)).unwrap_or_default(), link: d.link, max_link: d.max_link, driver: t("DriverVersion"), driver_date: t("DriverDate"), ..Default::default() })
    }).collect()
}

// ---- drives ----
struct Handle(HANDLE);
impl Drop for Handle { fn drop(&mut self) { unsafe { CloseHandle(self.0); } } }
impl Handle {
    /// Opened with no read or write rights: enough to ask what a drive is, and safe for any user
    fn open(path: &str) -> Option<Handle> { let h = unsafe { CreateFileW(wide(path).as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut()) }; (h != INVALID_HANDLE_VALUE).then_some(Handle(h)) }
    fn ask(&self, code: u32, input: &[u8], size: usize) -> Option<Vec<u8>> {
        let (mut out, mut n) = (vec![0u8; size], 0u32);
        (unsafe { DeviceIoControl(self.0, code, input.as_ptr() as *const c_void, input.len() as u32, out.as_mut_ptr() as *mut c_void, size as u32, &mut n, null_mut()) } != 0).then(|| { out.truncate(n as usize); out })
    }
}
fn u32_at(b: &[u8], o: usize) -> usize { b.get(o..o + 4).map_or(0, |x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize) }
fn disks(system: Option<u32>) -> Vec<Disk> {
    let mut out: Vec<Disk> = (0..32u32).filter_map(|n| {
        let h = Handle::open(&format!("\\\\.\\PhysicalDrive{n}"))?;
        let query = |id: i32| -> Vec<u8> { let mut q = vec![0u8; 12]; q[..4].copy_from_slice(&id.to_le_bytes()); q };
        let d = h.ask(IOCTL_STORAGE_QUERY_PROPERTY, &query(StorageDeviceProperty), 2048)?;
        let s = |o: usize| { let at = u32_at(&d, o); if at == 0 || at >= d.len() { return String::new(); } String::from_utf8_lossy(&d[at..]).split('\0').next().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ") };
        let (vendor, product, firmware, bus) = (s(12), s(16), s(20), u32_at(&d, 28) as i32);
        let bus_name = match bus { BusTypeNvme => "NVMe", BusTypeSata | BusTypeAta => "SATA", BusTypeUsb => "USB", BusTypeRAID => "RAID", BusTypeSd | BusTypeMmc => "SD / eMMC", BusTypeSas | BusTypeScsi => "SCSI", _ => "" };
        let seek = h.ask(IOCTL_STORAGE_QUERY_PROPERTY, &query(StorageDeviceSeekPenaltyProperty), 12).filter(|b| b.len() >= 9).map(|b| b[8] != 0);
        let media = if bus == BusTypeNvme { "SSD" } else { match seek { Some(true) => "HDD", Some(false) => "SSD", None => "" } };
        let size = h.ask(IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], 256).filter(|b| b.len() >= 32).map_or(0.0, |b| i64::from_le_bytes(b[24..32].try_into().unwrap()) as f64 / GB);
        let mut disk = Disk { model: if vendor.is_empty() || vendor.starts_with("NVMe") || product.starts_with(&vendor) { product } else { format!("{vendor} {product}") }, media: media.into(), bus: bus_name.into(), size_gb: size.round(), firmware, system: system == Some(n), ..Default::default() };
        if bus == BusTypeNvme && let Some(log) = nvme_log(&h) { disk.health_log(&log); }
        if bus == BusTypeSata || bus == BusTypeAta { if let Some(p) = smart_page(n) { disk.smart(u32_at(&p, 0) != 0, &p[4..]); } }
        Some(disk)
    }).collect();
    out.sort_by_key(|d| !d.system);
    out
}
/// The NVMe health page, through the documented Windows query
fn nvme_log(h: &Handle) -> Option<Vec<u8>> {
[StorageDeviceProtocolSpecificProperty, StorageAdapterProtocolSpecificProperty].into_iter().find_map(|property| {
        let mut q = vec![0u8; 8 + 40 + 512];
        // protocol 3 = NVMe; data type 2 = log page; page 2 = health; the data follows the 40-byte header
        for (o, v) in [(0usize, property as u32), (4, 0), (8, 3), (12, 2), (16, 2), (20, 0), (24, 40), (28, 512)] { q[o..o + 4].copy_from_slice(&v.to_le_bytes()); }
        let r = h.ask(IOCTL_STORAGE_QUERY_PROPERTY, &q, q.len())?;
        let at = 8 + u32_at(&r, 24);
        r.get(at..at + 512).filter(|p| p.iter().any(|b| *b != 0)).map(<[u8]>::to_vec)
    })
}

// ---- the rest ----
fn nets() -> Vec<Net> {
    unsafe {
        let mut n = 32768u32;
        for _ in 0..3 {
            let mut b = vec![0u64; n as usize / 8 + 1];
            let p = b.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
            let r = GetAdaptersAddresses(0, GAA_FLAG_SKIP_UNICAST | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER, null(), p, &mut n);
            if r == ERROR_BUFFER_OVERFLOW { continue; }
            if r != 0 { break; }
            let (mut out, mut a) = (vec![], p as *const IP_ADAPTER_ADDRESSES_LH);
            while !a.is_null() {
                let x = &*a;
                let kind = match x.IfType { 6 => "Ethernet", 71 => "Wi-Fi", 243 | 244 => "Mobile network", _ => "" };
                let name = from_ptr(x.Description);
                if !kind.is_empty() && !["Virtual", "VPN", "TAP-", "Bluetooth", "Hyper-V", "Loopback", "Wintun"].iter().any(|v| name.contains(v)) {
                    let up = x.OperStatus == 1;
                    out.push(Net { name, kind: kind.into(), up, mbps: (up && x.TransmitLinkSpeed != u64::MAX && x.TransmitLinkSpeed > 0).then(|| x.TransmitLinkSpeed as f64 / 1e6) });
                }
                a = x.Next;
            }
            return out;
        }
        vec![]
    }
}
fn battery() -> Option<Battery> {
    unsafe {
        let mut s: SYSTEM_POWER_STATUS = std::mem::zeroed();
        if GetSystemPowerStatus(&mut s) == 0 || s.BatteryFlag & 128 != 0 || s.BatteryFlag == 255 { return None; }
        let wear = battery_wear();
        Some(Battery { health_pct: wear.and_then(|w| w.0), cycles: wear.and_then(|w| w.1), percent: (s.BatteryLifePercent <= 100).then_some(f64::from(s.BatteryLifePercent)), state: if s.BatteryFlag & 8 != 0 { "Charging" } else if s.ACLineStatus == 1 { "Plugged in" } else { "On battery" }.into() })
    }
}
fn tpm() -> Option<String> {
    #[repr(C)] struct Info { version: u32, tpm: u32, interface: u32, revision: u32 }
    unsafe {
        let lib = libloading::os::windows::Library::load_with_flags("tbs.dll", libloading::os::windows::LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let f = lib.get::<unsafe extern "system" fn(u32, *mut Info) -> u32>(b"Tbsi_GetDeviceInfo\0").ok()?;
        let mut i = Info { version: 1, tpm: 0, interface: 0, revision: 0 };
        if f(16, &mut i) != 0 { return Some("Not found".into()); }
        Some(match i.tpm { 2 => "2.0", 1 => "1.2", _ => return None }.into())
    }
}
fn memory() -> MEMORYSTATUSEX { unsafe { let mut m: MEMORYSTATUSEX = std::mem::zeroed(); m.dwLength = size_of::<MEMORYSTATUSEX>() as u32; GlobalMemoryStatusEx(&mut m); m } }

pub fn snapshot() -> Result<Snapshot, String> {
    let sm = unsafe {
        let n = GetSystemFirmwareTable(RSMB, 0, null_mut(), 0);
        let mut b = vec![0u8; n as usize];
        let got = GetSystemFirmwareTable(RSMB, 0, b.as_mut_ptr(), n);
        b.truncate(got.min(n) as usize);
        if b.len() > 8 { smbios::parse(&b[8..], &format!("{}.{}", b[1], b[2])) } else { Default::default() }
    };
    let nt = Key::open("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
    let t = |n: &str| nt.as_ref().map(|k| k.text(n)).unwrap_or_default();
    let build: u32 = t("CurrentBuildNumber").parse().unwrap_or(0);
    // Windows 11 still calls itself "Windows 10" in the registry
    let product = if build >= 22000 { t("ProductName").replace("Windows 10", "Windows 11") } else { t("ProductName") };
    let letter = std::env::var("SystemDrive").ok().filter(|d| d.len() == 2 && d.ends_with(':')).unwrap_or("C:".into());
    let number = Handle::open(&format!("\\\\.\\{letter}")).and_then(|h| h.ask(IOCTL_STORAGE_GET_DEVICE_NUMBER, &[], 12)).filter(|b| b.len() >= 8).map(|b| u32_at(&b, 4) as u32);
    let (mut free, mut total) = (0u64, 0u64);
    unsafe { GetDiskFreeSpaceExW(wide(&format!("{letter}\\")).as_ptr(), &mut free, &mut total, null_mut()); }
    let m = memory();
    let host = std::env::var("COMPUTERNAME").unwrap_or_default();
    let mut notes = vec![];
    if sm.sticks.is_empty() { notes.push("The firmware does not report memory sticks, so the number of sticks and free slots is unknown.".into()); }
    let lpc = devices(&GUID_DEVCLASS_SYSTEM).iter().find(|d| d.ids.iter().any(|i| i.contains("CC_0601"))).and_then(|d| pci_ids(&d.ids)).map(|i| (i.0, i.1));
    Ok(Snapshot { host, os: format!("Microsoft {product} {}", t("DisplayVersion")).trim().to_string(), kernel: format!("Build {build}.{}", nt.as_ref().and_then(|k| k.number("UBR")).unwrap_or(0)), uptime_h: Some(unsafe { GetTickCount64() } as f64 / 3.6e6), laptop: super::is_laptop(sm.chassis), cpu: cpuid::detect(), gpus: graphics(), disks: disks(number),
        volume: (total > 0).then(|| Volume { letter, size_gb: (total as f64 / GB).round(), free_gb: (free as f64 / GB).round() }), total_gb: (m.ullTotalPhys as f64 / GB).round(), used_pct: Some(f64::from(m.dwMemoryLoad)), lpc, nets: nets(), screens: devices(&GUID_DEVCLASS_MONITOR).iter().filter_map(|d| edid::parse(d.edid.as_ref()?)).collect(), battery: battery(),
        secure_boot: Key::open("SYSTEM\\CurrentControlSet\\Control\\SecureBoot\\State").and_then(|k| k.number("UEFISecureBootEnabled")).map(|v| v == 1), tpm: tpm(), smbios: sm, notes })
}

// ---- live values ----
/// Windows performance counters, read together once per sample
struct Counters { query: PDH_HQUERY, clock: PDH_HCOUNTER, busy: PDH_HCOUNTER, zone: PDH_HCOUNTER, disk: PDH_HCOUNTER, engine: PDH_HCOUNTER, vram: PDH_HCOUNTER, base: f64 }
impl Counters {
    fn open() -> Option<Counters> {
        unsafe {
            let mut q = null_mut();
            if PdhOpenQueryW(null() as PCWSTR, 0, &mut q) != 0 { return None; }
            let add = |p: &str| { let mut c = null_mut(); if PdhAddEnglishCounterW(q, wide(p).as_ptr(), 0, &mut c) == 0 { c } else { null_mut() } };
            let me = Counters { clock: add("\\Processor Information(*)\\% Processor Performance"), busy: add("\\Processor Information(*)\\% Processor Time"), zone: add("\\Thermal Zone Information(*)\\Temperature"), disk: add("\\PhysicalDisk(*)\\% Idle Time"), engine: add("\\GPU Engine(*)\\Utilization Percentage"), vram: add("\\GPU Adapter Memory(*)\\Dedicated Usage"), base: cpuid::tsc_mhz(), query: q };
            PdhCollectQueryData(q);
            Some(me)
        }
    }
    fn read(&self, c: PDH_HCOUNTER) -> Vec<(String, f64)> {
        if c.is_null() { return vec![]; }
        unsafe {
            let (mut size, mut n) = (0u32, 0u32);
            PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100, &mut size, &mut n, null_mut());
            if size == 0 { return vec![]; }
            let mut b = vec![0u64; size as usize / 8 + 1];
            let p = b.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100, &mut size, &mut n, p) != 0 { return vec![]; }
            (0..n as usize).filter_map(|i| { let x = &*p.add(i); (x.FmtValue.CStatus <= 1).then(|| (from_ptr(x.szName), x.FmtValue.Anonymous.doubleValue)) }).collect()
        }
    }
    /// Values of the logical processors, in order; names look like "0,3"
    fn cores(&self, c: PDH_HCOUNTER) -> Vec<f64> {
        let mut v: Vec<((u32, u32), f64)> = self.read(c).into_iter().filter_map(|(n, x)| { let (g, i) = n.split_once(',')?; Some(((g.parse().ok()?, i.parse().ok()?), x)) }).collect();
        v.sort_by_key(|x| x.0);
        v.into_iter().map(|x| x.1).collect()
    }
}
struct Adapter { handle: u32, luid: String, bus: String, name: String }
#[derive(Default)]
pub struct Reader { counters: Option<Counters>, tried: bool, adapters: Option<Vec<Adapter>>, time: Option<(u64, u64)>, turn: u32, drives: Vec<(String, f64)> }
/// Asks the graphics driver through the same call Task Manager uses. Works for every maker and needs no rights.
fn ask_adapter<T: Default>(h: u32, kind: i32) -> Option<T> {
    let mut v = T::default();
    let mut q = D3DKMT_QUERYADAPTERINFO { hAdapter: h, Type: kind, pPrivateDriverData: &mut v as *mut T as *mut c_void, PrivateDriverDataSize: size_of::<T>() as u32 };
    (unsafe { D3DKMTQueryAdapterInfo(&mut q) } >= 0).then_some(v)
}
/// Wine lacks this graphics call and stops programs that use it
fn is_wine() -> bool { unsafe { let m = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(wide("ntdll.dll").as_ptr()); !m.is_null() && windows_sys::Win32::System::LibraryLoader::GetProcAddress(m, c"wine_get_version".as_ptr() as *const u8).is_some() } }
fn adapters() -> Vec<Adapter> {
    if is_wine() { return vec![]; }
    let known: Vec<(String, String)> = graphics().into_iter().map(|g| (g.bus, g.name)).collect();
    let mut list: Vec<D3DKMT_ADAPTERINFO> = vec![Default::default(); 32];
    let mut e = D3DKMT_ENUMADAPTERS2 { NumAdapters: 32, pAdapters: list.as_mut_ptr() };
    if unsafe { D3DKMTEnumAdapters2(&mut e) } < 0 { return vec![]; }
    list.truncate(e.NumAdapters.min(32) as usize);
    list.iter().filter_map(|a| {
        let p: D3DKMT_ADAPTERADDRESS = ask_adapter(a.hAdapter, KMTQAITYPE_ADAPTERADDRESS)?;
        let bus = format!("{:02x}:{:02x}.{}", p.BusNumber, p.DeviceNumber, p.FunctionNumber);
        let name = known.iter().find(|k| k.0 == bus)?.1.clone();
        Some(Adapter { handle: a.hAdapter, luid: format!("luid_0x{:08X}_0x{:08X}", a.AdapterLuid.HighPart, a.AdapterLuid.LowPart), bus, name })
    }).collect()
}
impl Reader {
    pub fn sample(&mut self) -> Basic {
        let mut b = Basic::default();
        if !self.tried { self.tried = true; self.counters = Counters::open(); }
        if let Some(t) = cpu_time() { if let Some(o) = self.time.filter(|o| t.1 > o.1) { b.load = Some((100.0 * t.0.saturating_sub(o.0) as f64 / (t.1 - o.1) as f64).min(100.0)); } self.time = Some(t); }
        b.cores = vec![Core::default(); cpuid::allowed().len()];
        if let Some(c) = &self.counters {
            unsafe { PdhCollectQueryData(c.query); }
            for (x, v) in b.cores.iter_mut().zip(c.cores(c.clock)) { x.mhz = Some(v / 100.0 * c.base).filter(|m| *m > 50.0 && *m < 12000.0); }
            for (x, v) in b.cores.iter_mut().zip(c.cores(c.busy)) { x.load = Some(v.clamp(0.0, 100.0)); }
            // Kelvin. The hottest zone is the best guess for the processor when no driver is installed
            let zones: Vec<(String, f64)> = c.read(c.zone).into_iter().map(|(n, k)| (n, k - 273.15)).filter(|z| (5.0..125.0).contains(&z.1)).collect();
            if let Some(z) = zones.iter().max_by(|a, b| a.1.total_cmp(&b.1)) { b.temp = Some(z.1); b.temp_source = "board sensor"; }
            b.extra.extend(zones.into_iter().map(|(n, v)| Extra { group: "Board (ACPI)".into(), label: n.trim_start_matches(['\\', '_']).replace(".", " "), value: v, unit: "°C" }));
            b.busy = c.read(c.disk).into_iter().filter(|x| x.0 != "_Total").map(|(n, v)| (format!("Drive {n}"), (100.0 - v).clamp(0.0, 100.0))).collect();
            let (engines, vram) = (c.read(c.engine), c.read(c.vram));
            b.gpus = self.adapters.get_or_insert_with(adapters).iter().map(|a| {
                let mut by: std::collections::HashMap<String, f64> = Default::default();
                for (n, v) in engines.iter().filter(|e| e.0.to_lowercase().contains(&a.luid.to_lowercase())) { *by.entry(n.split("_phys_").nth(1).unwrap_or("").to_string()).or_default() += v; }
                let p: D3DKMT_ADAPTER_PERFDATA = ask_adapter(a.handle, KMTQAITYPE_ADAPTERPERFDATA).unwrap_or_default();
                GpuNow { bus: a.bus.clone(), name: a.name.clone(), temp: Some(f64::from(p.Temperature) / 10.0).filter(|t| (1.0..130.0).contains(t)), load: (!engines.is_empty()).then(|| by.values().copied().fold(0.0, f64::max).min(100.0)), mem_mhz: (p.MemoryFrequency > 0).then_some(p.MemoryFrequency as f64 / 1e6), fan: (p.FanRPM > 0).then(|| format!("{} rpm", p.FanRPM)),
                    used_mb: vram.iter().find(|v| v.0.to_lowercase().contains(&a.luid.to_lowercase())).map(|v| v.1 / 1048576.0), ..Default::default() }
            }).collect();
        }
        if self.turn.is_multiple_of(10) { self.drives = drive_temps(); }
        self.turn += 1;
        b.drives = self.drives.clone();
        b.ram_used = memory_used();
        b
    }
}
fn cpu_time() -> Option<(u64, u64)> {
    unsafe {
        let (mut i, mut k, mut u): (FILETIME, FILETIME, FILETIME) = std::mem::zeroed();
        if GetSystemTimes(&mut i, &mut k, &mut u) == 0 { return None; }
        let v = |f: FILETIME| u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime);
        let all = v(k) + v(u); // kernel time includes idle time
        Some((all - v(i), all))
    }
}
fn memory_used() -> Option<f64> { let m = memory(); (m.ullTotalPhys > 0).then(|| 100.0 * (1.0 - m.ullAvailPhys as f64 / m.ullTotalPhys as f64)) }
/// Temperature through the documented storage query; drives that do not support it are left out
fn drive_temps() -> Vec<(String, f64)> {
    (0..16u32).filter_map(|n| {
        let h = Handle::open(&format!("\\\\.\\PhysicalDrive{n}"))?;
        let mut q = vec![0u8; 12];
        q[..4].copy_from_slice(&StorageDeviceTemperatureProperty.to_le_bytes());
        let r = h.ask(IOCTL_STORAGE_QUERY_PROPERTY, &q, 1024)?;
        // header: version, size, critical, warning (i16), count (u16), then 2 reserved + 8; each entry: index u16, temperature i16
        let count = u16::from_le_bytes([*r.get(12)?, *r.get(13)?]);
        let t = f64::from(i16::from_le_bytes([*r.get(26)?, *r.get(27)?]));
        (count > 0 && (1.0..120.0).contains(&t)).then(|| (format!("Drive {n}"), t))
    }).collect()
}

// ---- health sources ----
pub fn drive_health() -> std::collections::HashMap<String, Vec<(String, f64)>> { Default::default() } // read together with the drives
/// SMART page of SATA drives. Windows only gives it to administrators.
fn smart_page(n: u32) -> Option<Vec<u8>> {
    if !is_admin() { return None; }
    let h = unsafe { CreateFileW(wide(&format!("\\\\.\\PhysicalDrive{n}")).as_ptr(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut()) };
    if h == INVALID_HANDLE_VALUE { return None; }
    Handle(h).ask(IOCTL_STORAGE_PREDICT_FAILURE, &[], 516).filter(|b| b.len() >= 400)
}
/// Serious entries of the last 30 days in the System log
pub fn events() -> Option<Vec<super::Event>> {
    use super::EventKind::*;
    const DAYS: &str = "TimeCreated[timediff(@SystemTime) <= 2592000000]";
    let kinds = [(Hardware, "Provider[@Name='Microsoft-Windows-WHEA-Logger']"), (Drive, "(Provider[@Name='disk'] and (EventID=7 or EventID=11 or EventID=51 or EventID=52 or EventID=153)) or (Provider[@Name='Ntfs' or @Name='Microsoft-Windows-Ntfs'] and EventID=55)"), (Graphics, "Provider[@Name='Display'] and EventID=4101"),
        (Shutdown, "Provider[@Name='Microsoft-Windows-Kernel-Power'] and EventID=41"), (Crash, "Provider[@Name='Microsoft-Windows-WER-SystemErrorReporting'] and EventID=1001")];
    kinds.into_iter().map(|(kind, q)| unsafe {
        let h = EvtQuery(0, wide("System").as_ptr(), wide(&format!("*[System[({q}) and {DAYS}]]")).as_ptr(), EvtQueryChannelPath | EvtQueryReverseDirection);
        if h == 0 { return None; }
        let (mut count, mut last, mut text) = (0usize, String::new(), String::new());
        loop {
            let (mut e, mut n) = ([0isize; 32], 0u32);
            if EvtNext(h, 32, e.as_mut_ptr(), 500, 0, &mut n) == 0 || n == 0 { break; }
            if count == 0 { let x = event_xml(e[0]); last = between(&x, "SystemTime='", "'").chars().take(16).collect::<String>().replace('T', " "); text = format!("Event {}", between(&x, "<EventID", "/EventID>").rsplit('>').next().unwrap_or("").trim_end_matches('<')); }
            count += n as usize;
            for x in &e[..n as usize] { EvtClose(*x); }
            if count > 5000 { break; }
        }
        EvtClose(h);
        Some(super::Event { kind, count, last, text })
    }).collect()
}
fn between<'a>(t: &'a str, a: &str, b: &str) -> &'a str { t.split_once(a).and_then(|x| x.1.split_once(b)).map_or("", |x| x.0) }
unsafe fn event_xml(e: isize) -> String {
    unsafe {
        let (mut used, mut n) = (0u32, 0u32);
        EvtRender(0, e, EvtRenderEventXml, 0, null_mut(), &mut used, &mut n);
        let mut b = vec![0u16; used as usize / 2 + 1];
        if EvtRender(0, e, EvtRenderEventXml, used, b.as_mut_ptr() as *mut c_void, &mut used, &mut n) == 0 { return String::new(); }
        narrow(&b).replace('"', "'")
    }
}
/// Devices that Windows marks with a problem: (name, problem number)
pub fn problem_devices() -> Option<Vec<(String, u32)>> {
    unsafe {
        let set = SetupDiGetClassDevsW(null(), null(), null_mut(), DIGCF_PRESENT | DIGCF_ALLCLASSES);
        if set == INVALID_HANDLE_VALUE as isize { return None; }
        let mut out = vec![];
        for i in 0..4096 {
            let mut d: SP_DEVINFO_DATA = std::mem::zeroed();
            d.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
            if SetupDiEnumDeviceInfo(set, i, &mut d) == 0 { break; }
            let (mut status, mut problem) = (0u32, 0u32);
            if CM_Get_DevNode_Status(&mut status, &mut problem, d.DevInst, 0) != 0 || status & 0x400 == 0 || problem == 0 || problem == 22 { continue; } // 0x400 = has a problem; 22 = switched off by the user
            let mut name = String::new();
            for p in [SPDRP_FRIENDLYNAME, SPDRP_DEVICEDESC] { let mut b = [0u16; 512]; if name.is_empty() && SetupDiGetDeviceRegistryPropertyW(set, &d, p, null_mut(), b.as_mut_ptr() as *mut u8, 1024, null_mut()) != 0 { name = narrow(&b); } }
            out.push((if name.is_empty() { "Unknown device".into() } else { name }, problem));
        }
        SetupDiDestroyDeviceInfoList(set);
        Some(out)
    }
}
/// Wear of the first battery: (capacity compared with new in %, charge cycles)
fn battery_wear() -> Option<(Option<f64>, Option<f64>)> {
    unsafe {
        let set = SetupDiGetClassDevsW(&GUID_DEVICE_BATTERY, null(), null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if set == INVALID_HANDLE_VALUE as isize { return None; }
        let mut d: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
        d.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
        let mut path = None;
        if SetupDiEnumDeviceInterfaces(set, null(), &GUID_DEVICE_BATTERY, 0, &mut d) != 0 {
            let mut b = vec![0u32; 1024];
            b[0] = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &d, b.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W, 4096, null_mut(), null_mut()) != 0 { path = Some(from_ptr((b.as_ptr() as *const u8).add(4) as *const u16)); }
        }
        SetupDiDestroyDeviceInfoList(set);
        let h = CreateFileW(wide(&path?).as_ptr(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut());
        if h == INVALID_HANDLE_VALUE { return None; }
        let h = Handle(h);
        let tag = h.ask(IOCTL_BATTERY_QUERY_TAG, &0u32.to_le_bytes(), 4)?;
        let mut q = vec![0u8; 12];
        q[..4].copy_from_slice(&tag[..4]);
        let i = h.ask(IOCTL_BATTERY_QUERY_INFORMATION, &q, 36).filter(|i| i.len() >= 36)?;
        let (new, full, cycles) = (u32_at(&i, 12) as f64, u32_at(&i, 16) as f64, u32_at(&i, 32) as f64);
        Some(((new > 0.0 && full > 0.0 && full < 4e9 && new < 4e9).then(|| (100.0 * full / new).round().min(100.0)), (cycles > 0.0).then_some(cycles)))
    }
}

// ---- helpers for the window ----
/// Opens a folder or web address the way a double-click would
pub fn open_page(url: &str) { unsafe { ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(url).as_ptr(), null(), null(), 1); } }
/// Starts this program again with administrator rights; Windows asks the user first. False = the user said no.
pub fn restart_as_admin() -> bool { let Ok(e) = std::env::current_exe() else { return false }; unsafe { ShellExecuteW(null_mut(), wide("runas").as_ptr(), wide(&e.to_string_lossy()).as_ptr(), wide("--wait").as_ptr(), null(), 1) as usize > 32 } }
/// Shows a terminal window that runs a command, so the user sees and confirms what happens
pub fn run_in_terminal(command: &str) -> bool { use std::os::windows::process::CommandExt; std::process::Command::new("cmd").raw_arg(format!("/k {command}")).creation_flags(0x10).spawn().is_ok() }
pub fn driver_installed() -> bool { program_files().join("PawnIO").join("PawnIOLib.dll").exists() }
/// Lets the command line options print into the terminal that started them
pub fn attach_terminal() { unsafe { windows_sys::Win32::System::Console::AttachConsole(u32::MAX); } }
pub fn message(text: &str) { unsafe { windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(null_mut(), wide(text).as_ptr(), wide("PC Upgrade Advisor").as_ptr(), 0x30); } }
pub fn free_memory() -> u64 { memory().ullAvailPhys }
