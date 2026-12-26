//! Reads /proc, /sys and the udev database. Works without root; with root the firmware table and registers add more.
use super::{Battery, Disk, Gpu, Net, Snapshot, Volume, sensors::{Basic, Core, Extra, GpuNow}, cpuid, edid, names, pci, smbios::{self, Smbios, Stick}};
use regex::Regex;
use std::{collections::HashMap, fs, path::{Path, PathBuf}, sync::OnceLock};

pub fn read(p: impl AsRef<Path>) -> String { fs::read(p).map(|b| String::from_utf8_lossy(&b).trim().to_string()).unwrap_or_default() }
fn first(root: &Path, names: &[&str]) -> String { names.iter().map(|n| read(root.join(n))).find(|t| !t.is_empty()).unwrap_or_default() }
fn list(p: impl AsRef<Path>) -> Vec<PathBuf> { let mut v: Vec<PathBuf> = fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect(); v.sort(); v }
fn base(p: &Path) -> String { p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() }
fn hex(s: &str) -> u16 { u16::from_str_radix(s.trim().trim_start_matches("0x"), 16).unwrap_or(0) }
fn num(p: impl AsRef<Path>) -> Option<f64> { read(p).parse().ok() }

static TABLE: OnceLock<Option<Smbios>> = OnceLock::new();
/// The firmware table can only be read by root, so it is kept from start-up, before root is given up.
pub fn firmware() -> Option<&'static Smbios> {
    TABLE.get_or_init(|| {
        let t = fs::read("/sys/firmware/dmi/tables/DMI").ok()?;
        let e = fs::read("/sys/firmware/dmi/tables/smbios_entry_point").unwrap_or_default();
        let v = if e.starts_with(b"_SM3_") && e.len() > 8 { format!("{}.{}", e[7], e[8]) } else if e.starts_with(b"_SM_") && e.len() > 7 { format!("{}.{}", e[6], e[7]) } else { String::new() };
        Some(smbios::parse(&t, &v))
    }).as_ref()
}

/// Gives up root after the privileged files are open, so the web server never runs as root.
pub fn drop_root() {
    let id = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<u32>().ok()).filter(|v| *v > 0);
    unsafe {
        if libc::geteuid() != 0 { return; }
        let (Some(uid), Some(gid)) = (id("SUDO_UID").or_else(|| id("PKEXEC_UID")), id("SUDO_GID").or_else(|| id("PKEXEC_UID"))) else { return };
        if libc::setgroups(1, &gid) != 0 || libc::setgid(gid) != 0 || libc::setuid(uid) != 0 || libc::setuid(0) == 0 { eprintln!("Could not give up root rights; stopping."); std::process::exit(1); }
    }
}

