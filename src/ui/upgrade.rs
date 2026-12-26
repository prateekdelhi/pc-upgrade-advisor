//! Upgrade advice for the motherboard that is in the PC, and the builder that marks what fits.
use super::{Common, Later, kit::{self, *}, s, scan_picker, text};
use crate::{advisor::builder::{BUILD_CATEGORIES, Query}, models::{category, plain}};
use eframe::egui::{self, Color32, RichText, Stroke, Ui, vec2};
use serde_json::{Value, json};
#[derive(PartialEq, Clone, Copy)] enum View { Advice, Builder }
pub struct Page { view: View, use_: String, used: bool, report: Later<Value>, plan: Option<usize>, price: Option<(i64, String)>, fix: Option<(&'static str, String)>, psu: String, room: String, details_for: i64, picks: Vec<i64>, cat: String, show: String, sort: String, find: String, page: usize, list: Later<Value>, build: Later<Value>, other_board: bool }
impl Default for Page { fn default() -> Self { Page { view: View::Advice, use_: "gaming".into(), used: true, report: Default::default(), plan: None, price: None, fix: None, psu: String::new(), room: String::new(), details_for: 0, picks: vec![], cat: "cpu".into(), show: "ok".into(), sort: "value".into(), find: String::new(), page: 1, list: Default::default(), build: Default::default(), other_board: false } } }
fn f(v: &Value, k: &str) -> f64 { v[k].as_f64().unwrap_or(0.0) }
fn part_word(k: &str) -> &'static str { match k { "cpu" => "Processor", "gpu" => "Graphics", "ram" => "Memory", _ => "Drive" } }
fn mark(p: &Pal, v: &str) -> (Color32, &'static str) { match v { "ok" => (p.ok, "Compatible"), "check" => (p.warn, "Needs a check"), _ => (p.bad, "Not compatible") } }
fn checks(ui: &mut Ui, list: &Value) { let p = pal(ui); for c in list.as_array().into_iter().flatten() { let (k, w) = match s(c, "status") { "ok" => (p.ok, "Fits:"), "warn" => (p.warn, "Check:"), _ => (p.bad, "Problem:") }; ui.spacing_mut().interact_size.y = 18.0; ui.horizontal_wrapped(|ui| { ui.spacing_mut().item_spacing.x = 5.0; ui.label(RichText::new(w).size(13.0).color(k)); ui.label(RichText::new(s(c, "text")).size(13.0).color(p.mut_)); }); } }
impl Page {
    pub fn show(&mut self, ui: &mut Ui, c: &mut Common) {
        title(ui, "Upgrade", "Only parts for the motherboard you have. The best result for the least money.");
        scan_picker(ui, c);
        let Some(id) = c.scan else { return };
        if self.details_for != id { self.details_for = id; self.plan = None; self.picks.clear(); self.report.value = None; self.list.value = None; self.build.value = None; self.psu.clear(); self.room.clear(); }
        ui.horizontal_wrapped(|ui| {
            choice(ui, &mut self.view, &[(View::Advice, "Advice"), (View::Builder, "Choose parts myself")]);
            ui.separator();
            if choice(ui, &mut self.use_, &crate::advisor::performance::PROFILES.iter().map(|p| (p.id.to_string(), p.label)).collect::<Vec<_>>()) { self.plan = None; }
        });
        ui.add_space(4.0);
        match self.view { View::Advice => self.advice(ui, c, id), View::Builder => self.builder(ui, c, id) }
        self.fix_window(ui, c, id);
    }
    /// Price with a button to enter your own
    fn price(&mut self, ui: &mut Ui, c: &mut Common, id: i64, v: &Value) {
        let cur = c.core.currency();
        if self.price.as_ref().is_some_and(|x| x.0 == id) {
            let mut close = false;
            ui.horizontal(|ui| {
                let e = &mut self.price.as_mut().unwrap().1;
                let r = ui.add(egui::TextEdit::singleline(e).desired_width(80.0).hint_text("Your price"));
                if ui.button("Save").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) { let v = json!(e.trim().replace([',', '₹', ' '], "")); let r = text(c.core.cat.set_price(id, &v)); if c.answer(ui, r).is_some() { close = true; c.refresh += 1; } }
                if ui.button("Cancel").clicked() { close = true; }
            });
            if close { self.price = None; }
            return;
        }
        ui.horizontal(|ui| {
            if v.is_object() {
                ui.label(RichText::new(format!("{}{}", if v["about"] == true { "about " } else { "" }, money(f(v, "amount"), &cur))).font(semi(15.5)));
                let note = if s(v, "kind") == "own" { "your price".to_string() } else { format!("{}typical price, {}", if v["used"] == true { "used, " } else { "" }, s(v, "date")) };
                small(ui, note);
                if !s(v, "source").is_empty() && kit::link(ui, "source") { crate::hw::open_page(s(v, "source")); }
            } else { small(ui, "No price yet"); }
            if kit::link(ui, if v.is_object() { "Change" } else { "Enter price" }) { self.price = Some((id, String::new())); }
        });
    }
    fn advice(&mut self, ui: &mut Ui, c: &mut Common, id: i64) {
        let (core, u, used) = (c.core.clone(), self.use_.clone(), self.used);
        self.report.want(ui.ctx(), format!("{id}/{u}/{used}/{}", c.refresh), move || text(core.report(id, &u, used)));
        let p = pal(ui);
        if !self.report.error.is_empty() { notice(ui, p.bad, &self.report.error); }
        let Some(r) = self.report.value.clone() else { ui.spinner(); return };
        let (a, pc) = (&r["advice"], &r["pc"]);
        let missing: Vec<&str> = [("cpu", "processors"), ("gpu", "graphics chips")].into_iter().filter(|k| !c.core.has_scores(k.0)).map(|k| k.1).collect();
        if !missing.is_empty() { notice(ui, p.acc, &format!("This program comes without benchmark scores for {}, so it cannot suggest them yet. Drop a CSV file with the columns category, name, score on this window, or enter scores on the Parts page.", missing.join(" and "))); }
        for x in a["fixes"].as_array().into_iter().flatten() { notice(ui, p.warn, &format!("Free improvement or fix: {}", x.as_str().unwrap_or(""))); }
        card(ui, |ui| {
            ui.horizontal_wrapped(|ui| { number(ui, "This PC now", &format!("{:.0}", f(a, "value")), p.ink); ui.add_space(10.0); ui.label(kit::bold(s(a, "level"), 18.0)); dim(ui, "100 is a current mid-range PC"); });
            columns(ui, 200.0, 4, |ui, i| {
                let k = ["cpu", "gpu", "ram", "disk"][i];
                let x = &a["parts"][k];
                let slow = s(a, "slowest") == k;
                small(ui, format!("{}{}", part_word(k), if slow { ", holds the PC back most" } else { "" }));
                let name = match k { "cpu" => s(&pc["cpu"], "name").to_string(), "gpu" => s(&pc["gpu"], "name").to_string(), "ram" => { let n = f(pc, "sticks"); format!("{} GB {}{}", plain(f(pc, "ramGB")), s(pc, "ramType"), if n == 0.0 { String::new() } else { format!(", {n} stick{}", if n == 1.0 { "" } else { "s" }) }) }, _ => match s(pc, "disk") { "nvme" => "NVMe SSD", "sata" => "SATA SSD", "hdd" => "Hard disk", _ => "Not known" }.into() };
                let w = ui.available_width();
                bar(ui, x["score"].as_f64().unwrap_or(0.0) as f32 / 100.0, if slow { p.warn } else { p.acc }, w, 8.0);
                ui.label(name);
                if k == "cpu" || k == "gpu" { if kit::link(ui, "Not right?") { self.fix = Some((if k == "cpu" { "cpuId" } else { "gpuId" }, String::new())); } }
            });
            let board = r["pc"]["board"]["name"].as_str().unwrap_or(s(pc, "boardName")).to_string();
            ui.horizontal_wrapped(|ui| { dim(ui, format!("Motherboard: {}{}", if board.is_empty() { "not known" } else { &board }, pc["platform"].as_str().map_or(String::new(), |x| format!(", {x}")))); if kit::link(ui, "Not right?") { self.fix = Some(("boardId", String::new())); } });
        });
        let plans = a["plans"].as_array().cloned().unwrap_or_default();
        let best = f(a, "best") as usize;
        ui.checkbox(&mut self.used, "Include used parts (cheaper, often without warranty)");
        if plans.len() < 2 { card(ui, |ui| { ui.label(kit::bold("Nothing worth buying", 17.0)); dim(ui, "For this use, no part that fits your motherboard gives a clear gain. That is good news: keep your money."); }); }
        else {
            let mut i = self.plan.unwrap_or(best).min(plans.len() - 1);
            let cur = c.core.currency();
            card(ui, |ui| {
                ui.horizontal(|ui| { ui.label(kit::bold("Your budget", 17.0)); if i == best { chip(ui, p.ok, "Best value"); } else if ui.button("Back to best value").clicked() { self.plan = None; i = best; } });
                ui.spacing_mut().slider_width = (ui.available_width() - 40.0).min(700.0);
                if ui.add(egui::Slider::new(&mut i, 0..=plans.len() - 1).show_value(false)).changed() { self.plan = Some(i); }
                let pl = &plans[i];
                ui.horizontal_wrapped(|ui| { number(ui, "Cost", &pl["cost"].as_f64().map_or("prices missing".into(), |v| money(v, &cur)), p.ink); ui.add_space(20.0); number(ui, "Performance", &gain(f(pl, "gain")), if f(pl, "gain") > 0.0 { p.ok } else { p.mut_ }); ui.add_space(20.0); number(ui, "New level", &format!("{:.0}  {}", f(pl, "value"), s(pl, "level")), p.ink); });
            });
            let steps = plans[i]["steps"].as_array().cloned().unwrap_or_default();
            if steps.is_empty() { dim(ui, "Move the slider to the right to see what more money buys."); }
            for (n, st) in steps.iter().enumerate() {
                card(ui, |ui| {
                    ui.horizontal(|ui| { ui.label(kit::bold(format!("{}. {}", n + 1, s(st, "name")), 16.0)); dim(ui, part_word(s(st, "part"))); ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { ui.label(RichText::new(gain(f(st, "step"))).font(egui::FontId::monospace(17.0)).color(p.ok)); }); });
                    self.price(ui, c, f(st, "partId") as i64, &st["price"]);
                    if st["extra"].is_object() { dim(ui, format!("Also needed: {}{}", s(&st["extra"], "name"), st["extra"]["amount"].as_f64().map_or(String::new(), |v| format!(", {}", money(v, &cur))))); }
                    checks(ui, &st["checks"]);
                    if st["estimated"] == true { small(ui, "Its speed is estimated from its specifications."); }
                });
            }
        }
        if a["cpuStuck"] == true { dim(ui, "Your processor is already near the fastest that this motherboard takes, so none is suggested."); }
        let un = a["unpriced"].as_array().cloned().unwrap_or_default();
        if !un.is_empty() { egui::CollapsingHeader::new("Parts without a price").show(ui, |ui| for x in &un { ui.horizontal(|ui| { ui.label(s(x, "name")); dim(ui, gain(f(x, "gain"))); self.price(ui, c, f(x, "id") as i64, &Value::Null); }); }); }
        self.unseen(ui, c, id, &r["overrides"]);
    }
    /// What a scan cannot find out
    fn unseen(&mut self, ui: &mut Ui, c: &mut Common, id: i64, o: &Value) {
        egui::CollapsingHeader::new("Details the scan cannot see").default_open(o["psuWatts"].is_null()).show(ui, |ui| {
            for (label, key, unit) in [("Power supply", "psuWatts", "W"), ("Space for a graphics card", "caseGpuMm", "mm")] {
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(vec2(200.0, 24.0), egui::Layout::left_to_right(egui::Align::Center), |ui| { ui.set_min_width(200.0); dim(ui, label); });
                    let t = if key == "psuWatts" { &mut self.psu } else { &mut self.room };
                    let known = o[key].as_f64().map(plain);
                    let r = ui.add(egui::TextEdit::singleline(t).desired_width(80.0).hint_text(known.clone().unwrap_or("not set".into())));
                    dim(ui, unit);
                    if (ui.button("Save").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))) && !t.trim().is_empty() { let r = text(c.core.correct(id, key, &json!(t.trim()))); t.clear(); if c.answer(ui, r).is_some() { c.refresh += 1; } }
                    if known.is_some() && ui.button("Clear").clicked() { let _ = c.core.correct(id, key, &Value::Null); c.refresh += 1; }
                });
            }
            small(ui, "The watts are on a label on the power supply. Measure the space from the slot cover to the first obstacle.");
        });
    }
    /// Search window to correct a part the scan got wrong
    fn fix_window(&mut self, ui: &mut Ui, c: &mut Common, id: i64) {
        let Some((key, mut find)) = self.fix.clone() else { return };
        let cat = match key { "cpuId" => "cpu", "gpuId" => "gpu", _ => "motherboard" };
        let mut done = false;
        let m = egui::Modal::new(egui::Id::unique("fix")).show(ui.ctx(), |ui| {
            ui.set_width(460.0);
            ui.label(kit::bold("Which one do you have?", 17.0));
            ui.add(egui::TextEdit::singleline(&mut find).hint_text("Type part of the name").desired_width(f32::INFINITY)).request_focus();
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| for x in c.core.cat.search(cat, &find, "", 1, 30, false).map(|r| r.3).unwrap_or_default() { if ui.selectable_label(false, &x.name).clicked() { let r = text(c.core.correct(id, key, &json!(x.id))); c.answer(ui, r); done = true; } });
            ui.horizontal(|ui| { if ui.button("Use what the scan found").clicked() { let _ = c.core.correct(id, key, &Value::Null); done = true; } if ui.button("Cancel").clicked() { done = true; } });
        });
        if m.should_close() || done { self.fix = None; c.refresh += u64::from(done); } else { self.fix = Some((key, find)); }
    }
    fn builder(&mut self, ui: &mut Ui, c: &mut Common, id: i64) {
        let p = pal(ui);
        let cur = c.core.currency();
        let (core, u, picks) = (c.core.clone(), self.use_.clone(), self.picks.clone());
        let key = format!("{id}/{u}/{picks:?}/{}", c.refresh);
        self.build.want(ui.ctx(), key.clone(), move || text(core.build(id, &u, &picks)));
        if let Some(b) = self.build.value.clone() {
            card(ui, |ui| {
                ui.horizontal_wrapped(|ui| { number(ui, "Now", &format!("{:.0}", f(&b["from"], "value")), p.ink); ui.add_space(16.0); number(ui, "With your parts", &format!("{:.0}  {}", f(&b["to"], "value"), s(&b["to"], "level")), p.ink); ui.add_space(16.0); number(ui, "Performance", &gain(f(&b, "gain")), if f(&b, "gain") > 0.0 { p.ok } else { p.mut_ }); ui.add_space(16.0); number(ui, "Total", &format!("{}{}", money(f(&b, "price"), &cur), if f(&b, "unpriced") > 0.0 { " + ?" } else { "" }), p.ink); if let Some(w) = b["watts"].as_f64() { ui.add_space(16.0); number(ui, "Power supply needed", &format!("{w:.0} W"), p.ink); } });
                let items = b["items"].as_array().cloned().unwrap_or_default();
                if items.is_empty() { dim(ui, "Nothing chosen yet. Pick parts below and see what they do."); }
                for x in &items {
                    let (k, w) = mark(&p, s(x, "verdict"));
                    ui.horizontal(|ui| { chip(ui, k, w); ui.label(kit::bold(s(x, "name"), 14.5)); dim(ui, s(x, "type")); if ui.small_button("Remove").clicked() { let i = f(x, "id") as i64; self.picks.retain(|y| *y != i); } });
                    if s(x, "verdict") != "ok" { checks(ui, &x["checks"]); }
                }
            });
        }
        let cats: Vec<(String, &str)> = BUILD_CATEGORIES.iter().filter(|k| self.other_board || **k != "motherboard").filter_map(|k| Some((k.to_string(), category(k)?.label.as_str()))).collect();
        if choice(ui, &mut self.cat, &cats) { self.page = 1; self.list.value = None; }
        ui.checkbox(&mut self.other_board, "Let me also change the motherboard");
        if !self.other_board && self.cat == "motherboard" { self.cat = "cpu".into(); }
        ui.horizontal_wrapped(|ui| {
            let n = |k: &str| self.list.value.as_ref().map_or(String::new(), |v| format!(" ({})", f(&v["counts"], k)));
            let all = [("ok", "Compatible"), ("check", "Needs a check"), ("bad", "Not compatible"), ("all", "All")].map(|(k, t)| (k, format!("{t}{}", if k == "all" { String::new() } else { n(k) })));
            let mut hit = false;
            for (k, t) in &all { let on = self.show == *k; let color = if *k == "all" { p.ink } else { mark(&p, k).0 }; if ui.add(egui::Button::new(RichText::new(t).color(color)).stroke(Stroke::new(if on { 2.0 } else { 1.0 }, if on { color } else { p.line }))).clicked() { self.show = k.to_string(); hit = true; } }
            if hit { self.page = 1; }
        });
        ui.horizontal_wrapped(|ui| {
            if ui.add(egui::TextEdit::singleline(&mut self.find).hint_text("Search").desired_width(220.0)).changed() { self.page = 1; }
            egui::ComboBox::from_id_salt("sort").selected_text(match self.sort.as_str() { "gain" => "Fastest first", "price" => "Cheapest first", "name" => "By name", "suggested" => "Suggested first", _ => "Best value first" }).show_ui(ui, |ui| for (k, t) in [("value", "Best value first"), ("gain", "Fastest first"), ("price", "Cheapest first"), ("suggested", "Suggested first"), ("name", "By name")] { ui.selectable_value(&mut self.sort, k.to_string(), t); });
        });
        let (core, u, picks, cat, q) = (c.core.clone(), self.use_.clone(), self.picks.clone(), self.cat.clone(), Query { show: self.show.clone(), text: self.find.clone(), sort: self.sort.clone(), min_gain: 0.0, max_price: 0.0, page: self.page });
        self.list.want(ui.ctx(), format!("{key}/{cat}/{}/{}/{}/{}", self.show, self.find, self.sort, self.page), move || text(core.browse(id, &u, &cat, &picks, &q)));
        if !self.list.error.is_empty() { notice(ui, p.bad, &self.list.error); }
        let Some(v) = self.list.value.clone() else { ui.spinner(); return };
        let items = v["items"].as_array().cloned().unwrap_or_default();
        if items.is_empty() { card(ui, |ui| dim(ui, "Nothing here. Try another filter, or add parts on the Parts page.")); }
        for x in &items {
            let (i, (k, w)) = (f(x, "id") as i64, mark(&p, s(x, "verdict")));
            let on = self.picks.contains(&i);
            let r = egui::Frame::NONE.fill(p.panel).stroke(Stroke::new(1.0, if on { p.acc } else { p.line })).corner_radius(8).inner_margin(egui::Margin { left: 18, right: 14, top: 11, bottom: 11 }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| { ui.label(kit::bold(s(x, "name"), 15.0)); chip(ui, k, w); if x["recommend"] == true { small(ui, "suggested"); }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { if on { if ui.button("Remove").clicked() { self.picks.retain(|y| *y != i); } } else if ui.button("Choose").clicked() { let place = crate::advisor::compat::slot_of(s(x, "category")).to_string(); let core = c.core.clone(); self.picks.retain(|y| core.cat.get(*y).ok().flatten().is_none_or(|q| crate::advisor::compat::slot_of(&q.category) != place)); self.picks.push(i); } if let Some(g) = x["gain"].as_f64() { ui.label(RichText::new(format!("{}{}", if x["estimated"] == true { "~" } else { "" }, gain(g))).font(egui::FontId::monospace(15.0)).color(if g > 0.0 { p.ok } else { p.mut_ })); } }); });
                self.price(ui, c, i, &x["price"]);
                checks(ui, &x["checks"]);
            }).response.rect;
            ui.painter().rect_filled(egui::Rect::from_min_size(r.min + vec2(0.0, 8.0), vec2(4.0, r.height() - 16.0)), 2.0, k);
        }
        pager(ui, &mut self.page, f(&v, "total") as usize, f(&v, "size") as usize);
    }
}
pub fn pager(ui: &mut Ui, page: &mut usize, total: usize, size: usize) {
    let pages = total.div_ceil(size.max(1)).max(1);
    if pages > 1 { ui.horizontal(|ui| { if ui.add_enabled(*page > 1, egui::Button::new("Previous")).clicked() { *page -= 1; } dim(ui, format!("Page {page} of {pages}, {total} parts")); if ui.add_enabled(*page < pages, egui::Button::new("Next")).clicked() { *page += 1; } }); }
}
