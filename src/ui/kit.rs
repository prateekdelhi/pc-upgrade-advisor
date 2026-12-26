//! Colors, text styles and the small set of widgets every page is built from.
use crate::health::State;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Pos2, Rect, Response, RichText, Sense, Stroke, Ui, pos2, vec2};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Pal { pub bg: Color32, pub rail: Color32, pub panel: Color32, pub sunk: Color32, pub line: Color32, pub ink: Color32, pub mut_: Color32, pub acc: Color32, pub on: Color32, pub ok: Color32, pub warn: Color32, pub bad: Color32, pub lines: [Color32; 3] }
const fn c(h: u32) -> Color32 { Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8) }
const DARK: Pal = Pal { bg: c(0x10141b), rail: c(0x0b0e14), panel: c(0x181e27), sunk: c(0x0f1319), line: c(0x2a323e), ink: c(0xe7ebf1), mut_: c(0x9aa6b6), acc: c(0x5b9dff), on: c(0x081222), ok: c(0x45cf92), warn: c(0xf2b63c), bad: c(0xff7468), lines: [c(0x5b9dff), c(0xc58bff), c(0x3fc7c9)] };
const LIGHT: Pal = Pal { bg: c(0xf2f4f8), rail: c(0xe7ebf1), panel: c(0xffffff), sunk: c(0xeef1f5), line: c(0xd5dce5), ink: c(0x18202b), mut_: c(0x566274), acc: c(0x1b64d8), on: c(0xffffff), ok: c(0x0f7a4b), warn: c(0x8f5a00), bad: c(0xc22f1d), lines: [c(0x1b64d8), c(0x8a3fd1), c(0x0b7f86)] };
pub fn pal(ui: &Ui) -> Pal { if ui.visuals().dark_mode { DARK } else { LIGHT } }
impl Pal { pub fn state(&self, s: State) -> Color32 { match s { State::Ok => self.ok, State::Note => self.acc, State::Unknown => self.mut_, State::Warn => self.warn, State::Bad => self.bad } } pub fn heat(&self, t: f64, limit: f64) -> Color32 { if t >= limit - 5.0 { self.bad } else if t >= limit - 18.0 { self.warn } else { self.ink } } }
pub fn state_word(s: State) -> &'static str { match s { State::Ok => "Good", State::Note => "Tip", State::Unknown => "Not known", State::Warn => "Check", State::Bad => "Problem" } }

