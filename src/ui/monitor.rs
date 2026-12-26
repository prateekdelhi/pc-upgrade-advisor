use super::{Common, kit::{self, *}};
use crate::hw::sensors::Sample;
use eframe::egui::{Ui, vec2, Sense, Align2, FontId, Rect};
pub struct Page { span: f64 }
impl Default for Page { fn default() -> Self { Page { span: 120.0 } } }
/// Temperature, load and clock over time; also shown during a load test
pub fn graphs(ui: &mut Ui, c: &Common, span: f64, h: f32) {
    let p = pal(ui);
    let d: Vec<Sample> = c.core.monitor.lock().iter().cloned().collect();
    let f = c.prefs.fahrenheit;
    let deg = |t: f64| if f { t * 1.8 + 32.0 } else { t };
    let of = |g: &dyn Fn(&Sample) -> Option<f64>| d.iter().filter_map(|s| Some((s.at, g(s)?))).collect::<Vec<_>>();
    let gpu = d.iter().any(|s| s.gpu().is_some());
    let unit = if f { "°F" } else { "°C" };
    let mut a = vec![Line { name: "CPU", color: p.lines[0], points: of(&|s| s.temp.map(deg)) }];
    if gpu { a.push(Line { name: "GPU", color: p.lines[1], points: of(&|s| s.gpu()?.temp.map(deg)) }); }
    let drive = of(&|s| s.drives.iter().map(|d| deg(d.1)).fold(None, |a: Option<f64>, v| Some(a.map_or(v, |a| a.max(v)))));
    if !drive.is_empty() { a.push(Line { name: "Drive", color: p.lines[2], points: drive }); }
    let mut b = vec![Line { name: "CPU", color: p.lines[0], points: of(&|s| Some(s.load)) }];
    if gpu { b.push(Line { name: "GPU", color: p.lines[1], points: of(&|s| s.gpu()?.load) }); }
    b.push(Line { name: "Memory", color: p.lines[2], points: of(&|s| s.ram_used) });
    columns(ui, 420.0, 2, |ui, i| card(ui, |ui| if i == 0 { ui.label(kit::bold("Temperature", 15.0)); if a.iter().all(|l| l.points.is_empty()) { dim(ui, "No temperature sensor is available yet. See Settings."); } else { graph(ui, &a, span, if f { (60.0, 212.0) } else { (20.0, 100.0) }, unit, h); } } else { ui.label(kit::bold("Load", 15.0)); graph(ui, &b, span, (0.0, 100.0), "%", h); }));
}
impl Page {
    pub fn show(&mut self, ui: &mut Ui, c: &mut Common) {
        let p = pal(ui);
        title(ui, "Live monitor", "Updated every second. Point at a graph to read a moment.");
        choice(ui, &mut self.span, &[(60.0, "1 minute"), (120.0, "2 minutes"), (300.0, "5 minutes"), (900.0, "15 minutes")]);
        graphs(ui, c, self.span, 190.0);
        let s = c.now.clone();
        let d: Vec<Sample> = c.core.monitor.lock().iter().cloned().collect();
        card(ui, |ui| {
            ui.label(kit::bold(format!("Processor: {}", crate::hw::sensors::cpu().name), 15.0));
            let mut v = vec![("Fastest core", s.mhz.map_or("–".into(), |m| format!("{m:.0} MHz")), p.ink), ("Multiplier", s.multiplier.map_or("–".into(), |m| format!("x{m:.1}")), p.ink), ("Temperature", c.prefs.temp(s.temp), s.temp.map_or(p.mut_, |t| p.heat(t, s.temp_limit)))];
            if let Some(x) = s.volts { v.push(("Core voltage", format!("{x:.3} V"), p.ink)); }
            if let Some(x) = s.watts { v.push(("Power", format!("{x:.0} W"), p.ink)); }
            if let Some(x) = s.hot { v.push(("Slowed by heat", if x { "Yes" } else { "No" }.into(), if x { p.bad } else { p.ok })); }
            if let Some(x) = s.power_limited { v.push(("At power limit", if x { "Yes" } else { "No" }.into(), if x { p.warn } else { p.ink })); }
            columns(ui, 130.0, v.len(), |ui, i| number(ui, v[i].0, &v[i].1, v[i].2));
            ui.add_space(4.0);
            columns(ui, 148.0, s.cores.len(), |ui, i| {
                let x = &s.cores[i];
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
                let k = ui.painter();
                k.rect_filled(r, 5.0, p.sunk);
                let l = x.load.unwrap_or(0.0) as f32 / 100.0;
                k.rect_filled(Rect::from_min_max(r.left_bottom() - vec2(0.0, 4.0), r.left_bottom() + vec2(r.width() * l, 0.0)), 2.0, p.acc);
                k.text(r.min + vec2(9.0, 6.0), Align2::LEFT_TOP, format!("Thread {}", i + 1), FontId::proportional(12.0), p.mut_);
                k.text(r.right_top() + vec2(-9.0, 6.0), Align2::RIGHT_TOP, x.load.map_or("–".into(), |l| format!("{l:.0}%")), FontId::monospace(12.0), p.ink);
                k.text(r.left_bottom() + vec2(9.0, -8.0), Align2::LEFT_BOTTOM, x.mhz.map_or(String::new(), |m| format!("{m:.0} MHz")), FontId::monospace(12.0), p.mut_);
                if let Some(t) = x.temp { k.text(r.right_bottom() + vec2(-9.0, -8.0), Align2::RIGHT_BOTTOM, c.prefs.temp(Some(t)), FontId::monospace(12.0), p.heat(t, s.temp_limit)); }
            });
        });
        for g in &s.gpus { card(ui, |ui| {
            ui.label(kit::bold(format!("Graphics: {}", g.name), 15.0));
            let n = |x: Option<f64>, u: &str| x.map(|x| format!("{x:.0} {u}"));
            let v: Vec<(&str, String)> = [("Temperature", g.temp.map(|t| c.prefs.temp(Some(t)))), ("Hottest spot", g.hot.map(|t| c.prefs.temp(Some(t)))), ("Load", n(g.load, "%")), ("Core clock", n(g.core_mhz, "MHz")), ("Memory clock", n(g.mem_mhz, "MHz")), ("Memory used", g.used_mb.map(|u| g.total_mb.map_or(format!("{u:.0} MB"), |t| format!("{:.1} of {:.0} GB", u / 1024.0, t / 1024.0)))), ("Power", n(g.watts, "W")), ("Fan", g.fan.clone()), ("Limited by", g.limit.map(String::from))].into_iter().filter_map(|(a, b)| Some((a, b?))).collect();
            if v.is_empty() { dim(ui, "This driver offers no live values."); } else { columns(ui, 150.0, v.len(), |ui, i| number(ui, v[i].0, &v[i].1, if v[i].0 == "Temperature" { p.heat(g.temp.unwrap_or(0.0), 92.0) } else { p.ink })); }
        }); }
        // Every other sensor with its lowest and highest value since the start
        let mut rows = vec![];
        let mut add = |name: String, unit: &str, f: &dyn Fn(&Sample) -> Option<f64>| { let v: Vec<f64> = d.iter().filter_map(f).collect(); if let Some(now) = v.last() { let k = if unit == "V" { 2 } else { 0 }; let (a, b) = (v.iter().copied().fold(f64::INFINITY, f64::min), v.iter().copied().fold(f64::NEG_INFINITY, f64::max)); let t = |x: f64| if unit == "°C" { c.prefs.temp(Some(x)) } else { format!("{x:.k$} {unit}") }; rows.push(vec![name, t(*now), t(a), t(b)]); } };
        add("CPU temperature".into(), "°C", &|s| s.temp); add("CPU load".into(), "%", &|s| Some(s.load)); add("CPU clock".into(), "MHz", &|s| s.mhz); add("CPU power".into(), "W", &|s| s.watts);
        for (n, _) in &s.drives { add(format!("{n} temperature"), "°C", &|s| s.drives.iter().find(|d| d.0 == *n).map(|d| d.1)); }
        for (n, _) in &s.busy { add(format!("{n} busy"), "%", &|s| s.busy.iter().find(|d| d.0 == *n).map(|d| d.1)); }
        for e in &s.extra { add(format!("{}: {}", e.group, e.label), e.unit, &|s| s.extra.iter().find(|x| x.group == e.group && x.label == e.label).map(|x| x.value)); }
        card(ui, |ui| { ui.label(kit::bold("All sensors", 15.0)); table(ui, "sensors", &["Sensor", "Now", "Lowest", "Highest"].map(String::from), &rows); small(ui, "Lowest and highest of the last 15 minutes."); });
    }
}
