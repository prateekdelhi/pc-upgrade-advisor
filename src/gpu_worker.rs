//! Graphics tests, run as a separate process with its own window. Prints one JSON line per half second.
//! Modes: "3d" checks every picture, "vram" checks graphics memory, "bench" measures calculation speed.
use eframe::{egui, egui_glow, glow::{self, HasContext}};
use serde_json::{Value, json};
use std::{collections::HashMap, io::Write, sync::Arc, time::{Duration, Instant}};

const SIZE: i32 = 1024;
const VERTEX: &str = "void main(){ vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2)); gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0); }";
/// A turning knot. `load` adds hidden work per pixel without changing the picture between runs.
const SCENE: &str = "uniform float t; uniform int load; out vec4 o;
float knot(vec3 p){ float a = atan(p.y, p.x), r = length(p.xy); vec2 q = vec2(r - 1.1, p.z); float k = a * 1.5; mat2 m = mat2(cos(k), -sin(k), sin(k), cos(k)); q = m * q; q.x = abs(q.x) - 0.42; float w = 0.17 + 0.02 * sin(a * 24.0); return (length(q) - w) * 0.6; }
void main(){
  vec2 u = (gl_FragCoord.xy - 512.0) / 512.0; vec3 e = vec3(0.0, 0.0, 4.2), d = normalize(vec3(u, -1.9));
  mat2 a = mat2(cos(t), -sin(t), sin(t), cos(t)); float b = 0.5; mat2 c = mat2(cos(b), -sin(b), sin(b), cos(b));
  float s = 0.0; int i; for(i = 0; i < 96; i++){ vec3 p = e + d * s; p.xz = a * p.xz; p.yz = c * p.yz; float h = knot(p); if(h < 0.001 || s > 8.0) break; s += h; }
  vec3 col = mix(vec3(0.05, 0.07, 0.10), vec3(0.10, 0.13, 0.19), u.y * 0.5 + 0.5);
  if(s < 8.0){ vec3 p = e + d * s; vec2 h = vec2(0.002, 0.0); vec3 n;
    for(int k = 0; k < 3; k++){ vec3 x = vec3(k == 0, k == 1, k == 2) * h.x; vec3 q = p + x, r = p - x; q.xz = a * q.xz; q.yz = c * q.yz; r.xz = a * r.xz; r.yz = c * r.yz; n[k] = knot(q) - knot(r); }
    n = normalize(n); float l = max(dot(n, normalize(vec3(0.5, 0.8, 0.7))), 0.0); col = vec3(0.16, 0.42, 0.90) * (0.25 + 0.75 * l) + pow(l, 30.0) * 0.6; }
  vec4 v = vec4(u, s, 1.0); for(int k = 0; k < load; k++){ v = v * 0.999 + v.yzwx * 0.0007 + 0.0001; v = v.wxyz * 1.0001 - 0.00005; }
  o = vec4(col, clamp(fract(dot(v, vec4(0.25))), 0.0, 1.0)); }";
const MATH: &str = "uniform int load; uniform float t; out vec4 o; void main(){ vec4 a = vec4(gl_FragCoord.xy / 1024.0, t, 0.5), b = a.wzyx, c = a.yxwz, d = a.zwxy; const vec4 k = vec4(0.9999); for(int i = 0; i < load; i++){ a = a * k + b; b = b * k - a; c = c * k + d; d = d * k - c; a = a * k + c; b = b * k - d; c = c * k + a; d = d * k - b; } o = fract(a + b + c + d); }";
const FILL: &str = "uniform uint seed; out uvec4 o; uvec4 h(uvec2 p, uint s){ uvec4 v = uvec4(p.x, p.y, p.x ^ s, p.y + s) * 1664525u + 1013904223u; v ^= v.yzwx >> 13u; v *= 2246822519u; return v ^ (v >> 16u); } void main(){ o = h(uvec2(gl_FragCoord.xy), seed); }";
const CHECK: &str = "uniform uint seed; uniform highp usampler2D m; out uvec4 o; uvec4 h(uvec2 p, uint s){ uvec4 v = uvec4(p.x, p.y, p.x ^ s, p.y + s) * 1664525u + 1013904223u; v ^= v.yzwx >> 13u; v *= 2246822519u; return v ^ (v >> 16u); }
void main(){ ivec2 b = ivec2(gl_FragCoord.xy) * 64; uint n = 0u; for(int y = 0; y < 64; y++) for(int x = 0; x < 64; x++){ ivec2 p = b + ivec2(x, y); if(any(notEqual(texelFetch(m, p, 0), h(uvec2(p), seed)))) n++; } o = uvec4(n); }";
const VW: i32 = 4096; // one block of graphics memory: 4096 x 2048 x 16 bytes = 128 MB
const VH: i32 = 2048;