// ---- firmware details without root ----
fn from_sysfs(root: &Path, notes: &mut Vec<String>) -> Smbios {
    let d = |n: &str| smbios::meaningful(&read(root.join("sys/class/dmi/id").join(n)));
    let mut s = Smbios { bios_vendor: d("bios_vendor"), bios_version: d("bios_version"), bios_date: d("bios_date"), system_maker: d("sys_vendor"), system_model: d("product_name"), board_maker: d("board_vendor"), board_model: d("board_name"), board_version: d("board_version"), chassis: d("chassis_type").parse().unwrap_or(0), uefi: root.join("sys/firmware/efi").exists(), ..Default::default() };
    // systemd stores what the firmware says about each stick where every user can read it
    let udev = read(root.join("run/udev/data/+dmi:id"));
    let data: HashMap<&str, &str> = udev.lines().filter_map(|l| l.strip_prefix("E:")?.split_once('=')).collect();
    s.slot_count = data.get("MEMORY_ARRAY_NUM_DEVICES").and_then(|n| n.parse().ok()).unwrap_or(0);
    s.max_gb = data.get("MEMORY_ARRAY_MAX_CAPACITY").and_then(|n| n.parse::<f64>().ok()).map(|b| b / 1073741824.0);
    for i in 0..s.slot_count {
        let g = |k: &str| data.get(format!("MEMORY_DEVICE_{i}_{k}").as_str()).map_or(String::new(), |x| x.trim().to_string());
        let n = |k: &str| g(k).split_whitespace().next().and_then(|x| x.parse::<f64>().ok());
        let Some(bytes) = n("SIZE").filter(|b| *b > 0.0) else { continue };
        let kind = if Regex::new(r"^(LP)?DDR\d?$").unwrap().is_match(&g("TYPE")) { g("TYPE") } else { String::new() };
        s.sticks.push(Stick { slot: g("LOCATOR"), bank: g("BANK_LOCATOR"), gb: bytes / 1073741824.0, kind, form: g("FORM_FACTOR"), maker: names::maker_from_text(&g("MANUFACTURER")), part: g("PART_NUMBER"), rated: n("SPEED_MTS").map(|x| x as u32), configured: n("CONFIGURED_SPEED_MTS").map(|x| x as u32), volts: n("CONFIGURED_VOLTAGE").filter(|v| *v < 4.0), ranks: n("RANK").map(|x| x as u32), data_bits: n("DATA_WIDTH").map(|x| x as u32), total_bits: n("TOTAL_WIDTH").map(|x| x as u32) });
    }
    if s.sticks.is_empty() { notes.push("This Linux version does not report memory sticks (it needs systemd 248 or newer, or start the app with sudo), so the number of sticks and free slots is unknown.".into()); }
    s
}

// ---- graphics ----
fn graphics(root: &Path, notes: &mut Vec<String>) -> Vec<Gpu> {
    let amd = first(root, &["usr/share/libdrm/amdgpu.ids", "run/current-system/sw/share/libdrm/amdgpu.ids"]);
    let mut out = vec![];
    for d in list(root.join("sys/bus/pci/devices")) {
        if !read(d.join("class")).starts_with("0x03") { continue; }
        let (v, i, rev) = (hex(&read(d.join("vendor"))), hex(&read(d.join("device"))), hex(&read(d.join("revision"))));
        let Some(maker) = pci::maker(v) else { continue }; // virtual machines and server management chips
        let found = pci::gpu(v, i);
        let bus = base(&d);
        let driver_name = Regex::new(r"Model:\s*(.+)").unwrap().captures(&read(root.join("proc/driver/nvidia/gpus").join(&bus).join("information"))).map(|c| c[1].trim().to_string());
        let listed = amd.lines().find_map(|l| { let mut p = l.splitn(3, ','); (v == 0x1002 && hex(p.next()?) == i && hex(p.next()?) == rev).then(|| p.next().map(|n| n.trim().to_string()))? });
        let name = driver_name.or(listed.clone()).or(found.name.clone()).unwrap_or_else(|| {
            notes.push(format!("The name of graphics device {v:04x}:{i:04x} is not known to this version. Choose the model below."));
            format!("{maker} graphics {v:04x}:{i:04x}")
        });
        if listed.is_none() && let Some(u) = &found.unsure { notes.push(format!("The graphics card could be any of: {u}. Correct it below if {name} is wrong.")); }
        let link = |a: &str, b: &str| super::link(num_word(&read(d.join(a))), read(d.join(b)).parse().ok());
        let mut extra = vec![];
        for (l, f) in [("VBIOS", "vbios_version"), ("Memory maker", "mem_info_vram_vendor")] { let t = read(d.join(f)); if !t.is_empty() { extra.push((l.to_string(), t)); } }
        out.push(Gpu { name, maker: maker.into(), code: found.code, vram_gb: num(d.join("mem_info_vram_total")).map(|b| (b / 1073741824.0).round()), ids: (v, i, rev), bus, link: link("current_link_speed", "current_link_width"), max_link: link("max_link_speed", "max_link_width"),
            driver: fs::read_link(d.join("driver")).map(|p| base(&p)).unwrap_or_default(), extra, ..Default::default() });
    }
    out
}
fn num_word(s: &str) -> Option<f64> { s.split_whitespace().next()?.parse().ok() }

