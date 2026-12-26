use super::{Common, Later, kit::{self, *}, theme};
use crate::hw::{self, data_folder, deep};
#[cfg(windows)] use eframe::egui;
use eframe::egui::Ui;
#[derive(Default)]
pub struct Page { modules: Later<usize>, clicks: u32 }
impl Page {
    pub fn show(&mut self, ui: &mut Ui, c: &mut Common) {
        let p = pal(ui);
        title(ui, "Settings", "");
        card(ui, |ui| {
            ui.label(kit::bold("Processor sensors", 16.0));
            let d = deep::get();
            if d.ready() { notice(ui, p.ok, &d.status); } else if c.now.temp_source == "processor" { notice(ui, p.ok, "The processor temperature is read by the system's own driver."); }
            #[cfg(windows)] self.windows_sensors(ui, c);
            #[cfg(unix)] if !d.ready() { dim(ui, &d.status); dim(ui, "Temperature, clocks and load work without root. Root is given up again right after the sensors are open."); }
        });
        card(ui, |ui| {
            ui.label(kit::bold("Display", 16.0));
            ui.horizontal_wrapped(|ui| { dim(ui, "Colors"); if choice(ui, &mut c.prefs.theme, &[("system".to_string(), "Same as system"), ("light".into(), "Light"), ("dark".into(), "Dark")]) { theme(ui.ctx(), &c.prefs.theme); c.save_prefs(); } });
            ui.horizontal_wrapped(|ui| { dim(ui, "Temperature"); if choice(ui, &mut c.prefs.fahrenheit, &[(false, "°C"), (true, "°F")]) { c.save_prefs(); } });
            ui.horizontal(|ui| { dim(ui, "Text size"); let mut z = ui.ctx().zoom_factor(); if ui.button("Smaller").clicked() { z -= 0.1; } if ui.button("Larger").clicked() { z += 0.1; } if (z - ui.ctx().zoom_factor()).abs() > 0.01 { ui.ctx().set_zoom_factor(z.clamp(0.7, 2.0)); } });
        });
        card(ui, |ui| {
            ui.label(kit::bold("Saved scans", 16.0));
            for (i, n) in c.scans.value.clone().unwrap_or_default() { ui.horizontal(|ui| { ui.label(n); if ui.small_button("Delete").clicked() { let _ = c.core.delete_scan(i); c.refresh += 1; } }); }
            dim(ui, "To look at another PC: copy this program there, run \"pc-advisor --scan\", and drop the scan.json it makes onto this window.");
        });
        card(ui, |ui| {
            ui.label(kit::bold("Data", 16.0));
            ui.horizontal(|ui| { ui.label(data_folder().to_string_lossy()); if ui.button("Open folder").clicked() { hw::open_page(&data_folder().to_string_lossy()); } });
            dim(ui, format!("Version {}. Everything stays on this PC. The internet is used only when you import parts or set up the sensor driver.", env!("CARGO_PKG_VERSION")));
        });
    }
    #[cfg_attr(unix, allow(dead_code))]
    fn windows_sensors(&mut self, ui: &mut Ui, c: &mut Common) {
        let _ = &c;
        #[cfg(windows)] {
            let p = pal(ui);
            let (driver, files, admin) = (hw::win::driver_installed(), deep::modules_present(), hw::win::is_admin());
            if deep::get().ready() { return; }
            dim(ui, "Windows does not show processor temperature, voltage and power to programs. PawnIO is a small, free, open source signed driver that makes them readable. This program only reads with it. Three steps:");
            let step = |ui: &mut Ui, n: u32, done: bool, t: &str| { ui.horizontal(|ui| { chip(ui, if done { p.ok } else { p.mut_ }, if done { "Done" } else { "To do" }); ui.label(kit::bold(format!("{n}. {t}"), 14.5)); }); };
            step(ui, 1, driver, "Install the PawnIO driver");
            if !driver { ui.horizontal(|ui| { if ui.button("Install with winget").clicked() && !hw::win::run_in_terminal("winget install --id namazso.PawnIO -e") { c.say(ui, "The terminal could not be opened. Use the website instead.", true); } if ui.button("Open pawnio.eu").clicked() { hw::open_page("https://pawnio.eu"); } small(ui, "winget opens a window and asks before it installs."); }); }
            step(ui, 2, files, "Get the signed read modules for your processor");
            if !files {
                if self.clicks > 0 { self.modules.want(ui.ctx(), self.clicks.to_string(), || crate::core::get_modules("https://api.github.com/repos/namazso/PawnIO.Modules/releases/latest")); }
                ui.horizontal(|ui| { if ui.add_enabled(!self.modules.loading(), egui::Button::new(if self.modules.loading() { "Downloading…" } else { "Download from the PawnIO project" })).clicked() { self.clicks += 1; } });
                if !self.modules.error.is_empty() { notice(ui, p.bad, &format!("{} You can also get them by hand: see README.", self.modules.error)); }
            }
            step(ui, 3, admin && driver && files, "Start this program as administrator");
            if ui.add_enabled(driver && files, egui::Button::new("Restart as administrator")).clicked() { if hw::win::restart_as_admin() { ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close); } else { c.say(ui, "It was not started as administrator.", true); } }
        }
        #[cfg(unix)] { let _ = (&self.modules, self.clicks, ui); }
    }
}