type Gl = Arc<glow::Context>;
struct Target { frame: glow::Framebuffer, picture: glow::Texture }
struct Worker {
    gl: Gl, mode: String, end: Instant, limit_mb: u64, start: Instant, told: Instant, frames: u32, info: String,
    vertices: glow::VertexArray, main: glow::Program, check: Option<glow::Program>, targets: Vec<Target>, small: Option<Target>, blocks: Vec<Target>, full: bool, step: usize,
    load: i32, tuned: u32, right: HashMap<i32, Vec<u64>>, waiting: Option<(usize, i32)>, errors: u64, work: f64, spent: f64, fps: f64, gflops: f64, pixels: Vec<u8>,
}
fn say(v: Value) { let mut o = std::io::stdout().lock(); if writeln!(o, "{v}").and_then(|_| o.flush()).is_err() { std::process::exit(0); } }
fn program(gl: &Gl, fragment: &str) -> Result<glow::Program, String> {
    let v = gl.version();
    if (v.is_embedded && v.major < 3) || (!v.is_embedded && (v.major, v.minor) < (3, 3)) { return Err(format!("This graphics driver only offers OpenGL {}.{}; the test needs 3.3. Install the driver from the maker of your graphics card.", v.major, v.minor)); }
    let head = if v.is_embedded { "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp usampler2D;\n" } else { "#version 330 core\n" };
    unsafe {
        let p = gl.create_program()?;
        for (kind, text) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, fragment)] {
            let s = gl.create_shader(kind)?;
            gl.shader_source(s, &format!("{head}{text}"));
            gl.compile_shader(s);
            if !gl.get_shader_compile_status(s) { return Err(format!("The graphics driver refused the test program: {}", gl.get_shader_info_log(s).chars().take(200).collect::<String>())); }
            gl.attach_shader(p, s);
        }
        gl.link_program(p);
        if gl.get_program_link_status(p) { Ok(p) } else { Err("The graphics driver could not link the test program.".into()) }
    }
}
fn target(gl: &Gl, w: i32, h: i32, whole: bool) -> Option<Target> {
    unsafe {
        while gl.get_error() != glow::NO_ERROR {}
        let picture = gl.create_texture().ok()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(picture));
        for (k, v) in [(glow::TEXTURE_MIN_FILTER, glow::NEAREST), (glow::TEXTURE_MAG_FILTER, glow::NEAREST), (glow::TEXTURE_MAX_LEVEL, 0)] { gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32); }
        let (inner, format, kind) = if whole { (glow::RGBA32UI, glow::RGBA_INTEGER, glow::UNSIGNED_INT) } else { (glow::RGBA8, glow::RGBA, glow::UNSIGNED_BYTE) };
        gl.tex_image_2d(glow::TEXTURE_2D, 0, inner as i32, w, h, 0, format, kind, glow::PixelUnpackData::Slice(None));
        let frame = gl.create_framebuffer().ok()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(frame));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(picture), 0);
        let good = gl.get_error() == glow::NO_ERROR && gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
        if !good { gl.delete_framebuffer(frame); gl.delete_texture(picture); while gl.get_error() != glow::NO_ERROR {} }
        good.then_some(Target { frame, picture })
    }
}
fn hash(b: &[u8]) -> u64 { b.chunks_exact(8).fold(0xcbf2_9ce4_8422_2325, |h, c| (h ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(0x0100_0000_01b3).rotate_left(23)) }

impl Worker {
    fn new(gl: Gl, mode: &str, seconds: u64, mb: u64) -> Result<Worker, String> {
        let vertices = unsafe { gl.create_vertex_array()? };
        let main = program(&gl, match mode { "vram" => FILL, "bench" => MATH, _ => SCENE })?;
        let info = unsafe { gl.get_parameter_string(glow::RENDERER) };
        let check = if mode == "vram" { Some(program(&gl, CHECK)?) } else { None };
        let targets = if mode == "vram" { vec![] } else { (0..2).filter_map(|_| target(&gl, SIZE, SIZE, false)).collect::<Vec<_>>() };
        let small = if mode == "vram" { target(&gl, VW / 64, VH / 64, true) } else { None };
        if targets.len() < 2 && small.is_none() { return Err("There is not enough graphics memory for the test.".into()); }
        say(json!({"renderer": info}));
        let now = Instant::now();
        Ok(Worker { gl, mode: mode.into(), end: now + Duration::from_secs(seconds), limit_mb: if mb == 0 { 512 } else { mb }, start: now, told: now, frames: 0, info, vertices, main, check, targets, small, blocks: vec![], full: false, step: 0, load: 8, tuned: 0, right: HashMap::new(), waiting: None, errors: 0, work: 0.0, spent: 0.0, fps: 0.0, gflops: 0.0, pixels: vec![0; (SIZE * SIZE * 4) as usize] })
    }
    fn draw(&self, p: glow::Program, t: &Target, w: i32, h: i32, set: impl FnOnce(&Gl)) {
        unsafe {
            let gl = &self.gl;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t.frame));
            gl.viewport(0, 0, w, h);
            for k in [glow::SCISSOR_TEST, glow::BLEND, glow::DEPTH_TEST, glow::CULL_FACE] { gl.disable(k); }
            if !gl.version().is_embedded { gl.disable(glow::FRAMEBUFFER_SRGB); }
            gl.disable(glow::DITHER);
            gl.color_mask(true, true, true, true);
            gl.use_program(Some(p));
            set(gl);
            gl.bind_vertex_array(Some(self.vertices));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
    }
    fn read(&mut self, i: usize) {
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.targets[i].frame));
            self.gl.pixel_store_i32(glow::PACK_ALIGNMENT, 4);
            self.gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
            self.gl.read_pixels(0, 0, SIZE, SIZE, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut self.pixels)));
        }
    }
    /// Two pictures are in work at all times, so the graphics chip never waits for the check
    fn picture(&mut self) {
        let (i, pose) = (self.step % 2, (self.step / 2 % 120) as i32);
        let t0 = Instant::now();
        self.draw(self.main, &self.targets[i], SIZE, SIZE, |gl| unsafe { gl.uniform_1_f32(gl.get_uniform_location(self.main, "t").as_ref(), pose as f32 * std::f32::consts::TAU / 120.0); gl.uniform_1_i32(gl.get_uniform_location(self.main, "load").as_ref(), self.load); });
        unsafe { self.gl.flush(); }
        if let Some((j, was)) = self.waiting.replace((i, pose)) {
            self.read(j);
            if self.tuned >= 3 {
                let h = hash(&self.pixels);
                let seen = self.right.entry(was).or_default();
                if seen.len() < 3 { seen.push(h); if seen.len() == 3 { let m = if seen[1] == seen[2] { seen[1] } else { seen[0] }; self.errors += seen.iter().filter(|x| **x != m).count() as u64; *seen = vec![m; 4]; } } else if h != seen[0] { self.errors += 1; }
            }
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        // Raise the work until one picture takes about 25 ms, far below the 2 seconds after which Windows restarts a driver
        if self.tuned < 3 && self.step > 3 { if ms < 18.0 && self.load < 60_000 { self.load = (f64::from(self.load) * (25.0 / ms.max(0.5)).clamp(1.2, 4.0)) as i32; } else { self.tuned += 1; self.right.clear(); } }
        self.step += 1;
        self.frames += 1;
    }
    fn math(&mut self) {
        let t0 = Instant::now();
        self.draw(self.main, &self.targets[0], SIZE, SIZE, |gl| unsafe { gl.uniform_1_i32(gl.get_uniform_location(self.main, "load").as_ref(), self.load); gl.uniform_1_f32(gl.get_uniform_location(self.main, "t").as_ref(), 0.3); });
        self.read(0); // waits until the picture is finished
        let s = t0.elapsed().as_secs_f64();
        if s < 0.05 && self.load < 200_000 && self.tuned == 0 { self.load = (f64::from(self.load) * (0.08 / s).clamp(1.3, 6.0)) as i32; return; }
        self.tuned = 1;
        self.work += f64::from(SIZE) * f64::from(SIZE) * f64::from(self.load) * 64.0; // 8 lines x 4 numbers x (multiply + add)
        self.spent += s;
        self.gflops = self.work / self.spent / 1e9;
        self.frames += 1;
    }
    fn memory(&mut self) {
        let (n, seed) = (self.blocks.len(), |round: usize, k: usize| (round as u32).wrapping_mul(7919).wrapping_add(k as u32 * 104_729).wrapping_add(17));
        if !self.full {
            if (n as u64 + 1) * 128 <= self.limit_mb.max(128) && let Some(t) = target(&self.gl, VW, VH, true) { self.blocks.push(t); } else { self.full = true; if self.blocks.is_empty() { say(json!({"failed": "There is not enough free graphics memory for the test."})); std::process::exit(1); } }
            return;
        }
        // First write all blocks, then check all, so each pattern has to survive while the rest is written
        let (round, k) = (self.step / (2 * n), self.step % (2 * n));
        let s = seed(round, k % n);
        if k < n { self.draw(self.main, &self.blocks[k], VW, VH, |gl| unsafe { gl.uniform_1_u32(gl.get_uniform_location(self.main, "seed").as_ref(), s); }); unsafe { self.gl.finish(); } }
        else {
            let (p, small) = (self.check.unwrap(), self.small.as_ref().unwrap());
            self.draw(p, small, VW / 64, VH / 64, |gl| unsafe { gl.uniform_1_u32(gl.get_uniform_location(p, "seed").as_ref(), s); gl.active_texture(glow::TEXTURE0); gl.bind_texture(glow::TEXTURE_2D, Some(self.blocks[k - n].picture)); gl.uniform_1_i32(gl.get_uniform_location(p, "m").as_ref(), 0); });
            let mut b = vec![0u8; (VW / 64 * VH / 64 * 16) as usize];
            unsafe { self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(small.frame)); self.gl.read_pixels(0, 0, VW / 64, VH / 64, glow::RGBA_INTEGER, glow::UNSIGNED_INT, glow::PixelPackData::Slice(Some(&mut b))); }
            self.errors += b.chunks_exact(16).map(|c| u64::from(u32::from_le_bytes([c[0], c[1], c[2], c[3]]))).sum::<u64>();
        }
        self.step += 1;
        self.frames += 1;
    }
}
impl eframe::App for Worker {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        match self.mode.as_str() { "vram" => self.memory(), "bench" => self.math(), _ => self.picture() }
        unsafe { self.gl.bind_framebuffer(glow::FRAMEBUFFER, None); }
        let gone = self.told.elapsed().as_secs_f64();
        if gone >= 0.5 {
            self.fps = f64::from(self.frames) / gone;
            (self.frames, self.told) = (0, Instant::now());
            say(json!({"fps": self.fps, "errors": self.errors, "gflops": self.gflops, "mb": self.blocks.len() * 128}));
        }
        if Instant::now() >= self.end { say(json!({"errors": self.errors, "gflops": self.gflops, "done": true})); std::process::exit(0); }
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(egui::Color32::from_rgb(13, 17, 24))).show(ui, |ui| {
            let area = ui.max_rect();
            if let Some(t) = self.targets.first() {
                let (frame, side) = (t.frame, area.width().min(area.height()));
                let square = egui::Rect::from_center_size(area.center(), egui::vec2(side, side));
                ui.painter().add(egui::PaintCallback { rect: square, callback: Arc::new(egui_glow::CallbackFn::new(move |i, p| unsafe {
                    let (gl, v) = (p.gl(), i.viewport_in_pixels());
                    gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(frame));
                    gl.blit_framebuffer(0, 0, SIZE, SIZE, v.left_px, v.from_bottom_px, v.left_px + v.width_px, v.from_bottom_px + v.height_px, glow::COLOR_BUFFER_BIT, glow::LINEAR);
                    gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
                })) });
            }
            let title = match self.mode.as_str() { "vram" => format!("Graphics memory test: {} MB", self.blocks.len() * 128), "bench" => format!("Graphics speed: {:.0} GFLOPS", self.gflops), _ => format!("Graphics load test: {:.0} pictures/s", self.fps) };
            let text = format!("{title}\n{}\n{:.0} s   errors: {}\nClose this window to stop.", self.info, self.start.elapsed().as_secs_f64(), self.errors);
            ui.painter().text(area.left_top() + egui::vec2(14.0, 12.0), egui::Align2::LEFT_TOP, text, egui::FontId::proportional(14.0), if self.errors > 0 { egui::Color32::from_rgb(255, 110, 100) } else { egui::Color32::from_rgb(215, 222, 232) });
        });
        ui.ctx().request_repaint();
    }
}
pub fn run(args: &[String]) -> i32 {
    let (mode, n) = (args.first().cloned().unwrap_or("3d".into()), |i: usize| args.get(i).and_then(|v| v.parse().ok()).unwrap_or(0));
    let (seconds, mb) = (n(1).clamp(1, 90_000), n(2));
    let mut o = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([620.0, 620.0]).with_title("Graphics test - PC Upgrade Advisor"), ..Default::default() };
    o.glow_options.vsync = false;
    let r = eframe::run_native("pc-advisor-gpu", o, Box::new(move |cc| {
        let gl = cc.gl.clone().ok_or("OpenGL is not available")?;
        match Worker::new(gl, &mode, seconds, mb) { Ok(w) => Ok(Box::new(w)), Err(e) => { say(json!({"failed": e})); std::process::exit(1) } }
    }));
    if let Err(e) = r { say(json!({"failed": format!("The graphics test window could not open ({e}). Install the driver of your graphics card.")})); return 1; }
    0
}
