//! Overview, Health check and Performance.
use super::{Common, kit::{self, *}, s};
use crate::{health::{self, PARTS, State}, load::Kind, models::plain};
use eframe::egui::{self, RichText, Ui, vec2};
use serde_json::Value;

/// Progress of a check that runs in the background, on every page that can start one
fn progress(ui: &mut Ui, c: &mut Common) {
    let (j, p) = (c.core.job(), pal(ui));
    if j.running {
        card(ui, |ui| {
            ui.horizontal(|ui| { ui.label(kit::bold(&j.title, 16.0)); ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| if ui.button("Stop").clicked() { c.core.stop(); }); });
            dim(ui, &j.step);
            let t = c.core.tester.status();
            let inner = if t.running && t.total > 0.0 { t.seconds / t.total * 0.2 } else { 0.0 };
            let w = ui.available_width();
            bar(ui, (j.done + inner).min(0.99) as f32, p.acc, w, 8.0);
        });
        ui.add_space(4.0);
    } else if !j.error.is_empty() && j.error != "Stopped" { notice(ui, p.bad, &j.error); }
}
pub fn overview(ui: &mut Ui, c: &mut Common) {
    let p = pal(ui);
    let now = c.now.clone();
    let r = c.results.value.clone();
    match &r {
        Some(r) => { let (st, t) = health::headline(&r.checks); let tested = r.tests.iter().any(|t| t.2["state"] != "unknown"); let t = if st == State::Ok && !tested { "No problems found so far".into() } else { t }; ui.label(kit::bold(t, 27.0).color(if st == State::Ok { p.ink } else { p.state(st) })); let unknown = r.checks.iter().filter(|c| c.state == State::Unknown).count(); dim(ui, format!("{}{} checks done{}.", if r.name.is_empty() { String::new() } else { format!("{}. ", r.name) }, r.checks.len() - unknown, if unknown > 0 { format!(", {unknown} still open") } else { String::new() })); }
        None if !c.results.error.is_empty() => notice(ui, p.bad, &c.results.error.clone()),
        None => { ui.label(kit::bold("Reading the hardware…", 27.0)); dim(ui, "This takes a few seconds."); }
    }
    ui.add_space(8.0);
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            dial(ui, now.temp, 110.0, Some(now.temp_limit), &c.prefs.temp(now.temp), "CPU temperature", now.temp.map_or(p.mut_, |t| if t >= now.temp_limit - 18.0 { p.heat(t, now.temp_limit) } else { p.acc }));
            dial(ui, Some(now.load), 100.0, None, &format!("{:.0}%", now.load), "CPU load", p.acc);
            if let Some(g) = now.gpu() {
                dial(ui, g.temp, 110.0, Some(92.0), &c.prefs.temp(g.temp), "GPU temperature", g.temp.map_or(p.mut_, |t| if t >= 74.0 { p.heat(t, 92.0) } else { p.lines[1] }));
                dial(ui, g.load, 100.0, None, &g.load.map_or("–".into(), |l| format!("{l:.0}%")), "GPU load", p.lines[1]);
            }
            dial(ui, now.ram_used, 100.0, None, &now.ram_used.map_or("–".into(), |l| format!("{l:.0}%")), "Memory in use", p.lines[2]);
        });
        if now.at > 0.0 && now.temp.is_none() { notice(ui, p.acc, &format!("CPU temperature is not available yet. {}", if cfg!(windows) { "Windows needs a small free driver for it: open Settings and follow the 3 steps." } else { "This kernel has no sensor driver for the processor, or the PC is a virtual machine." })); }
        else if now.temp_source == "board sensor" { small(ui, "The CPU temperature comes from a sensor on the board and can differ by several degrees. Settings shows how to read the processor itself."); }
    });
    progress(ui, c);
    if !c.core.busy() { ui.horizontal_wrapped(|ui| { if main_button(ui, r.is_some(), "Check everything") { c.core.full_check(60, c.prefs.stop_at, true); } }); small(ui, "Speed of every part, then 1 minute of load each on processor, memory, graphics and graphics memory. About 5 minutes. Save your work first."); }
    let Some(r) = r else { return };
    ui.add_space(6.0);
    columns(ui, 330.0, PARTS.iter().filter(|x| health::worst(&r.checks, x).is_some()).count(), |ui, i| {
        let part = PARTS.iter().filter(|x| health::worst(&r.checks, x).is_some()).nth(i).unwrap();
        let st = health::worst(&r.checks, part).unwrap();
        card(ui, |ui| {
            ui.horizontal(|ui| { ui.label(kit::bold(*part, 16.0)); ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| chip(ui, p.state(st), state_word(st))); });
            if let Some(x) = r.ratings.iter().find(|x| x.part == *part) { small(ui, &x.name); ui.horizontal(|ui| { let w = ui.available_width() - 90.0; bar(ui, x.points as f32 / 100.0, p.acc, w, 8.0); ui.label(kit::bold(x.word, 13.5)); }); }
            else if matches!(*part, "Memory" | "Drives") { small(ui, "Speed not measured yet"); }
            let worst: Vec<_> = r.checks.iter().filter(|c| c.part == *part && c.state >= State::Warn).take(2).collect();
            for c in &worst { ui.label(RichText::new(format!("{}: {}", c.name, c.value)).color(p.state(c.state))); }
            if worst.is_empty() && st == State::Unknown { dim(ui, "Not checked yet"); } else if worst.is_empty() { let n = r.checks.iter().filter(|c| c.part == *part && matches!(c.state, State::Ok | State::Note)).count(); dim(ui, format!("{n} check{} fine", if n == 1 { "" } else { "s" })); }
        });
    });
    save_line(ui, c);
}
fn save_line(ui: &mut Ui, c: &mut Common) {
    ui.add_space(8.0);
    ui.horizontal(|ui| { if ui.button("Save full report").clicked() { let r = c.core.save_report(); if let Some(f) = c.answer(ui, r) { c.say(ui, format!("Saved {}", f.display()), false); crate::hw::open_page(&f.to_string_lossy()); } } small(ui, "Hardware, health, speed and test results in one text file."); });
}
pub fn health(ui: &mut Ui, c: &mut Common) {
    let p = pal(ui);
    title(ui, "Health check", "What every part reports about itself, what the system has logged, and the results of your tests.");
    progress(ui, c);
    ui.horizontal(|ui| {
        if main_button(ui, !c.results.loading(), if c.results.loading() { "Checking…" } else { "Check again" }) { c.refresh += 1; }
        if !c.core.busy() && ui.button("Deep check with load tests (5 minutes)").clicked() { c.core.full_check(60, c.prefs.stop_at, true); }
    });
    let Some(r) = c.results.value.clone() else { if !c.results.error.is_empty() { notice(ui, p.bad, &c.results.error); } return };
    ui.add_space(4.0);
    for part in PARTS {
        let mut list: Vec<_> = r.checks.iter().filter(|c| c.part == part).collect();
        if list.is_empty() { continue; }
        list.sort_by_key(|c| std::cmp::Reverse(c.state));
        card(ui, |ui| {
            ui.label(kit::bold(part, 17.0));
            let w = ui.available_width();
            for (i, x) in list.iter().enumerate() {
                if i > 0 { ui.separator(); }
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(vec2(96.0, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| { ui.set_min_width(96.0); chip(ui, p.state(x.state), state_word(x.state)); });
                    ui.vertical(|ui| { ui.set_width((w * 0.28).max(130.0)); ui.label(&x.name); });
                    ui.vertical(|ui| { ui.set_width((w * 0.72 - 130.0).max(150.0)); ui.label(&x.value); if !x.advice.is_empty() { dim(ui, &x.advice); } });
                });
            }
        });
    }
    save_line(ui, c);
}
pub fn speed(ui: &mut Ui, c: &mut Common) {
    let p = pal(ui);
    title(ui, "Performance", "How fast each part is. A current mid-range part reaches 70 of 100.");
    progress(ui, c);
    if !c.core.busy() { if main_button(ui, true, "Measure speed") { c.core.measure(true); } small(ui, "Takes about 35 seconds. Close other programs first. A 1 GB test file is written and deleted."); }
    let Some(r) = c.results.value.clone() else { return };
    ui.add_space(4.0);
    for x in &r.ratings {
        card(ui, |ui| {
            ui.horizontal(|ui| { ui.label(kit::bold(x.part, 16.0)); dim(ui, &x.name); ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { ui.label(RichText::new(format!("{:.0}", x.points)).font(egui::FontId::monospace(20.0))); ui.label(kit::bold(x.word, 15.0)); }); });
            let w = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(vec2(w, 14.0), egui::Sense::hover());
            let line = egui::Rect::from_min_size(rect.min + vec2(0.0, 3.0), vec2(w, 8.0));
            ui.painter().rect_filled(line, 4.0, p.line);
            ui.painter().rect_filled(egui::Rect::from_min_size(line.min, vec2((w * x.points as f32 / 100.0).max(8.0), 8.0)), 4.0, p.acc);
            ui.painter().line_segment([rect.left_top() + vec2(w * 0.7, 0.0), rect.left_bottom() + vec2(w * 0.7, 0.0)], egui::Stroke::new(2.0, p.mut_));
            for f in &x.facts { dim(ui, f); }
        });
    }
    if r.speed.is_none() { dim(ui, "Memory and drive appear here after the first measurement."); return; }
    let list: Vec<_> = r.speeds.iter().collect();
    let (new, old) = (&list[0].2, list.get(1).map(|x| &x.2));
    card(ui, |ui| {
        ui.label(kit::bold("Latest measurement", 16.0));
        let mut rows = vec![];
        let mut add = |name: &str, unit: &str, f: &dyn Fn(&Value) -> Option<f64>, less_is_better: bool| if let Some(a) = f(new) {
            let b = old.and_then(f).filter(|b| *b > 0.0);
            rows.push(vec![name.to_string(), format!("{}{unit}", plain(a)), b.map_or(String::new(), |b| format!("{}{unit}", plain(b))), b.map_or(String::new(), |b| kit::gain(if less_is_better { b / a - 1.0 } else { a / b - 1.0 }))]);
        };
        add("One thread", " points", &|v| v["single"].as_f64(), false); add("All threads", " points", &|v| v["multi"].as_f64(), false);
        for i in 0..4 { let n = crate::bench::TESTS[i]; add(&format!("{n}, one thread"), "", &|v| v["tests"][i][1].as_f64(), false); add(&format!("{n}, all threads"), "", &|v| v["tests"][i][2].as_f64(), false); }
        add("Memory read", " GB/s", &|v| v["readGBs"].as_f64(), false); add("Memory copy", " GB/s", &|v| v["copyGBs"].as_f64(), false); add("Memory delay", " ns", &|v| v["latencyNs"].as_f64(), true);
        add("Drive read", " MB/s", &|v| v["drive"]["readMBs"].as_f64(), false); add("Drive write", " MB/s", &|v| v["drive"]["writeMBs"].as_f64(), false); add("Drive, small files", " MB/s", &|v| v["drive"]["random1MBs"].as_f64(), false); add("Drive, small files in parallel", " MB/s", &|v| v["drive"]["random32MBs"].as_f64(), false);
        add("Graphics calculation", " GFLOPS", &|v| v["gpu"]["gflops"].as_f64(), false);
        kit::table(ui, "speed", &["Test", "Latest", "Before", "Change"].map(String::from), &rows);
        small(ui, "Points only compare results of this program, for example before and after an upgrade.");
    });
    if list.len() > 1 { egui::CollapsingHeader::new(format!("All {} measurements", list.len())).show(ui, |ui| for (id, at, v) in &r.speeds { ui.horizontal(|ui| { dim(ui, at.get(..16).unwrap_or("").replace('T', " ")); ui.label(format!("{} / {} points", plain(v["single"].as_f64().unwrap_or(0.0)), plain(v["multi"].as_f64().unwrap_or(0.0)))); small(ui, s(v, "cpu")); if ui.small_button("Delete").clicked() { c.core.delete("benchmarks", *id); } }); }); }
}
pub fn past_tests(ui: &mut Ui, c: &mut Common) {
    let Some(r) = c.results.value.clone().filter(|r| !r.tests.is_empty()) else { return };
    let p = pal(ui);
    card(ui, |ui| {
        ui.label(kit::bold("Earlier tests", 16.0));
        for (id, at, t) in r.tests.iter().take(15) {
            let st = match s(t, "state") { "ok" => State::Ok, "warn" => State::Warn, "bad" => State::Bad, _ => State::Unknown };
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(vec2(96.0, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| { ui.set_min_width(96.0); chip(ui, p.state(st), match st { State::Ok => "Passed", State::Unknown => "Open", s => state_word(s) }); });
                let w = ui.available_width();
                ui.vertical(|ui| { ui.set_width(w - 80.0); ui.label(format!("{}, {} s", Kind::from_id(s(t, "kind")).map_or("", Kind::name), plain(t["seconds"].as_f64().unwrap_or(0.0)))); dim(ui, s(t, "text")); small(ui, format!("{}{}{}", at.get(..16).unwrap_or("").replace('T', " "), t["cpuHottest"].as_f64().map_or(String::new(), |x| format!("  CPU up to {}", c.prefs.temp(Some(x)))), t["gpuHottest"].as_f64().map_or(String::new(), |x| format!("  GPU up to {}", c.prefs.temp(Some(x)))))); });
                if ui.small_button("Delete").clicked() { c.core.delete("checks", *id); }
            });
        }
    });
}
