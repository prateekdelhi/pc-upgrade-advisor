// A window program on Windows: no black console behind it
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
mod advisor;
mod bench;
mod core;
mod db;
mod gpu_worker;
mod health;
mod hw;
mod load;
mod models;
#[cfg(test)] mod tests;
mod ui;
use std::time::Duration;

const HELP: &str = "PC Upgrade Advisor

  pc-advisor                     open the window
  pc-advisor --check             read and judge all hardware, print the result
  pc-advisor --live              print temperatures, load and clocks once
  pc-advisor --load KIND [SEC]   load test: cpu, heat, cores, memory, gpu, vram, power
  pc-advisor --speed             measure processor, memory, drive and graphics
  pc-advisor --report            print all hardware details
  pc-advisor --board [NAME]      show what this motherboard, or any other, supports
  pc-advisor --scan [FILE]       save a scan (default scan.json) to open on another PC

Settings (environment variables): DB_PATH, PART_TYPES";

/// Opens the stored data; used by the window and by the command line
pub fn open_core(monitor: hw::sensors::Monitor) -> Result<core::Core, String> {
    let path = std::env::var_os("DB_PATH").map(Into::into).unwrap_or_else(|| hw::data_folder().join("advisor.db"));
    let types = std::env::var_os("PART_TYPES").map(Into::into).unwrap_or_else(|| path.with_file_name("part-types.json"));
    models::load_categories(std::fs::read_to_string(types).ok().as_deref())?;
    let db = db::Db::open(&path).map_err(|e| format!("Cannot open {}: {e}", path.display()))?;
    core::Core::new(db, monitor).map_err(|e| e.to_string())
}
fn print_live() {
    let s = hw::sensors::once();
    let v = |o: Option<f64>, unit: &str| o.map_or("not available".into(), |v| format!("{v:.0} {unit}"));
    println!("Processor    {} ({:.0}% load, {}{}{})", v(s.temp, "°C"), s.load, v(s.mhz, "MHz"), s.volts.map_or(String::new(), |x| format!(", {x:.3} V")), s.watts.map_or(String::new(), |x| format!(", {x:.0} W")));
    for g in &s.gpus { println!("Graphics     {} ({} load) {}", v(g.temp, "°C"), v(g.load, "%"), g.name); }
    println!("Memory       {} in use", v(s.ram_used, "%"));
    for (n, t) in &s.drives { println!("Drive        {t:.0} °C {n}"); }
    if s.temp.is_none() { println!("{}", hw::deep::get().status); }
}
fn command(args: &[String]) -> Result<(), String> {
    let wait = || { let m = hw::sensors::Monitor::start(|| {}); std::thread::sleep(Duration::from_millis(1700)); m };
    match args[0].as_str() {
        "--help" | "-h" | "/?" => println!("{HELP}"),
        "--version" => println!("{}", env!("CARGO_PKG_VERSION")),
        "--live" => print_live(),
        "--report" => print!("{}", hw::report(&hw::sheet(&hw::snapshot()?))),
        "--scan" => { let f = args.get(1).map_or("scan.json", String::as_str); std::fs::write(f, serde_json::to_string_pretty(&hw::scan(&hw::snapshot()?)).unwrap()).map_err(|e| format!("{f}: {e}"))?; println!("Saved {f}"); }
        "--check" => {
            let r = open_core(wait())?.results()?;
            println!("{}\n", health::headline(&r.checks).1);
            for c in &r.checks { println!("[{:>7}] {:<11} {}: {}{}", c.state.id(), c.part, c.name, c.value, if c.advice.is_empty() { String::new() } else { format!("\n{:22}{}", "", c.advice) }); }
            for x in &r.ratings { println!("{:<11} {} ({:.0} of 100)  {}", x.part, x.word, x.points, x.facts.join("; ")); }
        }
        "--board" => {
            let c = open_core(hw::sensors::Monitor::start(|| {}))?;
            let id = c.scan().map_err(|e| e.to_string())?;
            let v = c.board(id, &args[1..].join(" ")).map_err(|e| e.to_string())?;
            let _ = c.delete_scan(id);
            let t = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
            println!("{} ({}, socket {})", t(&v["name"]), v["chipset"].as_str().unwrap_or("chipset not known"), v["socket"].as_str().unwrap_or("not known"));
            for g in v["gens"].as_array().into_iter().flatten() { println!("  {}: {}", t(&g["name"]), t(&g["text"])); }
            for (k, name) in [("ram", "Memory"), ("drives", "Drives"), ("cards", "Graphics"), ("rest", "Other")] { println!("{name}"); for r in v[k].as_array().into_iter().flatten() { println!("  {}: {}{}", t(&r[0]), t(&r[1]), if t(&r[2]).is_empty() { String::new() } else { format!(" ({})", t(&r[2])) }); } }
            for x in v["tips"].as_array().into_iter().flatten() { println!("* {}", t(x)); }
            println!("Processors"); for x in v["cpus"].as_array().into_iter().flatten() { println!("  [{}] {}{}", t(&x["state"]), t(&x["name"]), if x["yours"] == true { "  <- yours" } else { "" }); }
        }
        "--load" => {
            let Some(kind) = args.get(1).and_then(|k| load::Kind::from_id(k)) else { return Err("Name a test: cpu, heat, cores, memory, gpu, vram or power".into()) };
            let m = wait();
            let plan = load::Plan { vram_mb: core::vram_to_test(m.last().as_ref()), ..load::Plan::new(kind, args.get(2).and_then(|s| s.parse().ok()).unwrap_or(60).clamp(1, 86_400)) };
            println!("{}, {} seconds...", kind.name(), plan.seconds);
            println!("{:#}", load::Tester::default().run(&plan, &m));
        }
        "--speed" => { let stop = Default::default(); let v = bench::measure(&bench::Progress { stop: &stop, tell: &|_, s| println!("{s}") }, &hw::data_folder(), true); println!("{:#}", v.unwrap_or_default()); }
        o => return Err(format!("Unknown option {o}\n\n{HELP}")),
    }
    Ok(())
}
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--gpu-worker") { std::process::exit(gpu_worker::run(&args[1..])); }
    // Privileged files are opened first; after that root rights are given up
    #[cfg(unix)] { hw::linux::firmware(); hw::deep::get(); hw::linux::drop_root(); }
    if args.first().is_some_and(|a| a != "--wait") {
        #[cfg(windows)] hw::win::attach_terminal();
        if let Err(e) = command(&args) { eprintln!("{e}"); std::process::exit(1); }
        return;
    }
    if !args.is_empty() { std::thread::sleep(Duration::from_millis(1200)); } // started again as administrator: let the first copy close
    if let Err(e) = ui::run() {
        eprintln!("{e}");
        #[cfg(windows)] hw::win::message(&format!("{e}\n\nIf this mentions OpenGL, install the driver of your graphics card. Without a window you can still run: pc-advisor --check"));
        std::process::exit(1);
    }
}
