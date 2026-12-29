//! The window: navigation on the left, live values on top, one page below.
mod board;
mod hardware;
mod kit;
mod load;
mod monitor;
mod parts;
mod pages;
mod settings;
mod upgrade;
use crate::{core::{Core, Results}, health::{self, State}, hw::sensors::{Monitor, Sample}, models::Res};
use eframe::egui::{self, FontId, RichText, Sense, Ui, vec2};
use kit::{pal, small};
use serde_json::{Value, json};
use std::sync::mpsc::{Receiver, channel};

/// A value that is prepared on another thread, so the window never freezes. A new key starts the work again.
pub struct Later<T> { key: String, rx: Option<Receiver<Result<T, String>>>, pub value: Option<T>, pub error: String }
impl<T> Default for Later<T> { fn default() -> Self { Later { key: String::new(), rx: None, value: None, error: String::new() } } }
impl<T: Send + 'static> Later<T> {
    pub fn want(&mut self, ctx: &egui::Context, key: String, f: impl FnOnce() -> Result<T, String> + Send + 'static) {
        if let Some(r) = &self.rx && let Ok(v) = r.try_recv() { self.rx = None; match v { Ok(v) => { self.value = Some(v); self.error.clear(); } Err(e) => self.error = e } }
        if self.rx.is_none() && self.key != key {
            self.key = key;
            let (tx, rx) = channel();
            self.rx = Some(rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || { let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(Err("Something went wrong here. Please try again.".into())); let _ = tx.send(r); ctx.request_repaint(); });
        }
    }
    pub fn loading(&self) -> bool { self.rx.is_some() }
}
pub fn text<T>(r: Res<T>) -> Result<T, String> { r.map_err(|e| e.to_string()) }

#[derive(Clone, Copy, PartialEq)]
enum Page { Overview, Monitor, Load, Health, Speed, Hardware, Board, Upgrade, Parts, Settings }
const PAGES: [(Page, &str); 10] = [(Page::Overview, "Overview"), (Page::Monitor, "Live monitor"), (Page::Load, "Load test"), (Page::Health, "Health check"), (Page::Speed, "Performance"), (Page::Hardware, "Hardware"), (Page::Board, "Motherboard"), (Page::Upgrade, "Upgrade"), (Page::Parts, "Parts"), (Page::Settings, "Settings")];

#[derive(Clone)]
pub struct Prefs { pub theme: String, pub fahrenheit: bool, pub stop_at: f64 }
impl Prefs { pub fn temp(&self, t: Option<f64>) -> String { t.map_or("–".into(), |t| if self.fahrenheit { format!("{:.0}°F", t * 1.8 + 32.0) } else { format!("{t:.0}°C") }) } }
/// Shared with every page
pub struct Common { pub core: Core, pub prefs: Prefs, pub results: Later<Results>, pub toast: Option<(String, bool, f64)>, pub now: Sample, go: Option<Page>, pub scan: Option<i64>, pub scans: Later<Vec<(i64, String)>>, pub refresh: u64 }
impl Common {
    pub fn say(&mut self, ui: &Ui, t: impl Into<String>, bad: bool) { self.toast = Some((t.into(), bad, ui.input(|i| i.time) + if bad { 9.0 } else { 5.0 })); }
    pub fn answer<T>(&mut self, ui: &Ui, r: Result<T, String>) -> Option<T> { match r { Ok(v) => Some(v), Err(e) => { self.say(ui, e, true); None } } }
    pub fn save_prefs(&self) { let _ = self.core.db.set("window", &json!({"theme": self.prefs.theme, "fahrenheit": self.prefs.fahrenheit, "stopAt": self.prefs.stop_at})); }
}
struct App { c: Common, page: Page, first: bool, monitor: monitor::Page, load: load::Page, hardware: hardware::Page, board: board::Page, upgrade: upgrade::Page, parts: parts::Page, settings: settings::Page }

