use super::{Common, Later, kit::{self, *}, s, scan_picker, text};
use eframe::egui::Ui;
use serde_json::Value;
#[derive(Default)]
pub struct Page { sheet: Later<Value>, tab: usize, pick: usize }
impl Page {
    pub fn show(&mut self, ui: &mut Ui, c: &mut Common) {
        title(ui, "Hardware", "Everything the PC says about its parts. A note in brackets marks a value that was not read from the hardware.");
        scan_picker(ui, c);
        let Some(id) = c.scan else { return };
        let core = c.core.clone();
        self.sheet.want(ui.ctx(), format!("{id}/{}", c.refresh), move || text(core.hardware(id)));
        if !self.sheet.error.is_empty() { notice(ui, pal(ui).bad, &self.sheet.error); }
        let Some(h) = &self.sheet.value else { return };
        let Some(tabs) = h["tabs"].as_array() else { dim(ui, "This older scan has no hardware details. Scan the PC again."); return };
        let names: Vec<(usize, &str)> = tabs.iter().enumerate().map(|(i, t)| (i, s(t, "label"))).collect();
        if choice(ui, &mut self.tab, &names) { self.pick = 0; }
        let t = &tabs[self.tab.min(tabs.len() - 1)];
        let list: Vec<&Value> = t["sections"].as_array().into_iter().flatten().filter(|x| x["rows"].as_array().is_some_and(|r| !r.is_empty()) || x["table"].is_object()).collect();
        let one = t["choose"].is_string() && list.len() > 1;
        self.pick = self.pick.min(list.len().saturating_sub(1));
        if one { let n: Vec<(usize, &str)> = list.iter().enumerate().map(|(i, x)| (i, s(x, "title"))).collect(); ui.horizontal_wrapped(|ui| { dim(ui, s(t, "choose")); choice(ui, &mut self.pick, &n); }); }
        for (i, x) in list.iter().enumerate().filter(|(i, _)| !one || *i == self.pick) {
            card(ui, |ui| {
                ui.label(kit::bold(s(x, "title"), 16.0));
                let g = |r: &Value, i: usize| r[i].as_str().unwrap_or("").to_string();
                let rows: Vec<_> = x["rows"].as_array().into_iter().flatten().map(|r| (g(r, 0), g(r, 1), g(r, 2))).collect();
                facts(ui, &format!("f{}{i}", self.tab), &rows);
                if x["table"].is_object() { ui.add_space(6.0); let line = |v: &Value| v.as_array().into_iter().flatten().map(|c| c.as_str().unwrap_or("").to_string()).collect::<Vec<_>>(); table(ui, &format!("t{}{i}", self.tab), &line(&x["table"]["head"]), &x["table"]["rows"].as_array().into_iter().flatten().map(line).collect::<Vec<_>>()); }
            });
        }
        if list.is_empty() { card(ui, |ui| dim(ui, "Nothing was reported for this part.")); }
        for n in t["notes"].as_array().into_iter().flatten().filter_map(|n| n.as_str()).filter(|n| !n.is_empty()) { dim(ui, n); }
        ui.add_space(4.0);
        if ui.button("Copy this page as text").clicked() { let one = serde_json::json!({"tabs": [t]}); ui.ctx().copy_text(crate::hw::report(&one)); c.say(ui, "Copied.", false); }
    }
}