// ---- drives ----
/// Follows a partition, LVM volume, encrypted volume or RAID down to the physical drive.
fn whole_disk(block: &Path) -> PathBuf {
    let mut b = fs::canonicalize(block).unwrap_or(block.into());
    for _ in 0..8 {
        if let Some(below) = list(b.join("slaves")).first() { b = fs::canonicalize(below).unwrap_or(below.clone()); }
        else if b.join("partition").exists() { b = b.parent().unwrap_or(&b).into(); }
        else { break; }
    }
    b
}
/// The drive the system runs from, and the folder it is mounted on
fn system_disk(root: &Path) -> (Option<String>, String) {
    let info = read(root.join("proc/self/mountinfo"));
    let mounts: HashMap<&str, (&str, &str)> = info.lines().filter_map(|l| { let (a, b) = l.split_once(" - ")?; let f: Vec<&str> = a.split(' ').collect(); Some((*f.get(4)?, (*f.get(2)?, b.split(' ').nth(1)?))) }).collect();
    for point in ["/", "/sysroot", "/var", "/home", "/boot"] { // image-based systems have no real drive behind "/"
        let Some((number, source)) = mounts.get(point) else { continue };
        let block = if number.starts_with("0:") { // btrfs hides the drive number, so use the device name
            let Some(_) = source.strip_prefix("/dev/") else { continue };
            root.join("sys/class/block").join(base(&fs::canonicalize(source).unwrap_or(PathBuf::from(source))))
        } else { root.join("sys/dev/block").join(number) };
        if block.exists() { return (Some(base(&whole_disk(&block))), point.into()); }
    }
    (None, "/".into())
}
fn disks(root: &Path, system: Option<&str>) -> Vec<Disk> {
    let mut out: Vec<Disk> = list(root.join("sys/block")).into_iter().filter_map(|d| {
        let n = base(&d);
        let size = num(d.join("size")).unwrap_or(0.0) * 512.0 / 1073741824.0;
        if size < 0.5 || ["loop", "ram", "zram", "dm-", "md", "sr", "fd", "nbd"].iter().any(|p| n.starts_with(p)) || !d.join("device").exists() { return None; }
        let (nvme, spin) = (n.starts_with("nvme"), read(d.join("queue/rotational")) == "1");
        let path = fs::canonicalize(&d).unwrap_or(d.clone()).to_string_lossy().into_owned();
        let bus = if nvme { "NVMe" } else if path.contains("/usb") { "USB" } else if path.contains("/ata") { "SATA" } else if n.starts_with("mmc") { "SD / eMMC" } else { "" };
        let ctrl = d.join("device");
        let mut extra = vec![];
        if nvme { let p = fs::canonicalize(ctrl.join("device")).unwrap_or_default(); if let Some(l) = super::link(num_word(&read(p.join("current_link_speed"))), read(p.join("current_link_width")).parse().ok()) { extra.push(("Connection".to_string(), l)); } }
        let temp = list(&ctrl).into_iter().chain(list(ctrl.join("hwmon"))).filter(|p| base(p).starts_with("hwmon")).find_map(|h| num(h.join("temp1_input"))).map(|t| t / 1000.0);
        let model = read(ctrl.join("model"));
        Some(Disk { model: if model.is_empty() { n.clone() } else { model }, media: if spin { "HDD" } else { "SSD" }.into(), bus: bus.into(), size_gb: size.round(), firmware: Some(read(ctrl.join("firmware_rev"))).filter(|x| !x.is_empty()).unwrap_or_else(|| read(ctrl.join("rev"))), system: system == Some(n.as_str()), temp, extra, ..Default::default() })
    }).collect();
    out.sort_by_key(|d| !d.system);
    out
}
fn space(p: &str) -> (f64, f64) {
    unsafe {
        let (mut s, c): (libc::statvfs, _) = (std::mem::zeroed(), std::ffi::CString::new(p).unwrap_or_default());
        if libc::statvfs(c.as_ptr(), &mut s) != 0 { return (0.0, 0.0); }
        let g = |n: u64| (n as f64 * s.f_frsize as f64 / 1073741824.0).round();
        (g(s.f_blocks as u64), g(s.f_bavail as u64))
    }
}