pub fn run() -> Result<(), String> {
    let o = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([1240.0, 820.0]).with_min_inner_size([760.0, 520.0]).with_title("PC Upgrade Advisor").with_app_id("pc-advisor").with_icon(icon()), ..Default::default() };
    eframe::run_native("PC Upgrade Advisor", o, Box::new(|cc| {
        kit::setup(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        let core = crate::open_core(Monitor::start(move || ctx.request_repaint()))?;
        core.imports.schedule();
        let p = core.db.setting("window");
        let prefs = Prefs { theme: p["theme"].as_str().unwrap_or("system").into(), fahrenheit: p["fahrenheit"] == true, stop_at: p["stopAt"].as_f64().unwrap_or(100.0) };
        theme(&cc.egui_ctx, &prefs.theme);
        let start = std::env::var("PAGE").ok().and_then(|n| PAGES.iter().find(|p| p.1 == n)).map_or(Page::Overview, |p| p.0);
        Ok(Box::new(App { c: Common { core, prefs, results: Default::default(), toast: None, now: Default::default(), go: None, scan: None, scans: Default::default(), refresh: 0 }, page: start, first: true, monitor: Default::default(), load: Default::default(), hardware: Default::default(), board: Default::default(), upgrade: Default::default(), parts: Default::default(), settings: Default::default() }))
    })).map_err(|e| format!("The window could not open: {e}"))
}
pub fn theme(ctx: &egui::Context, t: &str) { ctx.set_theme(match t { "dark" => egui::ThemePreference::Dark, "light" => egui::ThemePreference::Light, _ => egui::ThemePreference::System }); }
/// A small dial, drawn here so no image file is needed
fn icon() -> egui::IconData {
    let n = 64i32;
    let rgba = (0..n * n).flat_map(|i| {
        let (x, y) = (f64::from(i % n) - 31.5, f64::from(i / n) - 36.0);
        let (r, a) = ((x * x + y * y).sqrt(), y.atan2(x));
        let ring = (19.0..27.0).contains(&r) && (a < 0.25 || a > 2.9);
        let hand = { let (dx, dy) = (0.62f64, -0.785); let along = x * dx + y * dy; (0.0..19.0).contains(&along) && (x * dy - y * dx).abs() < 2.6 } || r < 4.5;
        if hand { [231, 235, 241, 255] } else if ring && a > -0.9 && a < 0.25 { [255, 116, 104, 255] } else if ring { [91, 157, 255, 255] } else if x.abs().max((y + 4.0).abs()) < 32.0 { [16, 20, 27, 255] } else { [0; 4] }
    }).collect();
    egui::IconData { rgba, width: 64, height: 64 }
}

