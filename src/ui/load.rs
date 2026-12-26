use super::{Common, kit::{self, *}, monitor, pages};
use crate::{core::vram_to_test, hw::cpuid, load::{Kind, Plan}};
use eframe::egui::{self, Align2, FontId, RichText, Sense, Stroke, Ui, vec2};
pub struct Page { kind: Kind, minutes: u64, threads: usize, pulses: bool, stop_on_error: bool, memory: f64, own: String }
impl Default for Page { fn default() -> Self { Page { kind: Kind::Cpu, minutes: 5, threads: cpuid::allowed().len(), pulses: false, stop_on_error: true, memory: 80.0, own: String::new() } } }
impl Page {
    pub fn show(&mut self, ui: &mut Ui, c: &mut Common) {
        let p = pal(ui);
        title(ui, "Load test", "Puts a part under full load and checks every result. Finds overheating, weak power supplies, and unstable or failing parts.");
        let st = c.core.tester.status();
        if st.running || c.core.busy() { self.running(ui, c); return; }
        if let Some(r) = &st.result {
            card(ui, |ui| {
                let (color, word) = match r["state"].as_str().unwrap_or("") { "ok" => (p.ok, "Passed"), "warn" => (p.warn, "Check"), "bad" => (p.bad, "Problem found"), _ => (p.mut_, "No result") };
                chip(ui, color, &format!("{}: {word}", st.kind.map_or("", Kind::name)));
                ui.label(RichText::new(super::s(r, "text")).size(16.0));
                let n = |k: &str, u: &str| r[k].as_f64().map(|v| format!("{v:.0}{u}"));
                let v: Vec<(&str, String)> = [("Time", n("seconds", " s")), ("Wrong results", n("errors", "")), ("Speed held", n("held", "%")), ("CPU at most", r["cpuHottest"].as_f64().map(|t| c.prefs.temp(Some(t)))), ("GPU at most", r["gpuHottest"].as_f64().map(|t| c.prefs.temp(Some(t)))), ("CPU power at most", n("watts", " W")), ("Average clock", n("clock", " MHz")), ("Memory checked", n("gigabytes", " GB"))].into_iter().filter_map(|(a, b)| Some((a, b?))).collect();
                columns(ui, 135.0, v.len(), |ui, i| number(ui, v[i].0, &v[i].1, p.ink));
            });
        }
        columns(ui, 260.0, Kind::ALL.len(), |ui, i| {
            let (k, on) = (Kind::ALL[i], self.kind == Kind::ALL[i]);
            let r = egui::Frame::NONE.fill(p.panel).stroke(Stroke::new(if on { 2.0 } else { 1.0 }, if on { p.acc } else { p.line })).corner_radius(8).inner_margin(13).show(ui, |ui| { ui.set_width(ui.available_width()); ui.set_min_height(92.0); ui.label(kit::bold(k.name(), 15.5)); dim(ui, k.about()); }).response.interact(Sense::click());
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, k.name()));
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.kind = k; }
        });
        card(ui, |ui| {
            ui.horizontal_wrapped(|ui| { dim(ui, "Length"); choice(ui, &mut self.minutes, &[(1, "1 min"), (5, "5 min"), (15, "15 min"), (30, "30 min"), (60, "1 hour"), (0, "Own")]); if self.minutes == 0 { ui.add(egui::TextEdit::singleline(&mut self.own).desired_width(60.0).hint_text("minutes")); } });
            let cpu = !matches!(self.kind, Kind::Gpu | Kind::Vram);
            if cpu && self.kind != Kind::Cores { let n = cpuid::allowed().len(); ui.horizontal(|ui| { dim(ui, "Threads"); ui.add(egui::Slider::new(&mut self.threads, 1..=n)); }); ui.checkbox(&mut self.pulses, "Switch between load and rest (10 s on, 3 s off). Finds problems that appear when power changes quickly."); }
            if self.kind == Kind::Memory { ui.horizontal(|ui| { dim(ui, "Share of free memory"); ui.add(egui::Slider::new(&mut self.memory, 10.0..=95.0).suffix("%").step_by(5.0).fixed_decimals(0)); }); }
            ui.checkbox(&mut self.stop_on_error, "Stop at the first wrong result");
            ui.horizontal(|ui| { dim(ui, "Stop when the CPU reaches"); if ui.add(egui::Slider::new(&mut c.prefs.stop_at, 70.0..=110.0).suffix(" °C").step_by(1.0).fixed_decimals(0)).changed() { c.save_prefs(); } });
            if c.now.temp_source != "processor" { notice(ui, p.warn, "The processor's own temperature cannot be read now, so the temperature stop does not work. The processor still protects itself. Settings shows how to turn the sensor on."); }
            ui.add_space(4.0);
            let minutes = if self.minutes == 0 { self.own.trim().parse::<f64>().ok().filter(|m| (0.1..=1440.0).contains(m)) } else { Some(self.minutes as f64) };
            ui.horizontal_wrapped(|ui| {
                if main_button(ui, minutes.is_some(), &format!("Start: {}", self.kind.name())) { let plan = Plan { kind: self.kind, seconds: (minutes.unwrap() * 60.0) as u64, threads: self.threads, pulses: self.pulses && cpu && self.kind != Kind::Cores, stop_on_error: self.stop_on_error, max_temp: c.prefs.stop_at, memory_pct: self.memory, vram_mb: vram_to_test(Some(&c.now)) }; if !c.core.load_test(plan) { c.say(ui, "Another test is still running.", true); } }
                dim(ui, "Save your work first. A PC with a weak part can restart during a test.");
            });
        });
        pages::past_tests(ui, c);
    }
    fn running(&self, ui: &mut Ui, c: &mut Common) {
        let (p, st) = (pal(ui), c.core.tester.status());
        let errors = st.errors.iter().sum::<u64>() + st.gpu_errors;
        card(ui, |ui| {
            ui.horizontal(|ui| { ui.label(kit::bold(st.kind.filter(|_| st.running).map_or("Working…", Kind::name), 19.0)); dim(ui, &st.detail); ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| if ui.add(egui::Button::new(RichText::new("Stop").font(semi(14.5)).color(p.on)).fill(p.bad)).clicked() { c.core.stop(); }); });
            let w = ui.available_width();
            bar(ui, (st.seconds / st.total.max(1.0)) as f32, p.acc, w, 9.0);
            let g = c.now.gpu();
            let mut v = vec![("Time", format!("{:.0} of {:.0} s", st.seconds, st.total), p.ink), ("CPU temperature", c.prefs.temp(c.now.temp), c.now.temp.map_or(p.mut_, |t| p.heat(t, c.now.temp_limit))), ("CPU load", format!("{:.0}%", c.now.load), p.ink), ("Wrong results", errors.to_string(), if errors > 0 { p.bad } else { p.ok })];
            if let Some(s) = st.speed { v.push(("Speed against start", format!("{s:.0}%"), if s < 85.0 { p.warn } else { p.ink })); }
            if let Some(w) = c.now.watts { v.push(("CPU power", format!("{w:.0} W"), p.ink)); }
            if let Some(m) = c.now.mhz { v.push(("CPU clock", format!("{m:.0} MHz"), p.ink)); }
            if let Some(f) = st.gflops { v.push(("Calculations", format!("{f:.0} GFLOPS"), p.ink)); }
            if st.kind.is_some_and(Kind::uses_gpu) { if let Some(t) = g.and_then(|g| g.temp) { v.push(("GPU temperature", c.prefs.temp(Some(t)), p.heat(t, 92.0))); } if let Some(f) = st.fps { v.push(("Pictures per second", format!("{f:.0}"), p.ink)); } }
            columns(ui, 150.0, v.len(), |ui, i| number(ui, v[i].0, &v[i].1, v[i].2));
            if !st.renderer.is_empty() { small(ui, format!("Testing {}", st.renderer)); }
        });
        if !st.errors.is_empty() { card(ui, |ui| {
            ui.label(kit::bold("Threads", 15.0));
            columns(ui, 84.0, st.errors.len(), |ui, i| {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                let (e, on) = (st.errors[i], st.active.is_none_or(|a| a == i));
                ui.painter().rect(r, 5.0, if e > 0 { p.bad.gamma_multiply(0.2) } else { p.sunk }, Stroke::new(1.0, if e > 0 { p.bad } else if on { p.acc } else { p.line }), egui::StrokeKind::Inside);
                ui.painter().text(r.min + vec2(8.0, 5.0), Align2::LEFT_TOP, format!("{}", i + 1), FontId::proportional(12.0), p.mut_);
                ui.painter().text(r.right_bottom() - vec2(8.0, 5.0), Align2::RIGHT_BOTTOM, if e > 0 { format!("{e} wrong") } else if on { "OK".into() } else { "waiting".into() }, FontId::proportional(12.0), if e > 0 { p.bad } else if on { p.ok } else { p.mut_ });
            });
        }); }
        monitor::graphs(ui, c, st.total.clamp(60.0, 900.0), 200.0);
    }
}