// ---- the rest ----
fn nets(root: &Path) -> Vec<Net> {
    list(root.join("sys/class/net")).into_iter().filter(|n| n.join("device").exists()).map(|n| {
        let d = n.join("device");
        let driver = fs::read_link(d.join("driver")).map(|p| base(&p)).unwrap_or_default();
        let wifi = n.join("wireless").exists() || n.join("phy80211").exists();
        Net { name: format!("{} ({driver})", base(&n)), kind: if wifi { "Wi-Fi" } else { "Ethernet" }.into(), up: read(n.join("operstate")) == "up", mbps: num(n.join("speed")).filter(|s| *s > 0.0) }
    }).collect()
}
fn battery(root: &Path) -> Option<Battery> {
    let b = list(root.join("sys/class/power_supply")).into_iter().find(|p| base(p).starts_with("BAT"))?;
    let pair = |a: &str, c: &str| num(b.join(a)).or_else(|| num(b.join(c)));
    let (full, new) = (pair("energy_full", "charge_full"), pair("energy_full_design", "charge_full_design"));
    Some(Battery { percent: num(b.join("capacity")), state: read(b.join("status")), health_pct: full.zip(new).filter(|x| x.1 > 0.0).map(|(f, n)| (100.0 * f / n).round()), cycles: num(b.join("cycle_count")).filter(|c| *c > 0.0) })
}
fn secure_boot(root: &Path) -> Option<bool> { let v = list(root.join("sys/firmware/efi/efivars")).into_iter().find(|p| base(p).starts_with("SecureBoot-"))?; fs::read(v).ok()?.get(4).map(|b| *b == 1) }

pub fn snapshot(root: &Path) -> Result<Snapshot, String> {
    let mut notes = vec![];
    let mut cpu = cpuid::detect();
    if cpu.max_mhz.is_none() { cpu.max_mhz = num(root.join("sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq")).map(|k| k / 1000.0); }
    let mem = read(root.join("proc/meminfo"));
    let kb = |k: &str| mem.lines().find_map(|l| l.strip_prefix(k)?.split_whitespace().next()?.parse::<f64>().ok());
    let release = read(root.join("etc/os-release"));
    let os = release.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map_or("Linux".into(), |v| v.trim_matches('"').to_string());
    let real = root == Path::new("/");
    let smbios = if real { firmware().cloned() } else { None }.unwrap_or_else(|| from_sysfs(root, &mut notes));
    let (system, point) = system_disk(root);
    let (total, free) = if real { space(&point) } else { (0.0, 0.0) };
    let (size, avail) = (kb("MemTotal:").unwrap_or(0.0), kb("MemAvailable:").unwrap_or(0.0));
    let lpc = list(root.join("sys/bus/pci/devices")).into_iter().find(|d| read(d.join("class")).starts_with("0x0601")).map(|d| (hex(&read(d.join("vendor"))), hex(&read(d.join("device")))));
    let screens = list(root.join("sys/class/drm")).into_iter().filter_map(|c| edid::parse(&fs::read(c.join("edid")).ok()?)).collect();
    Ok(Snapshot {
        host: read(root.join("proc/sys/kernel/hostname")), os, kernel: format!("Linux {}", read(root.join("proc/sys/kernel/osrelease"))), uptime_h: num_word(&read(root.join("proc/uptime"))).map(|s| s / 3600.0),
        laptop: super::is_laptop(smbios.chassis), cpu, gpus: graphics(root, &mut notes), disks: disks(root, system.as_deref()), volume: Some(Volume { letter: point, size_gb: total, free_gb: free }).filter(|v| v.size_gb > 0.0),
        total_gb: (size / 1048576.0).round(), used_pct: (size > 0.0).then(|| (100.0 * (1.0 - avail / size)).round()), smbios, lpc, nets: nets(root), screens, battery: battery(root), secure_boot: secure_boot(root),
        tpm: Some(read(root.join("sys/class/tpm/tpm0/tpm_version_major"))).filter(|v| !v.is_empty()).map(|v| format!("{v}.0")), notes })
}