impl App {
    fn rail(&mut self, ui: &mut Ui) {
        let p = pal(ui);
        ui.add_space(14.0);
        ui.label(kit::bold("PC Upgrade Advisor", 16.0));
        ui.add_space(14.0);
        let checks = self.c.results.value.as_ref().map(|r| &r.checks);
        let flag = |page: Page| match page { Page::Health | Page::Overview => checks.map(|c| health::headline(c).0).filter(|s| *s >= State::Warn), _ => None };
        for (page, name) in PAGES {
            let on = self.page == page;
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, name));
            if on { ui.painter().rect_filled(r, 6.0, p.panel); ui.painter().rect_filled(egui::Rect::from_min_size(r.min + vec2(0.0, 8.0), vec2(3.0, 20.0)), 2.0, p.acc); } else if resp.hovered() || resp.has_focus() { ui.painter().rect_filled(r, 6.0, p.panel.gamma_multiply(0.6)); }
            ui.painter().text(r.left_center() + vec2(14.0, 0.0), egui::Align2::LEFT_CENTER, name, if on { kit::semi(14.5) } else { FontId::proportional(14.5) }, if on { p.ink } else { p.mut_ });
            if let Some(s) = flag(page) && page == Page::Health { ui.painter().circle_filled(r.right_center() - vec2(12.0, 0.0), 4.5, p.state(s)); }
            if page == Page::Load && self.c.core.busy() { ui.painter().circle_filled(r.right_center() - vec2(12.0, 0.0), 4.5, p.acc); }
            if resp.clicked() { self.page = page; }
        }
    }
    /// Always visible: temperature and load of processor and graphics, memory
    fn vitals(&mut self, ui: &mut Ui) {
        let (p, s) = (pal(ui), &self.c.now);
        let hist: Vec<Sample> = { let d = self.c.core.monitor.lock(); d.iter().rev().take(60).rev().cloned().collect() };
        let gpu = s.gpu();
        let of = |f: &dyn Fn(&Sample) -> Option<f64>| hist.iter().filter_map(f).collect::<Vec<f64>>();
        let mut items = vec![
            ("CPU temperature", self.c.prefs.temp(s.temp), s.temp.map_or(p.mut_, |t| p.heat(t, s.temp_limit)), of(&|s| s.temp), s.temp_limit),
            ("CPU load", format!("{:.0}%", s.load), p.ink, of(&|s| Some(s.load)), 100.0),
            ("CPU clock", s.mhz.map_or("–".into(), |m| format!("{:.2} GHz", m / 1000.0)), p.ink, of(&|s| s.mhz), hist.iter().filter_map(|s| s.mhz).fold(1.0, f64::max)),
        ];
        if let Some(g) = gpu { items.push(("GPU temperature", self.c.prefs.temp(g.temp), g.temp.map_or(p.mut_, |t| p.heat(t, 92.0)), of(&|s| s.gpu()?.temp), 100.0)); items.push(("GPU load", g.load.map_or("–".into(), |l| format!("{l:.0}%")), p.ink, of(&|s| s.gpu()?.load), 100.0)); }
        items.push(("Memory", s.ram_used.map_or("–".into(), |l| format!("{l:.0}%")), p.ink, of(&|s| s.ram_used), 100.0));
        let w = ui.available_width() / items.len() as f32;
        ui.horizontal(|ui| { ui.spacing_mut().item_spacing.x = 0.0; for (i, (label, value, color, h, max)) in items.iter().enumerate() {
            let (r, resp) = ui.allocate_exact_size(vec2(w, 56.0), Sense::click());
            if i > 0 { ui.painter().line_segment([r.left_top() + vec2(0.0, 10.0), r.left_bottom() - vec2(0.0, 10.0)], egui::Stroke::new(1.0, p.line)); }
            if w > 130.0 { kit::spark(ui, egui::Rect::from_min_max(r.min + vec2(w * 0.6, 28.0), r.max - vec2(12.0, 9.0)), h, *max, p.mut_.gamma_multiply(0.7)); }
            ui.painter().text(r.min + vec2(14.0, 10.0), egui::Align2::LEFT_TOP, *label, FontId::proportional(12.0), p.mut_);
            ui.painter().text(r.left_bottom() + vec2(14.0, -7.0), egui::Align2::LEFT_BOTTOM, value, FontId::monospace(18.0), *color);
            let tip = if *label == "CPU temperature" { if s.temp.is_none() { crate::hw::deep::get().status.clone() } else { format!("From the {}. Limit {:.0} °C.", s.temp_source, s.temp_limit) } } else { "Open the live monitor".into() };
            if resp.on_hover_text(tip).clicked() { self.c.go = Some(if *label == "CPU temperature" && s.temp.is_none() { Page::Settings } else { Page::Monitor }); }
        } });
    }
}
impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.first { self.first = false; if self.c.scan.is_none() { let c = self.c.core.clone(); self.c.scans.want(&ctx, "start".into(), move || { let _ = text(c.scan_once())?; text(c.scans()) }); } }
        if let Some(s) = self.c.core.monitor.last() { self.c.now = s; }
        let v = self.c.core.version.load(std::sync::atomic::Ordering::Relaxed);
        let (c, wait) = (self.c.core.clone(), self.c.now.at < 0.1);
        if !wait { self.c.results.want(&ctx, format!("{v}/{}", self.c.refresh), move || c.results()); } else { ctx.request_repaint_after(std::time::Duration::from_millis(200)); }
        let c = self.c.core.clone();
        self.c.scans.want(&ctx, format!("{v}/{}", self.c.refresh), move || text(c.scans()));
        if self.c.scan.is_none_or(|s| self.c.scans.value.as_ref().is_some_and(|l| !l.iter().any(|x| x.0 == s))) { self.c.scan = self.c.scans.value.as_ref().and_then(|s| s.first()).map(|s| s.0); }
        for f in ctx.input(|i| i.raw.dropped_files.clone()) { { let path = f.path().to_path_buf(); let r = text(self.c.core.open_file(&path)); if let Some(m) = self.c.answer(ui, r) { self.c.scan = None; self.c.refresh += 1; self.c.say(ui, m, false); } } }

        let p = pal(ui);
        egui::Panel::left("rail").exact_size(188.0).resizable(false).frame(egui::Frame::NONE.fill(p.rail).inner_margin(egui::Margin::symmetric(12, 0))).show(ui, |ui| self.rail(ui));
        egui::Panel::top("vitals").exact_size(57.0).frame(egui::Frame::NONE.fill(p.panel)).show(ui, |ui| self.vitals(ui));
        if let Some(g) = self.c.go.take() { self.page = g; }
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(p.bg)).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt(PAGES.iter().find(|x| x.0 == self.page).unwrap().1).auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::NONE.inner_margin(egui::Margin { left: 26, right: 22, top: 20, bottom: 30 }).show(ui, |ui| {
                    ui.set_max_width(ui.available_width().min(1180.0));
                    match self.page {
                        Page::Overview => pages::overview(ui, &mut self.c), Page::Monitor => self.monitor.show(ui, &mut self.c), Page::Load => self.load.show(ui, &mut self.c), Page::Health => pages::health(ui, &mut self.c), Page::Speed => pages::speed(ui, &mut self.c),
                        Page::Hardware => self.hardware.show(ui, &mut self.c), Page::Board => self.board.show(ui, &mut self.c), Page::Upgrade => self.upgrade.show(ui, &mut self.c), Page::Parts => self.parts.show(ui, &mut self.c), Page::Settings => self.settings.show(ui, &mut self.c),
                    }
                });
            });
        });
        if let Some((t, bad, until)) = self.c.toast.clone() {
            if ctx.input(|i| i.time) > until { self.c.toast = None; } else {
                egui::Area::new(egui::Id::unique("toast")).anchor(egui::Align2::RIGHT_BOTTOM, vec2(-22.0, -22.0)).order(egui::Order::Foreground).show(&ctx, |ui| { let p = pal(ui); let k = if bad { p.bad } else { p.ok }; egui::Frame::NONE.fill(p.panel).stroke(egui::Stroke::new(1.5, k)).corner_radius(8).inner_margin(14).show(ui, |ui| { ui.set_max_width(420.0); ui.horizontal(|ui| { ui.label(RichText::new(&t)); if ui.small_button("Close").clicked() { self.c.toast = None; } }); }); });
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            }
        }
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) { self.c.core.stop(); std::thread::sleep(std::time::Duration::from_millis(150)); }
}
/// Drop-down of saved scans, shared by the Hardware and Upgrade pages
pub fn scan_picker(ui: &mut Ui, c: &mut Common) {
    ui.horizontal_wrapped(|ui| {
        let list = c.scans.value.clone().unwrap_or_default();
        let mut now = c.scan.unwrap_or(0);
        egui::ComboBox::from_id_salt("scan").width(250.0).selected_text(list.iter().find(|s| s.0 == now).map_or("Scanning…", |s| s.1.as_str())).show_ui(ui, |ui| for (i, n) in &list { ui.selectable_value(&mut now, *i, n); });
        if now > 0 { c.scan = Some(now); }
        if ui.button("Scan this PC again").clicked() { let r = text(c.core.scan()); if let Some(i) = c.answer(ui, r) { c.scan = Some(i); c.scans.value = None; c.refresh += 1; c.say(ui, "Scan finished.", false); } }
        small(ui, "Another PC? Drop its scan file here.");
    });
}
pub fn s<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }
