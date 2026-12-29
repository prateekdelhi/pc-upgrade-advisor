//! What the motherboard supports: processors, memory, drives, cards.
use super::{Common, Later, kit::{self, *}, s, scan_picker, text};
use eframe::egui::{self, RichText, Ui};
use serde_json::Value;
#[derive(Default)]
pub struct Page { data: Later<Value>, typed: String, other: String, all: bool, bad: bool, find: String }
fn mark(p: &Pal, v: &str) -> (egui::Color32, &'static str) { match v { "ok" => (p.ok, "Compatible"), "check" => (p.warn, "Needs a check"), _ => (p.bad, "Not compatible") } }
impl Page {
    pub fn show(&mut self, ui: &mut Ui, c: &mut Common) {
        let p = pal(ui);
        title(ui, "Motherboard", "Which processors, memory, drives and graphics cards your board takes.");
        if self.other.is_empty() { scan_picker(ui, c); }
        ui.horizontal_wrapped(|ui| {
            dim(ui, "Another board");
            let r = ui.add(egui::TextEdit::singleline(&mut self.typed).hint_text("for example PRIME B460M-A or B550").desired_width(270.0));
            if (ui.button("Look up").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))) && !self.typed.trim().is_empty() { self.other = self.typed.trim().into(); self.data.value = None; }
            if !self.other.is_empty() && ui.button("Back to my board").clicked() { self.other.clear(); self.typed.clear(); self.data.value = None; }
        });
        let Some(id) = c.scan else { return };
        let (core, other) = (c.core.clone(), self.other.clone());
        self.data.want(ui.ctx(), format!("{id}/{other}/{}", c.refresh), move || text(core.board(id, &other)));
        if !self.data.error.is_empty() { notice(ui, p.bad, &self.data.error); return; }
        let Some(v) = self.data.value.clone() else { ui.spinner(); return };
        let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
        card(ui, |ui| {
            ui.label(kit::bold(s(&v, "name"), 20.0));
            let mut n = vec![("Chipset", v["chipset"].as_str().unwrap_or("Not known").to_string()), ("Socket", v["socket"].as_str().unwrap_or("Not known").to_string())];
            if let Some(b) = v["bios"].as_str() { n.push(("BIOS date", b.into())); }
            columns(ui, 190.0, n.len(), |ui, i| number(ui, n[i].0, &n[i].1, p.ink));
            if v["mobile"] == true { dim(ui, "In this type of PC the processor and graphics are soldered. Memory and the drive can often be changed."); }
            else if v["exact"] == true { dim(ui, "This exact board is in the parts catalogue."); }
            else if v["table"] == true { dim(ui, "This exact board is not in the catalogue, so some values are typical for its chipset and marked so. Import parts on the Parts page for exact values."); }
            else { notice(ui, p.warn, "The chipset of this board is not known, so only what your present parts reveal can be shown. Boards in ready-made PCs often hide it."); }
            let q: String = format!("{} CPU support list memory QVL", s(&v, "name")).split_whitespace().map(|w| w.chars().filter(|c| c.is_alphanumeric() || "-.".contains(*c)).collect::<String>()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("+");
            if kit::link(ui, "Search the maker's official support list") { crate::hw::open_page(&format!("https://www.google.com/search?q={q}")); }
        });
        let facts_of = |k: &str| list(k).iter().map(|r| (r[0].as_str().unwrap_or("").to_string(), r[1].as_str().unwrap_or("").to_string(), r[2].as_str().unwrap_or("").to_string())).collect::<Vec<_>>();
        if v["mobile"] != true { self.processors(ui, c, &v); }
        card(ui, |ui| {
            ui.label(kit::bold("Memory (RAM)", 17.0));
            for t in list("tips") { notice(ui, p.ok, t.as_str().unwrap_or("")); }
            let known = facts_of("ram");
            if known.is_empty() { dim(ui, "The memory type is not known for this board."); }
            facts(ui, "board-ram", &known);
            let kits = list("kits");
            if !kits.is_empty() { ui.add_space(4.0); ui.label(kit::bold("Memory that fits", 14.5)); let cur = c.core.currency(); columns(ui, 300.0, kits.len(), |ui, i| { ui.horizontal_wrapped(|ui| { ui.spacing_mut().interact_size.y = 18.0; ui.label(RichText::new("●").color(p.ok).size(10.0)); ui.label(s(&kits[i], "name")); if let Some(a) = kits[i]["price"]["amount"].as_f64() { dim(ui, money(a, &cur)); } }); }); }
        });
        for (k, t) in [("drives", "Drives"), ("cards", "Graphics and expansion cards"), ("rest", "Other")] { let f = facts_of(k); if !f.is_empty() { card(ui, |ui| { ui.label(kit::bold(t, 17.0)); facts(ui, &format!("board-{k}"), &f); }); } }
    }
    fn processors(&mut self, ui: &mut Ui, c: &Common, v: &Value) {
        let (p, cur) = (pal(ui), c.core.currency());
        card(ui, |ui| {
            ui.label(kit::bold("Processors", 17.0));
            for g in v["gens"].as_array().into_iter().flatten() { let (k, w) = mark(&p, s(g, "state")); ui.horizontal_wrapped(|ui| { chip(ui, k, w); ui.label(kit::bold(s(g, "name"), 14.5)); dim(ui, s(g, "text")); }); }
            let all = v["cpus"].as_array().cloned().unwrap_or_default();
            if all.is_empty() { dim(ui, if v["socket"].is_null() { "The socket is not known, so no processors can be listed." } else { "No processor in the catalogue matches this socket." }); return; }
            if let Some(best) = all.iter().find(|x| s(x, "state") != "bad" && x["score"].as_f64().is_some()) { ui.label(format!("Fastest that fits: {}", s(best, "name"))); }
            ui.horizontal_wrapped(|ui| { ui.add(egui::TextEdit::singleline(&mut self.find).hint_text("Search processor").desired_width(200.0)); ui.checkbox(&mut self.bad, "Also show same socket, not compatible"); });
            let words = self.find.to_lowercase();
            let list: Vec<&Value> = all.iter().filter(|x| (self.bad || s(x, "state") != "bad") && words.split_whitespace().all(|w| s(x, "name").to_lowercase().contains(w))).collect();
            let shown = if self.all { list.len() } else { list.len().min(14) };
            for x in &list[..shown] {
                let (k, w) = mark(&p, s(x, "state"));
                ui.horizontal(|ui| {
                    chip(ui, k, w);
                    ui.label(if x["yours"] == true { kit::bold(format!("{} (yours)", s(x, "name")), 14.5) } else { RichText::new(s(x, "name")) });
                    if let Some(f) = x["faster"].as_f64().filter(|f| x["yours"] != true && f.abs() > 0.02) { ui.label(RichText::new(gain(f)).color(if f > 0.0 { p.ok } else { p.mut_ })); }
                    if let Some(a) = x["price"]["amount"].as_f64() { dim(ui, money(a, &cur)); }
                    if s(x, "state") == "check" { small(ui, s(x, "text")); }
                });
            }
            if list.is_empty() { dim(ui, "Nothing found."); }
            if list.len() > 14 && ui.button(if self.all { "Show fewer".to_string() } else { format!("Show all {}", list.len()) }).clicked() { self.all = !self.all; }
            if v["entry"] == true { notice(ui, p.warn, "Entry-level chipset: these boards often have simple power circuits. The biggest models (i9, Ryzen 9 and K or X types) fit, but may run below their full speed."); }
            small(ui, if v["cpus"].as_array().is_some_and(|a| a.iter().any(|x| x["faster"].is_f64())) { "Percentages compare processor scores with yours. The best buy for your use is on the Upgrade page." } else { "The best buy for your use is on the Upgrade page." });
        });
    }
}
