//! Everything the processor says about itself through the CPUID instruction. Needs no rights.
use std::arch::x86_64::{__cpuid_count, _rdtsc, CpuidResult};
use std::collections::BTreeMap;
use std::time::Instant;

pub fn leaf(l: u32, sub: u32) -> CpuidResult {
    let max = __cpuid_count(l & 0x8000_0000, 0).eax;
    if l > max { return CpuidResult { eax: 0, ebx: 0, ecx: 0, edx: 0 }; }
    __cpuid_count(l, sub)
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cache { pub level: u32, pub kind: &'static str, pub kb: u32, pub ways: u32, pub sets: u32, pub line: u32, pub shared_by: u32 }

#[derive(Clone, Debug, Default)]
pub struct Cpu {
    pub vendor: String, pub name: String, pub family: u32, pub model: u32, pub stepping: u32, pub signature: u32,
    pub cores: usize, pub threads: usize, pub p_cores: usize, pub e_cores: usize,
    /// kind of core ("P", "E" or "") -> its caches, with how many copies of each exist
    pub caches: Vec<(String, Cache, usize)>,
    pub features: Vec<&'static str>, pub hypervisor: bool, pub virtualization: bool,
    pub base_mhz: Option<f64>, pub max_mhz: Option<f64>, pub bus_mhz: Option<f64>,
}

/// Cores this program may use, in order.
pub fn allowed() -> Vec<usize> {
    #[cfg(unix)]
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        if libc::sched_getaffinity(0, size_of::<libc::cpu_set_t>(), &mut set) == 0 { return (0..libc::CPU_SETSIZE as usize).filter(|i| libc::CPU_ISSET(*i, &set)).collect(); }
    }
    (0..std::thread::available_parallelism().map_or(1, |n| n.get())).collect()
}
/// Keeps the current thread on one logical processor.
pub fn pin(cpu: usize) -> bool {
    #[cfg(unix)]
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        libc::CPU_SET(cpu, &mut set);
        libc::sched_setaffinity(0, size_of::<libc::cpu_set_t>(), &set) == 0
    }
    #[cfg(windows)]
    unsafe { cpu < 64 && windows_sys::Win32::System::Threading::SetThreadAffinityMask(windows_sys::Win32::System::Threading::GetCurrentThread(), 1usize << cpu) != 0 }
}