pub fn setup(ctx: &egui::Context) {
    let mut f = FontDefinitions::empty();
    for (n, d) in [("text", &include_bytes!("../../assets/Inter_400Regular.ttf")[..]), ("semi", &include_bytes!("../../assets/Inter_600SemiBold.ttf")[..]), ("mono", &include_bytes!("../../assets/JetBrainsMono_500Medium.ttf")[..])] { f.font_data.insert(n.into(), Arc::new(FontData::from_static(d))); }
    f.families.insert(FontFamily::Proportional, vec!["text".into(), "mono".into()]);
    f.families.insert(FontFamily::Monospace, vec!["mono".into(), "text".into()]);
    f.families.insert(FontFamily::Name("semi".into()), vec!["semi".into(), "mono".into()]);
    ctx.set_fonts(f);
    for (theme, p) in [(egui::Theme::Dark, DARK), (egui::Theme::Light, LIGHT)] {
        ctx.style_mut_of(theme, |s| {
            use egui::TextStyle::*;
            s.text_styles = [(Small, 12.5), (Body, 14.5), (Button, 14.5), (Heading, 24.0)].into_iter().map(|(k, n)| (k, FontId::proportional(n))).chain([(Monospace, FontId::monospace(14.0))]).collect();
            s.spacing.item_spacing = vec2(10.0, 8.0);
            s.spacing.button_padding = vec2(13.0, 7.0);
            s.spacing.interact_size.y = 32.0;
            s.spacing.slider_width = 240.0;
            s.spacing.scroll = egui::style::ScrollStyle::solid();
            let v = &mut s.visuals;
            v.panel_fill = p.bg; v.window_fill = p.panel; v.extreme_bg_color = p.sunk; v.faint_bg_color = p.sunk; v.override_text_color = Some(p.ink); v.hyperlink_color = p.acc; v.window_stroke = Stroke::new(1.0, p.line);
            v.selection.bg_fill = p.acc.gamma_multiply(0.35); v.selection.stroke = Stroke::new(1.0, p.acc); v.weak_text_color = Some(p.mut_);
            let r = CornerRadius::same(6);
            for (w, fill, edge) in [(&mut v.widgets.noninteractive, p.panel, p.line), (&mut v.widgets.inactive, p.panel, p.line), (&mut v.widgets.hovered, p.panel, p.acc), (&mut v.widgets.active, p.sunk, p.acc), (&mut v.widgets.open, p.panel, p.acc)] { w.corner_radius = r; w.bg_fill = fill; w.weak_bg_fill = fill; w.bg_stroke = Stroke::new(1.0, edge); w.fg_stroke = Stroke::new(1.0, p.ink); w.expansion = 0.0; }
            v.widgets.inactive.bg_fill = p.line;
        });
    }
}
pub fn semi(n: f32) -> FontId { FontId::new(n, FontFamily::Name("semi".into())) }
pub fn bold(t: impl Into<String>, n: f32) -> RichText { RichText::new(t).font(semi(n)) }
pub fn dim(ui: &mut Ui, t: impl Into<String>) -> Response { let p = pal(ui); ui.label(RichText::new(t).color(p.mut_)) }
pub fn small(ui: &mut Ui, t: impl Into<String>) -> Response { let p = pal(ui); ui.label(RichText::new(t).size(12.5).color(p.mut_)) }
pub fn link(ui: &mut Ui, t: &str) -> bool { let p = pal(ui); ui.link(RichText::new(t).size(13.0).color(p.acc)).clicked() }
pub fn title(ui: &mut Ui, t: &str, sub: &str) { ui.label(bold(t, 24.0)); if !sub.is_empty() { dim(ui, sub); } ui.add_space(6.0); }
/// A bordered area that fills the width
pub fn card<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R { let p = pal(ui); egui::Frame::NONE.fill(p.panel).stroke(Stroke::new(1.0, p.line)).corner_radius(8).inner_margin(16).show(ui, |ui| { ui.set_width(ui.available_width()); f(ui) }).inner }
pub fn main_button(ui: &mut Ui, on: bool, t: &str) -> bool { let p = pal(ui); ui.add_enabled(on, egui::Button::new(RichText::new(t).font(semi(14.5)).color(p.on)).fill(p.acc).stroke(Stroke::NONE)).clicked() }
pub fn choice<T: PartialEq + Clone>(ui: &mut Ui, now: &mut T, all: &[(T, &str)]) -> bool {
    let (p, mut hit) = (pal(ui), false);
    ui.horizontal_wrapped(|ui| { ui.spacing_mut().item_spacing.x = 6.0; for (v, t) in all { let on = now == v; let b = if on { egui::Button::new(RichText::new(*t).color(p.on)).fill(p.acc) } else { egui::Button::new(*t) }; if ui.add(b).clicked() && !on { *now = v.clone(); hit = true; } } });
    hit
}
/// Word with a dot, so the state never depends on color alone
pub fn chip(ui: &mut Ui, color: Color32, word: &str) {
    ui.horizontal(|ui| { ui.spacing_mut().item_spacing.x = 6.0; ui.spacing_mut().interact_size.y = 18.0; let (r, _) = ui.allocate_exact_size(vec2(9.0, 16.0), Sense::hover()); ui.painter().circle_filled(r.center(), 4.5, color); ui.label(RichText::new(word).font(semi(13.5)).color(color)); });
}
pub fn bar(ui: &mut Ui, share: f32, color: Color32, w: f32, h: f32) { let p = pal(ui); let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover()); ui.painter().rect_filled(r, h / 2.0, p.line); if share > 0.0 { ui.painter().rect_filled(Rect::from_min_size(r.min, vec2((w * share.clamp(0.0, 1.0)).max(h), h)), h / 2.0, color); } }
pub fn notice(ui: &mut Ui, color: Color32, t: &str) { egui::Frame::NONE.fill(color.gamma_multiply(0.13)).stroke(Stroke::new(1.0, color.gamma_multiply(0.5))).corner_radius(6).inner_margin(egui::Margin::symmetric(12, 9)).show(ui, |ui| { ui.set_width(ui.available_width()); ui.label(t); }); }
/// Label above a large number in fixed-width digits
pub fn number(ui: &mut Ui, label: &str, value: &str, color: Color32) { ui.vertical(|ui| { ui.spacing_mut().item_spacing.y = 1.0; small(ui, label); ui.label(RichText::new(value).font(FontId::monospace(20.0)).color(color)); }); }
/// Lays items out in equal columns that wrap with the window
pub fn columns(ui: &mut Ui, least: f32, n: usize, mut f: impl FnMut(&mut Ui, usize)) {
    let gap = 12.0;
    let k = (((ui.available_width() + gap) / (least + gap)).floor() as usize).clamp(1, n.max(1));
    let w = (ui.available_width() - gap * (k - 1) as f32) / k as f32;
    for row in (0..n).collect::<Vec<_>>().chunks(k) { ui.horizontal_top(|ui| { ui.spacing_mut().item_spacing.x = gap; for i in row { ui.allocate_ui_with_layout(vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| { ui.set_width(w); f(ui, *i); }); } }); ui.add_space(4.0); }
}
/// Half-circle dial. `mark` is where the danger zone begins.
pub fn dial(ui: &mut Ui, value: Option<f64>, max: f64, mark: Option<f64>, text: &str, label: &str, color: Color32) {
    let (p, size) = (pal(ui), vec2(168.0, 112.0));
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    let (mid, rad) = (pos2(r.center().x, r.top() + 88.0), 72.0);
    let arc = |a: f64, b: f64, w: f32, c: Color32| { let n = 48; let pts: Vec<Pos2> = (0..=n).map(|i| { let t = std::f64::consts::PI * (1.0 + a + (b - a) * f64::from(i) / f64::from(n)); mid + vec2(t.cos() as f32, t.sin() as f32) * rad }).collect(); ui.painter().add(egui::Shape::line(pts, Stroke::new(w, c))); };
    arc(0.0, 1.0, 9.0, p.line);
    if let Some(m) = mark { arc((m / max).clamp(0.0, 1.0), 1.0, 9.0, p.bad.gamma_multiply(0.35)); }
    if let Some(v) = value { arc(0.0, (v / max).clamp(0.005, 1.0), 9.0, color); }
    ui.painter().text(mid - vec2(0.0, 18.0), Align2::CENTER_CENTER, text, FontId::monospace(27.0), if value.is_some() { p.ink } else { p.mut_ });
    ui.painter().text(mid + vec2(0.0, 12.0), Align2::CENTER_CENTER, label, FontId::proportional(13.0), p.mut_);
}
pub struct Line<'a> { pub name: &'a str, pub color: Color32, pub points: Vec<(f64, f64)> }
/// Time graph of the last `span` seconds with readable scale and values under the pointer
pub fn graph(ui: &mut Ui, lines: &[Line], span: f64, range: (f64, f64), unit: &str, h: f32) {
    let p = pal(ui);
    ui.horizontal_wrapped(|ui| for l in lines { ui.spacing_mut().item_spacing.x = 6.0; let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover()); ui.painter().line_segment([r.left_center(), r.right_center()], Stroke::new(3.0, l.color)); small(ui, format!("{}  {}", l.name, l.points.last().map_or("–".into(), |x| format!("{:.0}{unit}", x.1)))); ui.add_space(8.0); });
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let paint = ui.painter_at(r.expand(1.0));
    let area = Rect::from_min_max(r.min + vec2(46.0, 6.0), r.max - vec2(4.0, 20.0));
    let end = lines.iter().filter_map(|l| l.points.last()).map(|x| x.0).fold(0.0, f64::max);
    let (lo, mut hi) = range;
    for (_, v) in lines.iter().flat_map(|l| &l.points) { hi = hi.max(*v); }
    let at = |t: f64, v: f64| pos2(area.right() - ((end - t) / span * f64::from(area.width())) as f32, area.bottom() - ((v - lo) / (hi - lo).max(1e-9) * f64::from(area.height())) as f32);
    for i in 0..=4 { let v = lo + (hi - lo) * f64::from(i) / 4.0; let y = at(end, v).y; paint.line_segment([pos2(area.left(), y), pos2(area.right(), y)], Stroke::new(1.0, p.line)); paint.text(pos2(area.left() - 7.0, y), Align2::RIGHT_CENTER, format!("{v:.0}"), FontId::proportional(11.5), p.mut_); }
    for (x, t) in [(area.left(), format!("{} ago", if span >= 60.0 { format!("{:.0} min", span / 60.0) } else { format!("{span:.0} s") })), (area.right(), "now".into())] { paint.text(pos2(x, area.bottom() + 5.0), if x == area.left() { Align2::LEFT_TOP } else { Align2::RIGHT_TOP }, t, FontId::proportional(11.5), p.mut_); }
    for l in lines { let pts: Vec<Pos2> = l.points.iter().filter(|x| x.0 >= end - span).map(|x| at(x.0, x.1.max(lo))).collect(); if pts.len() > 1 { paint.add(egui::Shape::line(pts, Stroke::new(2.0, l.color))); } }
    if let Some(m) = resp.hover_pos().filter(|m| area.contains(*m)) {
        let t = end - f64::from(area.right() - m.x) / f64::from(area.width()) * span;
        paint.line_segment([pos2(m.x, area.top()), pos2(m.x, area.bottom())], Stroke::new(1.0, p.mut_));
        let text: Vec<String> = lines.iter().filter_map(|l| { let x = l.points.iter().min_by(|a, b| (a.0 - t).abs().total_cmp(&(b.0 - t).abs()))?; ((x.0 - t).abs() < 3.0).then(|| format!("{}: {:.0}{unit}", l.name, x.1)) }).collect();
        if !text.is_empty() { resp.on_hover_text_at_pointer(format!("{:.0} s ago\n{}", end - t, text.join("\n"))); }
    }
}
pub fn spark(ui: &Ui, r: Rect, v: &[f64], max: f64, color: Color32) { if v.len() < 2 { return; } let n = v.len() - 1; let pts: Vec<Pos2> = v.iter().enumerate().map(|(i, x)| pos2(r.left() + r.width() * i as f32 / n as f32, r.bottom() - r.height() * (x / max).clamp(0.0, 1.0) as f32)).collect(); ui.painter().add(egui::Shape::line(pts, Stroke::new(1.5, color))); }
/// Two columns of facts; the third text is a small source note
pub fn facts(ui: &mut Ui, id: &str, rows: &[(String, String, String)]) { let p = pal(ui); let w = ui.available_width(); egui::Grid::new(id).num_columns(2).spacing(vec2(24.0, 7.0)).show(ui, |ui| for (a, b, c) in rows { ui.vertical(|ui| { ui.set_width((w * 0.3).clamp(120.0, 230.0)); ui.label(RichText::new(a).color(p.mut_)); }); ui.vertical(|ui| { ui.set_width((w * 0.7 - 40.0).max(120.0)); ui.spacing_mut().interact_size.y = 18.0; ui.horizontal_wrapped(|ui| { ui.label(b); if !c.is_empty() { small(ui, format!("({c})")); } }); }); ui.end_row(); }); }
pub fn table(ui: &mut Ui, id: &str, head: &[String], rows: &[Vec<String>]) { egui::ScrollArea::horizontal().id_salt(id).show(ui, |ui| { egui::Grid::new(id).striped(true).num_columns(head.len()).spacing(vec2(26.0, 9.0)).show(ui, |ui| { for h in head { small(ui, h.clone()); } ui.end_row(); for r in rows { for x in r { ui.label(if x.is_empty() { "–" } else { x }); } ui.end_row(); } }); }); }
/// 125000 -> "₹1,25,000"
pub fn money(v: f64, currency: &str) -> String {
    let d = format!("{:.0}", v.abs());
    let (mut out, inr) = (String::new(), currency == "INR");
    for (i, c) in d.chars().rev().enumerate() { if i == 3 || (i > 3 && if inr { (i - 3) % 2 == 0 } else { i % 3 == 0 }) { out.push(','); } out.push(c); }
    let n: String = out.chars().rev().collect();
    match currency { "INR" => format!("₹{n}"), "USD" => format!("${n}"), "EUR" => format!("€{n}"), "GBP" => format!("£{n}"), c => format!("{c} {n}") }
}
pub fn gain(g: f64) -> String { format!("{}{:.0}%", if g >= 0.0 { "+" } else { "" }, g * 100.0) }
#[cfg(test)]
#[test]
fn amounts() { assert_eq!((money(125_000.0, "INR"), money(999.0, "INR"), money(1_234_567.0, "USD"), money(12_345_678.0, "INR")), ("₹1,25,000".into(), "₹999".into(), "$1,234,567".into(), "₹1,23,45,678".into())); }