// ---- live values ----
#[derive(Default)]
pub struct Reader { cpu: Vec<(u64, u64)>, disks: HashMap<String, (u64, Option<std::time::Instant>)>, gpus: Option<Vec<(String, String)>> }
fn times() -> Vec<(u64, u64)> {
    read("/proc/stat").lines().take_while(|l| l.starts_with("cpu")).filter_map(|l| { let v: Vec<u64> = l.split_whitespace().skip(1).take(8).filter_map(|x| x.parse().ok()).collect(); let all: u64 = v.iter().sum(); Some((all - v.get(3)? - v.get(4)?, all)) }).collect()
}
impl Reader {
    pub fn sample(&mut self) -> Basic {
        let mut b = Basic::default();
        let new = times();
        let share: Vec<Option<f64>> = new.iter().enumerate().map(|(i, n)| self.cpu.get(i).filter(|o| n.1 > o.1).map(|o| 100.0 * n.0.saturating_sub(o.0) as f64 / (n.1 - o.1) as f64)).collect();
        self.cpu = new;
        b.load = share.first().copied().flatten();
        let cpus = cpuid::allowed();
        b.cores = cpus.iter().map(|i| Core { load: share.get(i + 1).copied().flatten(), mhz: num(format!("/sys/devices/system/cpu/cpu{i}/cpufreq/scaling_cur_freq")).map(|k| k / 1000.0), temp: None }).collect();
        let m = read("/proc/meminfo");
        let k = |k: &str| m.lines().find_map(|l| l.strip_prefix(k)?.split_whitespace().next()?.parse::<f64>().ok());
        b.ram_used = k("MemAvailable:").zip(k("MemTotal:")).map(|(a, t)| 100.0 * (1.0 - a / t));
        self.sensors(&mut b, &cpus);
        let events: Vec<f64> = cpus.iter().filter_map(|i| num(format!("/sys/devices/system/cpu/cpu{i}/thermal_throttle/core_throttle_count"))).collect();
        if !events.is_empty() { b.throttle_events = Some(events.iter().sum::<f64>() as u64); }
        for d in list("/sys/block").into_iter().filter(|d| d.join("device").exists()) {
            let Some(ms) = read(d.join("stat")).split_whitespace().nth(9).and_then(|v| v.parse::<u64>().ok()) else { continue };
            let n = base(&d);
            let old = self.disks.insert(n.clone(), (ms, Some(std::time::Instant::now())));
            if let Some((was, Some(t))) = old { b.busy.push((n, (100.0 * ms.saturating_sub(was) as f64 / t.elapsed().as_millis().max(1) as f64).min(100.0))); }
        }
        let gpus = self.gpus.get_or_insert_with(|| graphics(Path::new("/"), &mut vec![]).into_iter().map(|g| (g.bus, g.name)).collect());
        b.gpus = gpus.iter().map(|(bus, name)| gpu_now(bus, name)).collect();
        b
    }
    /// Everything the kernel's sensor drivers offer
    fn sensors(&self, b: &mut Basic, cpus: &[usize]) {
        for h in list("/sys/class/hwmon") {
            let chip = read(h.join("name"));
            let title = match chip.as_str() { "coretemp" | "k10temp" | "zenpower" => "Processor".into(), "nvme" | "drivetemp" => read(h.join("device/model")), "acpitz" => "Board (ACPI)".into(), _ => chip.clone() };
            for f in list(&h) {
                let n = base(&f);
                let Some((what, "input")) = n.split_once('_') else { continue };
                let Some(v) = num(&f) else { continue };
                let label = Some(read(h.join(format!("{what}_label")))).filter(|l| !l.is_empty()).unwrap_or_else(|| what.replace("temp", "Temperature ").replace("fan", "Fan ").replace("in", "Voltage "));
                let (value, unit) = if what.starts_with("temp") { (v / 1000.0, "°C") } else if what.starts_with("fan") { (v, "rpm") } else if what.starts_with("in") { (v / 1000.0, "V") } else if what.starts_with("power") { (v / 1e6, "W") } else { continue };
                if unit == "°C" && !(1.0..150.0).contains(&value) { continue; }
                match (chip.as_str(), unit) {
                    ("coretemp", "°C") => {
                        if label.starts_with("Package") || b.temp.is_none() { b.temp = Some(value); b.temp_source = "processor"; b.temp_limit = num(h.join(format!("{what}_crit"))).map(|v| v / 1000.0); }
                        if let Some(id) = label.strip_prefix("Core ") { for (c, i) in b.cores.iter_mut().zip(cpus) { if read(format!("/sys/devices/system/cpu/cpu{i}/topology/core_id")) == id { c.temp = Some(value); } } }
                    }
                    ("k10temp" | "zenpower", "°C") if label == "Tctl" || b.temp.is_none() => { b.temp = Some(value); b.temp_source = "processor"; }
                    ("nvme" | "drivetemp", "°C") if what == "temp1" => b.drives.push((title.clone(), value)),
                    _ => {}
                }
                b.extra.push(Extra { group: title.clone(), label, value, unit });
            }
        }
        if b.temp.is_none() && let Some(z) = list("/sys/class/thermal").into_iter().filter(|z| read(z.join("type")).contains("x86_pkg_temp")).find_map(|z| num(z.join("temp"))) { b.temp = Some(z / 1000.0); b.temp_source = "processor"; }
        if b.temp.is_none() && let Some(e) = b.extra.iter().find(|e| e.unit == "°C" && e.group.starts_with("Board")) { b.temp = Some(e.value); b.temp_source = "board sensor"; }
    }
}
/// AMD and Intel graphics; NVIDIA values come from its own library
fn gpu_now(bus: &str, name: &str) -> GpuNow {
    let d = Path::new("/sys/bus/pci/devices").join(bus);
    let star = |f: &str| read(d.join(f)).lines().find(|l| l.ends_with('*')).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.to_lowercase().trim_end_matches("mhz").parse::<f64>().ok());
    let hw = list(d.join("hwmon")).into_iter().next();
    let h = |f: &str, k: f64| hw.as_ref().and_then(|p| num(p.join(f))).map(|v| v / k);
    GpuNow { bus: bus.into(), name: name.into(), temp: h("temp1_input", 1000.0), hot: h("temp2_input", 1000.0), load: num(d.join("gpu_busy_percent")), core_mhz: star("pp_dpm_sclk").or_else(|| list(d.join("drm")).into_iter().find_map(|c| num(c.join("gt_cur_freq_mhz")))), mem_mhz: star("pp_dpm_mclk"),
        used_mb: num(d.join("mem_info_vram_used")).map(|b| b / 1048576.0), total_mb: num(d.join("mem_info_vram_total")).map(|b| b / 1048576.0), watts: h("power1_average", 1e6).or_else(|| h("power1_input", 1e6)), fan: h("fan1_input", 1.0).map(|v| format!("{v:.0} rpm")), limit: None }
}