fn text(regs: &[u32]) -> String { regs.iter().flat_map(|r| r.to_le_bytes()).take_while(|b| *b != 0).map(|b| b as char).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ") }
fn bits(v: u32, hi: u32, lo: u32) -> u32 { (v >> lo) & ((1u64 << (hi - lo + 1)) - 1) as u32 }

fn read_caches(amd: bool) -> Vec<Cache> {
    let l = if amd && leaf(0x8000_0001, 0).ecx >> 22 & 1 == 1 { 0x8000_001D } else { 4 };
    (0..8).map_while(|i| {
        let r = leaf(l, i);
        let kind = match r.eax & 0x1F { 1 => "Data", 2 => "Instruction", 3 => "Unified", _ => return None };
        let (ways, parts, line, sets) = (bits(r.ebx, 31, 22) + 1, bits(r.ebx, 21, 12) + 1, bits(r.ebx, 11, 0) + 1, r.ecx + 1);
        Some(Cache { level: bits(r.eax, 7, 5), kind, kb: ways * parts * line * sets / 1024, ways, sets, line, shared_by: bits(r.eax, 25, 14) + 1 })
    }).collect()
}

struct Logical { apic: u32, smt_shift: u32, core_kind: &'static str, caches: Vec<Cache> }
fn logical(amd: bool) -> Logical {
    let b = leaf(0xB, 0);
    let (apic, smt_shift) = if b.ebx != 0 { (b.edx, b.eax & 0x1F) } else { (leaf(1, 0).ebx >> 24, u32::from(leaf(1, 0).edx >> 28 & 1 == 1 && !amd)) };
    let hybrid = leaf(7, 0).edx >> 15 & 1 == 1;
    let core_kind = match (hybrid, leaf(0x1A, 0).eax >> 24) { (true, 0x40) => "P", (true, 0x20) => "E", _ => "" };
    Logical { apic, smt_shift, core_kind, caches: read_caches(amd) }
}

pub fn detect() -> Cpu {
    let v = leaf(0, 0);
    let vendor = text(&[v.ebx, v.edx, v.ecx]);
    let amd = vendor == "AuthenticAMD" || vendor == "HygonGenuine";
    let one = leaf(1, 0);
    let (f, m) = (bits(one.eax, 11, 8), bits(one.eax, 7, 4));
    let family = if f == 15 { f + bits(one.eax, 27, 20) } else { f };
    let model = if f == 6 || f == 15 { m + (bits(one.eax, 19, 16) << 4) } else { m };
    let brand: Vec<u32> = (0..3).flat_map(|i| { let r = leaf(0x8000_0002 + i, 0); [r.eax, r.ebx, r.ecx, r.edx] }).collect();

    // Visit every logical processor: on hybrid chips each kind of core answers differently
    let all: Vec<Logical> = std::thread::spawn(move || allowed().into_iter().filter(|c| pin(*c)).map(|_| logical(amd)).collect()).join().unwrap_or_default();
    let mut cores: BTreeMap<u32, &'static str> = BTreeMap::new();
    let mut copies: BTreeMap<(String, Cache), std::collections::BTreeSet<u32>> = BTreeMap::new();
    for l in &all {
        cores.insert(l.apic >> l.smt_shift, l.core_kind);
        for c in &l.caches {
            let shift = c.shared_by.next_power_of_two().trailing_zeros();
            let owner = if c.level >= 3 { "" } else { l.core_kind };
            copies.entry((owner.into(), c.clone())).or_default().insert(l.apic >> shift);
        }
    }
    let leaf16 = leaf(0x16, 0);
    let mhz = |x: u32| (x & 0xFFFF > 0).then_some(f64::from(x & 0xFFFF));
    let caches = copies.into_iter().map(|((k, c), ids)| (k, c, ids.len())).collect::<Vec<_>>();
    Cpu {
        name: text(&brand), family, model, stepping: one.eax & 0xF, signature: one.eax, threads: all.len(), cores: cores.len(),
        p_cores: cores.values().filter(|k| **k == "P").count(), e_cores: cores.values().filter(|k| **k == "E").count(), caches, features: features(amd),
        hypervisor: one.ecx >> 31 & 1 == 1, virtualization: if amd { leaf(0x8000_0001, 0).ecx >> 2 & 1 == 1 } else { one.ecx >> 5 & 1 == 1 },
        base_mhz: mhz(leaf16.eax), max_mhz: mhz(leaf16.ebx), bus_mhz: mhz(leaf16.ecx), vendor,
    }
}

fn features(amd: bool) -> Vec<&'static str> {
    let (a, b, b1, e) = (leaf(1, 0), leaf(7, 0), leaf(7, 1), leaf(0x8000_0001, 0));
    let on = |r: u32, bit: u32| r >> bit & 1 == 1;
    [("MMX", on(a.edx, 23)), ("SSE", on(a.edx, 25)), ("SSE2", on(a.edx, 26)), ("SSE3", on(a.ecx, 0)), ("SSSE3", on(a.ecx, 9)), ("SSE4.1", on(a.ecx, 19)), ("SSE4.2", on(a.ecx, 20)), ("SSE4a", amd && on(e.ecx, 6)),
     ("x86-64", on(e.edx, 29)), (if amd { "AMD-V" } else { "VT-x" }, if amd { on(e.ecx, 2) } else { on(a.ecx, 5) }), ("AES", on(a.ecx, 25)), ("AVX", on(a.ecx, 28)), ("AVX2", on(b.ebx, 5)), ("FMA3", on(a.ecx, 12)), ("BMI2", on(b.ebx, 8)), ("SHA", on(b.ebx, 29)),
     ("AVX-512F", on(b.ebx, 16)), ("AVX-512 VNNI", on(b.ecx, 11)), ("AVX-VNNI", on(b1.eax, 4)), ("AMX", on(b.edx, 24))].into_iter().filter(|x| x.1).map(|x| x.0).collect()
}

/// Rated clock, from the time stamp counter, which runs at a fixed rate on every processor since 2008.
pub fn tsc_mhz() -> f64 {
    let (t, a) = (Instant::now(), unsafe { _rdtsc() });
    std::thread::sleep(std::time::Duration::from_millis(60));
    let b = unsafe { _rdtsc() };
    (b.wrapping_sub(a)) as f64 / t.elapsed().as_secs_f64() / 1e6
}
/// True clock of the current core: times a chain of additions that takes exactly one cycle each.
pub fn measured_mhz(ms: u64) -> f64 {
    let run = |n: u64| unsafe {
        std::arch::asm!("2:", "add {a}, {b}", "add {b}, {a}", "add {a}, {b}", "add {b}, {a}", "add {a}, {b}", "add {b}, {a}", "add {a}, {b}", "add {b}, {a}", "add {a}, {b}", "add {b}, {a}", "add {a}, {b}", "add {b}, {a}", "add {a}, {b}", "add {b}, {a}", "add {a}, {b}", "add {b}, {a}",
            "dec {n}", "jnz 2b", a = inout(reg) 1u64 => _, b = inout(reg) 3u64 => _, n = inout(reg) n => _, options(nomem, nostack));
    };
    let (mut best, end) = (0f64, Instant::now() + std::time::Duration::from_millis(ms));
    loop { // the fastest slice is the one no other program interrupted
        let t = Instant::now();
        run(6_000);
        best = best.max(96_000.0 / t.elapsed().as_secs_f64() / 1e6);
        if Instant::now() >= end { return best; }
    }
}
