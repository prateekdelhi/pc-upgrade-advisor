//! The parts catalogue: search, add, edit, import.
use super::{Common, Later, kit::{self, *}, s, text, upgrade::pager};
use crate::{advisor::imports::IMPORTERS, models::{as_text, categories, category}};
use eframe::egui::{self, RichText, Ui};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
#[derive(Clone, Default)]
struct Form { id: Option<i64>, category: String, name: String, brand: String, score: String, price: String, url: String, suggest: bool, specs: BTreeMap<String, String> }
pub struct Page { cat: String, find: String, filter: String, page: usize, list: Later<(i64, i64, Vec<Value>)>, form: Option<Form>, open: Option<i64>, accept: bool, folder: String, runs: Vec<Value>, looked: f64, refresh: u64, delete: Option<(i64, String)> }
impl Default for Page { fn default() -> Self { Page { cat: "gpu".into(), find: String::new(), filter: String::new(), page: 1, list: Default::default(), form: None, open: None, accept: false, folder: String::new(), runs: vec![], looked: -9.0, refresh: 0, delete: None } } }
impl Page {
    pub fn show(&mut self, ui: &mut Ui, c: &mut Common) {
        let p = pal(ui);
        title(ui, "Parts", "The parts used for advice. Add new ones yourself or import them with full specifications.");
        if self.form.is_some() { self.edit(ui, c); return; }
        let t = ui.input(|i| i.time);
        if t - self.looked > 1.0 { self.looked = t; let r = c.core.imports.runs().unwrap_or_default(); if self.runs.first().is_some_and(|x| x["state"] == "running") && r.first().is_some_and(|x| x["state"] != "running") { self.refresh += 1; c.refresh += 1; } self.runs = r; }
        self.import(ui, c);
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("cat").width(200.0).selected_text(category(&self.cat).map_or("", |c| &c.label)).show_ui(ui, |ui| for k in categories() { if ui.selectable_value(&mut self.cat, k.id.clone(), &k.label).changed() { self.page = 1; } });
            if ui.add(egui::TextEdit::singleline(&mut self.find).hint_text("Search").desired_width(240.0)).changed() { self.page = 1; }
            egui::ComboBox::from_id_salt("filter").selected_text(match self.filter.as_str() { "review" => "Waiting for review", "recommended" => "Suggested", "noscore" => "Without score", "estimated" => "Estimated score", "hidden" => "Hidden", _ => "All" }).show_ui(ui, |ui| for (k, t) in [("", "All"), ("review", "Waiting for review"), ("recommended", "Suggested"), ("noscore", "Without score"), ("estimated", "Estimated score"), ("hidden", "Hidden")] { if ui.selectable_value(&mut self.filter, k.to_string(), t).changed() { self.page = 1; } });
            if main_button(ui, true, "Add part") { self.form = Some(Form { category: self.cat.clone(), suggest: true, ..Default::default() }); }
            if ui.button("Export as CSV").clicked() { let r = text(c.core.export(&self.cat)); if let Some(f) = c.answer(ui, r) { c.say(ui, format!("Saved {}", f.display()), false); } }
        });
        let (core, cat, find, filter, page) = (c.core.clone(), self.cat.clone(), self.find.clone(), self.filter.clone(), self.page as i64);
        self.list.want(ui.ctx(), format!("{cat}/{find}/{filter}/{page}/{}/{}", self.refresh, c.refresh), move || text(core.cat.search(&cat, &find, &filter, page, 25, true).map(|(t, _, n, l)| (t, n, l.iter().map(|x| core.part(x)).collect()))));
        let Some((total, size, items)) = self.list.value.clone() else { ui.spinner(); return };
        if items.is_empty() { card(ui, |ui| dim(ui, "No parts found.")); }
        let cur = c.core.currency();
        for x in &items {
            let id = x["id"].as_i64().unwrap_or(0);
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(kit::bold(s(x, "name"), 15.0));
                    if x["recommend"] == true { small(ui, "suggested"); }
                    if s(x, "status") == "review" { chip(ui, p.warn, "Waiting for review"); }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(if self.open == Some(id) { "Less" } else { "Details" }).clicked() { self.open = if self.open == Some(id) { None } else { Some(id) }; }
                        if ui.button("Edit").clicked() { self.form = Some(form_of(x)); }
                        if let Some(a) = x["market"]["amount"].as_f64() { ui.label(money(a, &cur)); }
                        if let Some(n) = x["score"].as_f64() { dim(ui, format!("{}{n:.0}", if s(x, "scoreSource") == "estimated" { "~" } else { "" })); }
                    });
                });
                if s(x, "status") == "review" { ui.horizontal(|ui| for (t, r) in [("Accept", false), ("Accept and suggest", true)] { if ui.button(t).clicked() { let r = text(c.core.cat.review(id, r)); c.answer(ui, r); self.refresh += 1; } }); }
                if self.open == Some(id) {
                    let fields = category(s(x, "category"));
                    let rows: Vec<_> = x["specs"].as_object().into_iter().flatten().filter_map(|(k, v)| { let f = fields?.json["fields"].as_array()?.iter().find(|f| f["key"] == *k)?; let t = match v { Value::Array(a) => a.iter().map(as_text).collect::<Vec<_>>().join(", "), Value::Bool(b) => if *b { "Yes" } else { "No" }.into(), v => as_text(v) }; Some((s(f, "label").to_string(), format!("{t} {}", s(f, "unit")).trim().to_string(), String::new())) }).collect();
                    facts(ui, &format!("part{id}"), &rows);
                    ui.horizontal(|ui| { if s(x, "status") == "hidden" { if ui.button("Show again").clicked() { let _ = c.core.cat.restore(id); self.refresh += 1; } } else if ui.button("Delete").clicked() { self.delete = Some((id, s(x, "name").into())); } if !s(x, "url").is_empty() && kit::link(ui, "Maker's page") { crate::hw::open_page(s(x, "url")); } });
                }
            });
        }
        pager(ui, &mut self.page, total as usize, size as usize);
        if let Some((id, name)) = self.delete.clone() {
            let mut close = false;
            let m = egui::Modal::new(egui::Id::unique("delete")).show(ui.ctx(), |ui| { ui.set_width(360.0); ui.label(format!("Delete {name}?")); ui.horizontal(|ui| { if ui.add(egui::Button::new(RichText::new("Delete").color(p.bad))).clicked() { let r = text(c.core.cat.remove(id)); c.answer(ui, r); self.refresh += 1; close = true; } if ui.button("Cancel").clicked() { close = true; } }); });
            if close || m.should_close() { self.delete = None; }
        }
    }
    fn import(&mut self, ui: &mut Ui, c: &mut Common) {
        let p = pal(ui);
        let running = self.runs.first().is_some_and(|x| x["state"] == "running");
        if let Some(x) = self.runs.first() {
            let n = |k: &str| x[k].as_i64().unwrap_or(0);
            match s(x, "state") { "running" => { notice(ui, p.acc, &format!("Importing: {}", s(x, "message"))); ui.ctx().request_repaint_after(std::time::Duration::from_millis(500)); } "failed" => notice(ui, p.bad, &format!("The last import failed: {}", s(x, "message"))), _ => { small(ui, format!("Last import {}: {} added, {} updated. {}", s(x, "started_at").get(..10).unwrap_or(""), n("added"), n("updated"), s(x, "message"))); } }
        }
        egui::CollapsingHeader::new("Import parts").id_salt("import").show(ui, |ui| {
            let i = &IMPORTERS[0];
            ui.label(kit::bold(i.label, 15.0)); dim(ui, i.description);
            let ok = c.core.importer_accepted();
            if let Some(l) = i.license.as_ref().filter(|_| !ok) { dim(ui, l.summary); ui.horizontal(|ui| { ui.checkbox(&mut self.accept, format!("I accept the {} licence", l.name)); if kit::link(ui, "Read it") { crate::hw::open_page(l.url); } }); }
            ui.horizontal(|ui| { if ui.add_enabled(!running && (ok || self.accept), egui::Button::new("Import now")).clicked() { let f = Some(self.folder.trim().to_string()).filter(|f| !f.is_empty()); let r = text(c.core.imports.start(i.id, None, f, self.accept)); c.answer(ui, r); self.looked = -9.0; } let mut a = c.core.db.setting("autoUpdate") == true; if ui.checkbox(&mut a, "Repeat every week").changed() { let _ = c.core.db.set("autoUpdate", &json!(a)); } });
            ui.horizontal(|ui| { small(ui, "Already downloaded? Folder:"); ui.add(egui::TextEdit::singleline(&mut self.folder).desired_width(320.0)); });
            ui.add_space(6.0);
            let i = &IMPORTERS[1];
            ui.label(kit::bold(i.label, 15.0)); dim(ui, i.description);
            dim(ui, "Drop the .csv file onto this window. \"Export as CSV\" gives you a file with the right columns.");
        });
    }
    fn edit(&mut self, ui: &mut Ui, c: &mut Common) {
        let mut f = self.form.clone().unwrap();
        let Some(k) = category(&f.category) else { self.form = None; return };
        let (mut close, mut save) = (false, false);
        card(ui, |ui| {
            ui.label(kit::bold(if f.id.is_some() { "Edit part" } else { "Add part" }, 18.0));
            if f.id.is_none() { egui::ComboBox::from_id_salt("newcat").width(200.0).selected_text(&k.label).show_ui(ui, |ui| for x in categories() { if ui.selectable_value(&mut f.category, x.id.clone(), &x.label).changed() { f.specs.clear(); } }); }
            let line = |ui: &mut Ui, label: &str, v: &mut String, hint: &str| { small(ui, label); ui.add(egui::TextEdit::singleline(v).hint_text(hint).desired_width(f32::INFINITY)); };
            columns(ui, 260.0, 5, |ui, i| match i { 0 => line(ui, "Name", &mut f.name, "for example GeForce RTX 5060 Ti 16 GB"), 1 => line(ui, "Brand", &mut f.brand, ""), 2 => line(ui, "Price", &mut f.price, ""), 3 => line(ui, "Link", &mut f.url, "https://"), _ => if k.scored { line(ui, &format!("{} (empty = estimate)", k.score_label), &mut f.score, "") } });
            ui.checkbox(&mut f.suggest, "Suggest this part as an upgrade");
            ui.add_space(6.0);
            let list = k.json["fields"].as_array().cloned().unwrap_or_default();
            columns(ui, 220.0, list.len(), |ui, i| {
                let x = &list[i];
                let v = f.specs.entry(s(x, "key").into()).or_default();
                let unit = s(x, "unit");
                match s(x, "type") {
                    "bool" => { small(ui, s(x, "label")); let mut b = v == "true"; if ui.checkbox(&mut b, "Yes").changed() { *v = b.to_string(); } }
                    "select" => { small(ui, s(x, "label")); egui::ComboBox::from_id_salt(s(x, "key")).width(180.0).selected_text(if v.is_empty() { "–" } else { v.as_str() }.to_string()).show_ui(ui, |ui| { ui.selectable_value(v, String::new(), "–"); for o in x["options"].as_array().into_iter().flatten().filter_map(|o| o.as_str()) { ui.selectable_value(v, o.into(), o); } }); }
                    t => line(ui, &if unit.is_empty() { s(x, "label").to_string() } else { format!("{} ({unit})", s(x, "label")) }, v, if t == "list" { "separate with commas" } else { "" }),
                }
            });
            ui.horizontal(|ui| { save = main_button(ui, !f.name.trim().is_empty(), "Save"); close = ui.button("Cancel").clicked(); });
        });
        if save {
            let specs: Map<String, Value> = f.specs.iter().filter(|x| !x.1.trim().is_empty()).map(|(k, v)| (k.clone(), json!(v.trim()))).collect();
            let r = text(c.core.cat.save(&json!({"category": f.category, "name": f.name, "brand": f.brand, "score": f.score.trim(), "price": f.price.trim().replace(',', ""), "url": f.url.trim(), "recommend": f.suggest, "specs": specs}), f.id));
            if c.answer(ui, r).is_some() { close = true; self.refresh += 1; c.refresh += 1; c.say(ui, "Saved.", false); }
        }
        self.form = if close { None } else { Some(f) };
    }
}
fn form_of(x: &Value) -> Form {
    let t = |k: &str| as_text(&x[k]);
    Form { id: x["id"].as_i64(), category: t("category"), name: t("name"), brand: t("brand"), score: if s(x, "scoreSource") == "estimated" { String::new() } else { t("score") }, price: t("price"), url: t("url"), suggest: x["recommend"] == true, specs: x["specs"].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), match v { Value::Array(a) => a.iter().map(as_text).collect::<Vec<_>>().join(", "), v => as_text(v) })).collect() }
}