// ---- drive health and the system log ----
/// SMART values through udisks, which every desktop has and which needs no root: model -> (label, value)
pub fn drive_health() -> HashMap<String, Vec<(String, f64)>> {
    let Some(v) = run("busctl", &["--json=short", "call", "org.freedesktop.UDisks2", "/org/freedesktop/UDisks2", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects"]).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) else { return HashMap::new() };
    parse_udisks(&v)
}
pub fn parse_udisks(v: &serde_json::Value) -> HashMap<String, Vec<(String, f64)>> {
    v["data"][0].as_object().into_iter().flatten().filter_map(|(_, o)| {
        let model = o["org.freedesktop.UDisks2.Drive"]["Model"]["data"].as_str()?.to_string();
        let mut out = vec![];
        let (ata, nvme) = (&o["org.freedesktop.UDisks2.Drive.Ata"], &o["org.freedesktop.UDisks2.NVMe.Controller"]);
        let mut add = |label: &str, x: &serde_json::Value, f: &dyn Fn(f64) -> f64| { let x = &x["data"]; if let Some(n) = x.as_f64().or_else(|| x.as_bool().map(|b| f64::from(u8::from(b)))) { out.push((label.to_string(), f(n))); } };
        if ata["SmartUpdated"]["data"].as_f64().unwrap_or(0.0) > 0.0 { add("failing", &ata["SmartFailing"], &|n| n); add("bad sectors", &ata["SmartNumBadSectors"], &|n| n); add("hours", &ata["SmartPowerOnSeconds"], &|n| n / 3600.0); add("temp", &ata["SmartTemperature"], &|n| if n > 0.0 { n - 273.15 } else { -1.0 }); }
        if nvme["SmartUpdated"]["data"].as_f64().unwrap_or(0.0) > 0.0 { out.push(("failing".into(), f64::from(u8::from(nvme["SmartCriticalWarning"]["data"].as_array().is_some_and(|a| !a.is_empty()))))); let mut add = |label: &str, x: &serde_json::Value| if let Some(n) = x["data"].as_f64() { out.push((label.to_string(), n)); }; add("hours", &nvme["SmartPowerOnHours"]); }
        (!out.is_empty()).then_some((model, out))
    }).collect()
}
/// Runs a system tool, for at most 20 seconds
fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let mut c = std::process::Command::new("timeout");
    let o = c.arg("20").arg(cmd).args(args).stderr(std::process::Stdio::null()).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}
/// Counts serious entries of the last 30 days in the kernel log. None = this user may not read it.
pub fn events() -> Option<Vec<super::Event>> {
    let log = run("journalctl", &["-k", "--since", "-30d", "-o", "short-iso", "--no-pager", "-q"]).filter(|t| t.lines().count() > 20)?;
    Some(count_events(&log))
}
pub fn count_events(log: &str) -> Vec<super::Event> {
    use super::EventKind::*;
    let kinds = [(Hardware, r"(?i)\[Hardware Error\]|mce: .*error|machine check"), (Drive, r"(?i)I/O error|critical medium error|failed command:|exception Emask|nvme\S*: (I/O|controller is down)|EXT4-fs error|BTRFS error|XFS .*corruption"), (Graphics, r"(?i)GPU HANG|NVRM: Xid|amdgpu.*(ring .* timeout|GPU reset)"), (Memory, r"(?i)EDAC .*\bC?E\b|memory error|hardware memory corruption")];
    kinds.into_iter().map(|(kind, re)| { let r = Regex::new(re).unwrap(); let hits: Vec<&str> = log.lines().filter(|l| r.is_match(l)).collect(); super::Event { kind, count: hits.len(), last: hits.last().and_then(|l| l.get(..16)).unwrap_or("").replace('T', " "), text: hits.last().map(|l| l.chars().skip(26).take(160).collect()).unwrap_or_default() } }).collect()
}
/// Devices without a working driver cannot be listed reliably on Linux
pub fn problem_devices() -> Option<Vec<(String, u32)>> { None }
pub fn open_page(url: &str) { let _ = std::process::Command::new("xdg-open").arg(url).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn(); }
