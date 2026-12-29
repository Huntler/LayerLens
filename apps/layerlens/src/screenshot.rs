//! `layerlens screenshot`: runs the GUI offscreen (no window), renders egui into a texture and saves a PNG.
//! With `--script` it clicks through the app. Used for design review and testing.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Modifiers, Pos2, Rect, Vec2};
use egui_wgpu::wgpu;

use crate::app::{App, Page};
use crate::cli::{EXIT_GPU, EXIT_INPUT};
use crate::sim::Sim;

pub fn gpu() -> Result<egui_wgpu::RenderState, String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(
        instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() }),
    )
    .map_err(|e| e.to_string())?;
    let (device, queue) = pollster::block_on(adapter.request_device(&crate::device_descriptor(&adapter))).map_err(|e| e.to_string())?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let renderer = egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
    Ok(egui_wgpu::RenderState {
        adapter,
        available_adapters: Vec::new(),
        instance,
        device,
        queue,
        target_format: format,
        renderer: Arc::new(egui::mutex::RwLock::new(renderer)),
    })
}

/// What to take a screenshot of.
pub struct Shot {
    pub size: [u32; 2],
    pub page: Page,
    /// The SIMULATION page shows the calibration instead of the print.
    pub calibrating: bool,
    /// The step of the CALIBRATE wizard.
    pub step: usize,
    /// In advanced mode.
    pub advanced: bool,
    /// Keeps the settings of the app in this file; without one they are those of a user who has seen everything.
    pub settings: Option<PathBuf>,
    pub scale: f32,
    /// While an export runs.
    pub saving: bool,
    /// The assembly instead of the plate.
    pub assembly: bool,
    /// The entry of the INSPECT page to look at, from 1; 0 for the whole print.
    pub item: usize,
    /// The question asked on quitting with unsaved filaments.
    pub quit: bool,
    pub sim: Sim,
}

pub fn take(file: Option<PathBuf>, out: &Path, shot: Shot) -> Result<(), (i32, String)> {
    take_with(file, out, shot, |_| ())
}

/// Like [`take`]; `prepare` sets the app up before the first frame.
fn take_with(file: Option<PathBuf>, out: &Path, shot: Shot, prepare: impl FnOnce(&mut App)) -> Result<(), (i32, String)> {
    let Shot { saving, assembly, item, .. } = shot;
    let mut stage = Stage::new(file, shot, false)?;
    prepare(&mut stage.app);
    let mut t0 = Instant::now();
    let mut looked = item == 0;
    // Run frames until the viewport has converged (or a time limit), so the screenshot shows a finished render.
    for frame in 0..400 {
        stage.frame(Vec::new(), Modifiers::default());
        let Stage { ctx, app, .. } = &mut stage;
        if assembly && frame == 0 {
            app.show_assembly(true);
            if !app.assembly.shown {
                return Err((EXIT_INPUT, "The file has no assembly.".into()));
            }
            t0 = Instant::now(); // the limit is for the picture
        }
        if !looked && frame > 1 && app.inspection().is_some() {
            looked = true;
            (0..item).for_each(|_| app.look_further(1));
            ctx.request_repaint();
        }
        if saving && frame == 2 {
            // Start a real export to a scratch file and capture the UI while it runs.
            app.start_export(std::env::temp_dir().join("layerlens-screenshot-export.png"));
        }
        let done = frame > 3 && !ctx.has_requested_repaint() || app.doc.is_none() && frame > 30;
        let mid_export = saving && frame > 2 && app.export_progress().is_some_and(|(f, _)| f > 0.25);
        if mid_export || (!saving && done && frame > 2) || t0.elapsed().as_secs() > 60 {
            break;
        }
    }
    stage.save(out)
}

/// A control or a text on the screen, as a screen reader would learn about it.
struct Node {
    name: String,
    role: egui::Role,
    /// In points.
    rect: Rect,
}

/// The app without a window: draws frames, takes input and saves pictures.
struct Stage {
    ctx: egui::Context,
    rs: egui_wgpu::RenderState,
    app: App,
    screen: Rect,
    ppp: f32,
    /// Frames drawn so far.
    frame: u64,
    /// The time of the last frame in seconds, as the app sees it.
    time: f64,
    /// Time passes as on the clock (for scripts), not one sixtieth of a second per frame.
    real_time: bool,
    last: Instant,
    /// The keys held in the last frame.
    modifiers: Modifiers,
    output: Option<egui::FullOutput>,
    /// The controls of the last frame, from top to bottom; only when accessibility is on.
    nodes: Vec<Node>,
}

impl Stage {
    fn new(file: Option<PathBuf>, shot: Shot, real_time: bool) -> Result<Stage, (i32, String)> {
        let Shot { size, page, calibrating, step, scale, quit, sim, advanced, settings, .. } = shot;
        let rs = gpu().map_err(|e| (EXIT_GPU, format!("No usable GPU: {e}.")))?;
        let ctx = egui::Context::default();
        let mut app = App::with_scenes(&ctx, rs.clone(), true, &[]);
        app.sim = sim;
        if let Some(f) = settings {
            app.keep_prefs(f);
        }
        app.prefs.prefs.advanced |= advanced;
        if let Some(f) = file {
            open(&mut app, f).map_err(|e| (EXIT_INPUT, e))?;
        }
        app.page = page;
        app.calibrating = calibrating;
        app.wizard.go_to(step);
        if quit {
            app.ask_quit();
        }
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(size[0] as f32, size[1] as f32));
        let ppp = scale.max(0.5);
        Ok(Stage {
            ctx,
            rs,
            app,
            screen,
            ppp,
            frame: 0,
            time: 10.0,
            real_time,
            last: Instant::now(),
            modifiers: Modifiers::default(),
            output: None,
            nodes: Vec::new(),
        })
    }

    /// Draws one frame with this input. Returns the CPU time the UI took.
    fn frame(&mut self, mut events: Vec<egui::Event>, modifiers: Modifiers) -> Duration {
        // egui asks for another frame after every event, so without a change there must be none.
        if modifiers != self.modifiers {
            events.insert(0, egui::Event::ModifiersChanged(modifiers));
            self.modifiers = modifiers;
        }
        self.time = if self.real_time {
            // No longer step than a tenth of a second, so a slow frame does not turn a click into a long press.
            self.time + self.last.elapsed().as_secs_f64().clamp(1.0 / 60.0, 0.1)
        } else {
            self.frame as f64 / 60.0 + 10.0
        };
        self.last = Instant::now();
        let mut input = egui::RawInput { screen_rect: Some(self.screen), time: Some(self.time), events, ..Default::default() };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.ppp);
        let app = &mut self.app;
        let start = Instant::now();
        let mut output = self.ctx.run_ui(input, |ui| app.ui(ui));
        let taken = start.elapsed();
        let _ = self.rs.device.poll(wgpu::PollType::wait_indefinitely());
        // Textures must be uploaded every frame (font atlas deltas).
        {
            let mut r = self.rs.renderer.write();
            for (id, deltas) in &output.textures_delta.set {
                for delta in deltas {
                    r.update_texture(&self.rs.device, &self.rs.queue, *id, delta);
                }
            }
        }
        output.textures_delta.clear();
        if let Some(update) = output.platform_output.accesskit_update.take() {
            self.nodes = nodes(update);
        }
        self.output = Some(output);
        self.frame += 1;
        taken
    }

    /// Saves the last frame as a PNG.
    fn save(&self, out: &Path) -> Result<(), (i32, String)> {
        let Some(output) = &self.output else { return Err((EXIT_INPUT, "Nothing was drawn.".into())) };
        let jobs = self.ctx.tessellate(output.shapes.clone(), self.ppp);
        let px = [(self.screen.width() * self.ppp) as u32, (self.screen.height() * self.ppp) as u32];
        let img = read_back(&self.rs, &jobs, px, self.ppp)?;
        img.save_png(out).map_err(|e| (EXIT_INPUT, e.to_string()))
    }
}

/// Opens a file; an error says why not.
fn open(app: &mut App, path: PathBuf) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("Couldn't open {}: no such file.", path.display()));
    }
    app.open(path, None);
    Ok(())
}

/// The named controls of an accessibility tree, from top to bottom, then left to right.
fn nodes(update: egui::accesskit::TreeUpdate) -> Vec<Node> {
    let mut out: Vec<Node> = update
        .nodes
        .iter()
        // The runs of a text repeat what its label says.
        .filter(|(_, n)| n.role() != egui::Role::TextRun)
        .filter_map(|(_, n)| {
            let name = n.label().or_else(|| n.value())?.to_string();
            let b = n.bounds()?;
            let rect = Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32));
            (!name.is_empty()).then(|| Node { name, role: n.role(), rect })
        })
        .collect();
    out.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y).then(a.rect.min.x.total_cmp(&b.rect.min.x)));
    out
}

/// Draws the tessellated UI into a texture and reads the pixels.
fn read_back(rs: &egui_wgpu::RenderState, jobs: &[egui::ClippedPrimitive], px: [u32; 2], ppp: f32) -> Result<layerlens_render::Image, (i32, String)> {
    let size = wgpu::Extent3d { width: px[0], height: px[1], depth_or_array_layers: 1 };
    let tex = rs.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("screenshot"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: rs.target_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: px, pixels_per_point: ppp };
    let mut enc = rs.device.create_command_encoder(&Default::default());
    {
        let mut r = rs.renderer.write();
        let extra = r.update_buffers(&rs.device, &rs.queue, &mut enc, jobs, &sd);
        rs.queue.submit(extra);
        let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("screenshot"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let mut pass = pass.forget_lifetime();
        r.render(&mut pass, jobs, &sd);
    }
    let row = (px[0] * 4).div_ceil(256) * 256;
    let buf = rs.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("screenshot readback"),
        size: (row * px[1]) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(px[1]) },
        },
        size,
    );
    rs.queue.submit([enc.finish()]);
    let slice = buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let _ = rs.device.poll(wgpu::PollType::wait_indefinitely());
    rx.recv().map_err(|e| (EXIT_GPU, e.to_string()))?.map_err(|e| (EXIT_GPU, e.to_string()))?;
    let data = slice.get_mapped_range().map_err(|e| (EXIT_GPU, e.to_string()))?;
    let mut pixels = Vec::with_capacity((px[0] * px[1] * 4) as usize);
    for y in 0..px[1] {
        let s = (y * row) as usize;
        pixels.extend_from_slice(&data[s..s + (px[0] * 4) as usize]);
    }
    drop(data);
    Ok(layerlens_render::Image { width: px[0], height: px[1], pixels, metadata: Vec::new() })
}

// ---------------------------------------------------------------- scripts

/// One line of a script.
#[derive(Debug, PartialEq)]
enum Step {
    /// A control by name; with a number, that match from the top.
    Click(String, Option<usize>),
    ClickAt(Pos2),
    Hover(Pos2),
    Drag(Pos2, Pos2),
    Scroll(Pos2, f32),
    Key(egui::Key, Modifiers),
    Type(String),
    Open(PathBuf),
    /// Choose this file in the dialog that was asked for.
    Answer(PathBuf),
    Wait(f32),
    Settle(f32),
    Shot(String),
    Expect(String),
    Reject(String),
    List,
    Frames(usize),
}

/// The line without its comment. `#` starts one at the start of the line, or between spaces.
fn uncomment(line: &str) -> &str {
    let line = line.trim();
    if line.starts_with('#') {
        return "";
    }
    let comment = line
        .char_indices()
        .find(|&(i, c)| c == '#' && line[..i].ends_with(char::is_whitespace) && line[i + 1..].chars().next().is_none_or(char::is_whitespace));
    comment.map_or(line, |(i, _)| line[..i].trim_end())
}

/// Reads one line; `None` for a blank line or a comment.
fn parse(line: &str) -> Result<Option<Step>, String> {
    let line = uncomment(line);
    if line.is_empty() {
        return Ok(None);
    }
    let (word, rest) = line.split_once(char::is_whitespace).map_or((line, ""), |(a, b)| (a, b.trim()));
    let step = match word {
        "list" if rest.is_empty() => Step::List,
        "list" => return Err("list takes nothing".into()),
        "settle" if rest.is_empty() => Step::Settle(60.0),
        _ if rest.is_empty() => return Err(format!("{word} needs something after it, or is not a command")),
        "click" => click(rest)?,
        "clickat" => Step::ClickAt(point(rest)?),
        "hover" => Step::Hover(point(rest)?),
        "drag" => {
            let (a, b) = pair(rest, "drag X1,Y1 X2,Y2")?;
            Step::Drag(point(a)?, point(b)?)
        }
        "scroll" => {
            let (a, b) = pair(rest, "scroll X,Y DY")?;
            Step::Scroll(point(a)?, number(b)?)
        }
        "key" => key(rest)?,
        "type" => Step::Type(rest.into()),
        "open" => Step::Open(rest.into()),
        "answer" => Step::Answer(rest.into()),
        "wait" => Step::Wait(seconds(rest)?),
        "settle" => Step::Settle(seconds(rest)?),
        "shot" => Step::Shot(rest.into()),
        "expect" => Step::Expect(rest.into()),
        "reject" => Step::Reject(rest.into()),
        "frames" => Step::Frames(rest.parse().ok().filter(|&n| n > 0).ok_or_else(|| format!("{rest:?} is not a number of frames"))?),
        _ => return Err(format!("unknown command {word:?}")),
    };
    Ok(Some(step))
}

/// `NAME` or `NAME #2`.
fn click(rest: &str) -> Result<Step, String> {
    let numbered = rest.rsplit_once(char::is_whitespace).and_then(|(name, last)| Some((name, last.strip_prefix('#')?.parse::<usize>().ok()?)));
    match numbered {
        Some((_, 0)) => Err("matches are counted from #1".into()),
        Some((name, n)) => Ok(Step::Click(name.trim_end().into(), Some(n))),
        None => Ok(Step::Click(rest.into(), None)),
    }
}

fn pair<'a>(text: &'a str, form: &str) -> Result<(&'a str, &'a str), String> {
    text.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).ok_or_else(|| format!("expected {form}"))
}

fn number(text: &str) -> Result<f32, String> {
    text.trim().parse().ok().filter(|v: &f32| v.is_finite()).ok_or_else(|| format!("{text:?} is not a number"))
}

fn seconds(text: &str) -> Result<f32, String> {
    number(text).ok().filter(|v| (0.0..=3600.0).contains(v)).ok_or_else(|| format!("{text:?} is not a time of 0 to 3600 seconds"))
}

/// `X,Y` in points.
fn point(text: &str) -> Result<Pos2, String> {
    let (x, y) = text.split_once(',').ok_or_else(|| format!("{text:?} is not a point X,Y"))?;
    Ok(Pos2::new(number(x)?, number(y)?))
}

/// `I`, `Escape`, `Ctrl+S`, `Shift+R`.
fn key(text: &str) -> Result<Step, String> {
    let (mut name, mut m) = (text, Modifiers::default());
    while let Some((first, rest)) = name.split_once('+').filter(|(_, rest)| !rest.is_empty()) {
        match first.to_ascii_lowercase().as_str() {
            "ctrl" | "cmd" => (m.ctrl, m.command) = (true, true),
            "shift" => m.shift = true,
            "alt" => m.alt = true,
            _ => return Err(format!("unknown modifier {first:?}")),
        }
        name = rest;
    }
    egui::Key::from_name(name).map(|k| Step::Key(k, m)).ok_or_else(|| format!("unknown key {name:?}"))
}

/// The steps of a script with their line numbers.
fn parse_script(text: &str) -> Result<Vec<(usize, Step)>, String> {
    let lines = text.lines().enumerate();
    lines.filter_map(|(i, l)| parse(l).map_err(|e| format!("line {}: {e}", i + 1)).map(|s| s.map(|s| (i + 1, s))).transpose()).collect()
}

/// The controls and texts on the screen with this name; without one, those that start with it. Case does not count.
fn matching<'a>(nodes: &'a [Node], screen: Rect, name: &str) -> (Vec<&'a Node>, bool) {
    let wanted = name.to_lowercase();
    let seen = || nodes.iter().filter(|n| screen.contains(n.rect.center()));
    let exact: Vec<&Node> = seen().filter(|n| n.name.to_lowercase() == wanted).collect();
    if exact.is_empty() { (seen().filter(|n| n.name.to_lowercase().starts_with(&wanted)).collect(), false) } else { (exact, true) }
}

/// Where to click for `click NAME #number`. A control goes before a text of the same name.
fn target(nodes: &[Node], screen: Rect, name: &str, number: Option<usize>) -> Result<Pos2, String> {
    let (mut found, exact) = matching(nodes, screen, name);
    if found.iter().any(|n| n.role != egui::Role::Label) {
        found.retain(|n| n.role != egui::Role::Label);
    }
    if number.is_none() && !exact && found.len() > 1 {
        let names: Vec<&str> = found.iter().map(|n| n.name.as_str()).collect();
        return Err(format!("{name:?} could be any of: {}", names.join(" | ")));
    }
    let n = number.unwrap_or(1);
    found.get(n - 1).map(|n| n.rect.center()).ok_or_else(|| match found.len() {
        0 => format!("nothing on the screen is called {name:?}"),
        len => format!("there is no #{n} of {name:?}, only {len}"),
    })
}

/// Runs the script file on the GUI. Pictures go into the folder `out`.
pub fn run_script(file: Option<PathBuf>, script: &Path, out: &Path, shot: Shot) -> Result<(), (i32, String)> {
    let text = std::fs::read_to_string(script).map_err(|e| (EXIT_INPUT, format!("Couldn't read {}: {e}.", script.display())))?;
    let steps = parse_script(&text).map_err(|e| (EXIT_INPUT, e))?;
    std::fs::create_dir_all(out).map_err(|e| (EXIT_INPUT, format!("Couldn't make {}: {e}.", out.display())))?;
    let mut stage = Stage::new(file, shot, true)?;
    stage.ctx.enable_accesskit();
    stage.settle(60.0);
    for (line, step) in &steps {
        if let Err(e) = stage.step(step, out) {
            let picture = out.join(format!("failed-line-{line}.png"));
            let saved = match stage.save(&picture) {
                Ok(()) => format!("see {}", picture.display()),
                Err((_, why)) => format!("no picture: {why}"),
            };
            return Err((EXIT_INPUT, format!("line {line}: {e} ({saved})")));
        }
    }
    stage.app.close();
    println!("OK, {} steps", steps.len());
    Ok(())
}

impl Stage {
    fn step(&mut self, step: &Step, out: &Path) -> Result<(), String> {
        match step {
            Step::Click(name, number) => {
                self.idle(2);
                let at = target(&self.nodes, self.screen, name, *number)?;
                self.click(at);
            }
            Step::ClickAt(at) => self.click(*at),
            Step::Hover(at) => self.pointer(*at),
            Step::Drag(from, to) => self.drag(*from, *to),
            Step::Scroll(at, dy) => self.scroll(*at, *dy),
            Step::Key(key, modifiers) => self.key(*key, *modifiers),
            Step::Type(text) => {
                self.frame(vec![egui::Event::Text(text.clone())], Modifiers::default());
                self.idle(2);
            }
            Step::Open(path) => {
                open(&mut self.app, path.clone())?;
                self.idle(2);
            }
            Step::Answer(path) => {
                self.app.answer(path.clone())?;
                self.idle(2);
            }
            Step::Wait(seconds) => self.wait(*seconds),
            Step::Settle(seconds) => self.settle(*seconds),
            Step::Shot(name) => self.save(&out.join(name)).map_err(|(_, e)| format!("couldn't save {name}: {e}"))?,
            Step::Expect(name) => {
                self.idle(2); // a popup takes a frame to measure itself
                if matching(&self.nodes, self.screen, name).0.is_empty() {
                    return Err(format!("expected {name:?} on the screen"));
                }
            }
            Step::Reject(name) => {
                self.idle(2); // a popup takes a frame to measure itself
                if let Some(n) = matching(&self.nodes, self.screen, name).0.first() {
                    return Err(format!("{:?} is on the screen", n.name));
                }
            }
            Step::List => self.list(),
            Step::Frames(n) => self.frames(*n),
        }
        Ok(())
    }

    /// Frames without input.
    fn idle(&mut self, frames: usize) {
        for _ in 0..frames {
            self.frame(Vec::new(), Modifiers::default());
        }
    }

    fn pointer(&mut self, at: Pos2) {
        self.frame(vec![egui::Event::PointerMoved(at)], Modifiers::default());
        self.idle(1);
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        let event = egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::default() };
        self.frame(vec![event], Modifiers::default());
    }

    fn click(&mut self, at: Pos2) {
        self.time += 0.5; // two clicks of a script are not a double click
        self.frame(vec![egui::Event::PointerMoved(at)], Modifiers::default());
        self.button(at, true);
        self.button(at, false);
        self.idle(2);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.time += 0.5;
        self.frame(vec![egui::Event::PointerMoved(from)], Modifiers::default());
        self.button(from, true);
        for i in 1..=6 {
            self.frame(vec![egui::Event::PointerMoved(from.lerp(to, i as f32 / 6.0))], Modifiers::default());
        }
        self.button(to, false);
        self.idle(2);
    }

    fn scroll(&mut self, at: Pos2, dy: f32) {
        self.frame(vec![egui::Event::PointerMoved(at)], Modifiers::default());
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, dy),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::default(),
        };
        self.frame(vec![wheel], Modifiers::default());
        self.wait(0.4); // egui scrolls smoothly over several frames
    }

    fn key(&mut self, key: egui::Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }], modifiers);
        }
        self.idle(2);
    }

    /// One frame in about a sixtieth of a second.
    fn tick(&mut self) {
        std::thread::sleep(Duration::from_millis(16));
        self.frame(Vec::new(), Modifiers::default());
    }

    fn wait(&mut self, seconds: f32) {
        let start = Instant::now();
        while start.elapsed().as_secs_f32() < seconds {
            self.tick();
        }
    }

    /// A job of the app is still at work, or the UI wants to draw again at once.
    fn busy(&self) -> bool {
        let soon = self.output.as_ref().and_then(|o| o.viewport_output.get(&egui::ViewportId::ROOT));
        // A repaint asked for later (a clock, the look for changed scene files) is not work.
        soon.is_some_and(|v| v.repaint_delay < Duration::from_millis(100)) || self.app.export_progress().is_some() || self.app.optimize.job.is_some()
    }

    fn settle(&mut self, seconds: f32) {
        let start = Instant::now();
        let mut quiet = 0;
        let mut frames = 0;
        while (frames < 4 || quiet < 2) && start.elapsed().as_secs_f32() < seconds {
            self.frame(Vec::new(), Modifiers::default());
            quiet = if self.busy() { 0 } else { quiet + 1 };
            frames += 1;
            if self.app.export_progress().is_some() || self.app.optimize.job.is_some() {
                std::thread::sleep(Duration::from_millis(16));
            }
        }
        if quiet < 2 {
            let causes: Vec<String> = self.ctx.repaint_causes().iter().map(|c| c.to_string()).collect();
            println!("not settled after {seconds} s: {}", causes.join(", "));
        }
    }

    fn list(&mut self) {
        self.idle(1);
        for n in &self.nodes {
            let r = n.rect;
            println!("{:?}\t{:?}\t{:.0},{:.0} {:.0}x{:.0}", n.name, n.role, r.min.x, r.min.y, r.width(), r.height());
        }
    }

    fn frames(&mut self, n: usize) {
        let mut ms: Vec<f64> = (0..n).map(|_| self.frame(Vec::new(), Modifiers::default()).as_secs_f64() * 1000.0).collect();
        ms.sort_by(f64::total_cmp);
        let mean = ms.iter().sum::<f64>() / ms.len().max(1) as f64;
        let p95 = ms.get((ms.len() * 95).div_ceil(100).saturating_sub(1)).copied().unwrap_or(0.0);
        let longest = ms.last().copied().unwrap_or(0.0);
        println!("{n} frames: mean {mean:.2} ms, 95th percentile {p95:.2} ms, longest {longest:.2} ms");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame of the app.
    fn frame(ctx: &egui::Context, app: &mut App) {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1200.0, 700.0));
        let _ = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.ui(ui));
    }

    #[test]
    fn script_lines_are_read() {
        let ok = |line: &str| parse(line).expect(line).expect("a step");
        assert_eq!(ok("click Save image"), Step::Click("Save image".into(), None));
        assert_eq!(ok("  click ADVANCED #2  # the second"), Step::Click("ADVANCED".into(), Some(2)));
        assert_eq!(ok("clickat 10,20.5"), Step::ClickAt(Pos2::new(10.0, 20.5)));
        assert_eq!(ok("drag 1,2 3,4"), Step::Drag(Pos2::new(1.0, 2.0), Pos2::new(3.0, 4.0)));
        assert_eq!(ok("scroll 100,200 -50"), Step::Scroll(Pos2::new(100.0, 200.0), -50.0));
        assert_eq!(ok("key I"), Step::Key(egui::Key::I, Modifiers::default()));
        let ctrl = Modifiers { ctrl: true, command: true, ..Default::default() };
        assert_eq!(ok("key Ctrl+S"), Step::Key(egui::Key::S, ctrl));
        assert_eq!(ok("key Shift+R"), Step::Key(egui::Key::R, Modifiers::SHIFT));
        assert_eq!(ok("type #FF0000"), Step::Type("#FF0000".into()));
        assert_eq!(ok("settle"), Step::Settle(60.0));
        assert_eq!(ok("settle 5"), Step::Settle(5.0));
        assert_eq!(ok("frames 30"), Step::Frames(30));
        assert_eq!(ok("list"), Step::List);
        for blank in ["", "   ", "# a comment", "#2"] {
            assert_eq!(parse(blank), Ok(None), "{blank:?}");
        }
        for bad in [
            "jump",
            "jump up",
            "click",
            "click A #0",
            "clickat 1",
            "drag 1,2",
            "scroll 1,2",
            "scroll 1,2 x",
            "key Nope",
            "key Hyper+S",
            "wait -1",
            "wait inf",
            "frames 0",
            "list all",
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
        assert_eq!(parse_script("list\n\nnope x"), Err("line 3: unknown command \"nope\"".into()));
    }

    #[test]
    fn script_finds_controls_by_name() {
        let node = |name: &str, role, y: f32| Node { name: name.into(), role, rect: Rect::from_min_size(Pos2::new(0.0, y), Vec2::splat(10.0)) };
        let (label, button) = (egui::Role::Label, egui::Role::Button);
        let nodes = [
            node("View", label, 0.0),
            node("VIEW", button, 20.0),
            node("Save image", button, 40.0),
            node("Save scene", button, 60.0),
            node("Off", button, 500.0),
        ];
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::splat(200.0));
        let at = |name, n| target(&nodes, screen, name, n).map(|p| p.y);
        assert_eq!(at("view", None), Ok(25.0));
        assert_eq!(at("save i", None), Ok(45.0));
        assert_eq!(at("save", Some(2)), Ok(65.0));
        assert!(at("save", None).is_err() && at("save", Some(3)).is_err() && at("off", None).is_err());
    }

    /// A script clicks through the app at twice the scale, so the places of the controls are in points.
    #[test]
    fn script_clicks_and_types() {
        let shot = Shot {
            size: [1440, 900],
            page: Page::Preview,
            calibrating: false,
            step: 0,
            advanced: false,
            settings: None,
            scale: 2.0,
            saving: false,
            assembly: false,
            item: 0,
            quit: false,
            sim: Sim::default(),
        };
        let Ok(mut stage) = Stage::new(None, shot, true) else { return };
        stage.ctx.enable_accesskit();
        stage.settle(20.0);
        stage.app.notice = Some(["A TITLE".into(), "A text.".into()]);
        for line in ["expect A TITLE", "click OK", "reject A TITLE", "frames 3", "key Escape", "wait 0.05"] {
            let step = parse(line).expect(line).expect("a step");
            stage.step(&step, Path::new(".")).expect(line);
        }
        assert!(stage.app.notice.is_none());
    }

    /// The first start asks, then shows around, and the next start does neither again.
    #[test]
    fn the_first_start_leads_to_a_print() {
        let file = std::env::temp_dir().join(format!("layerlens-first-{}.toml", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let start = || {
            let shot = Shot {
                size: [1440, 900],
                page: Page::Preview,
                calibrating: false,
                step: 0,
                advanced: false,
                settings: Some(file.clone()),
                scale: 1.0,
                saving: false,
                assembly: false,
                item: 0,
                quit: false,
                sim: Sim::default(),
            };
            let stage = Stage::new(None, shot, true).ok()?;
            stage.ctx.enable_accesskit();
            Some(stage)
        };
        let run = |stage: &mut Stage, lines: &[&str]| {
            for line in lines {
                let step = parse(line).expect(line).expect("a step");
                stage.step(&step, Path::new(".")).expect(line);
            }
        };
        let Some(mut stage) = start() else { return };
        run(&mut stage, &["expect Welcome to LayerLens", "click Advanced", "click START", "wait 0.2", "expect Open your print"]);
        run(&mut stage, &["click NEXT", "expect No file at hand?", "key Escape", "wait 0.2", "reject No file at hand?"]);
        run(&mut stage, &["click Look at a sample", "settle 20", "expect Your print", "key Escape", "wait 0.2", "reject Your print"]);
        assert!(stage.app.doc.is_some() && stage.app.advanced());
        run(&mut stage, &["key F1", "wait 0.2", "expect Your print", "click Don't show tutorials"]);
        stage.app.close();

        let Some(mut stage) = start() else { return };
        run(&mut stage, &["wait 0.2", "reject Welcome to LayerLens", "reject Open your print"]);
        let p = &stage.app.prefs.prefs;
        assert!(p.advanced && p.welcomed && !p.tips && p.recent.is_empty(), "{p:?}");
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn plates_and_assembly_switch() {
        let Ok(rs) = gpu() else { return };
        let dir = std::env::temp_dir().join(format!("layerlens-assembly-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let (file, other) = (dir.join("two.gcode.3mf"), dir.join("print.gcode"));
        std::fs::write(&file, crate::assembly::tests::project()).expect("project");
        std::fs::write(&other, layerlens_gcode::synth::cylinder(20.0, 3.0, [50.0, 50.0])).expect("print");
        let ctx = egui::Context::default();
        let mut app = App::with_scenes(&ctx, rs, true, &[]);
        app.sim.config.method = layerlens_simulate::config::Method::Process;
        let shown = |app: &App| app.shown_scene().expect("a scene").id();
        app.open(file.clone(), None);
        frame(&ctx, &mut app);
        let plate = shown(&app);
        app.camera.yaw = 0.9;

        app.show_assembly(true);
        frame(&ctx, &mut app);
        let assembly = shown(&app);
        assert!(app.shown_scene().is_some_and(|s| s.is_assembly()) && app.assembly.job.is_none());
        assert_ne!(app.camera.yaw, 0.9);
        // There and back: nothing is built again, and each view keeps its camera.
        app.show_assembly(false);
        assert_eq!((shown(&app), app.camera.yaw), (plate, 0.9));
        app.open(file, Some(2));
        frame(&ctx, &mut app);
        assert_eq!(app.doc.as_ref().and_then(|d| d.plate), Some(2));
        app.show_assembly(true);
        frame(&ctx, &mut app);
        assert_eq!(shown(&app), assembly, "another plate keeps the assembly");
        // Another simulation needs another assembly.
        app.sim.switch(!app.sim.is_on());
        app.show_assembly(false);
        app.show_assembly(true);
        frame(&ctx, &mut app);
        assert_ne!(shown(&app), assembly);
        // A file without one goes back to the plate.
        app.open(other, None);
        frame(&ctx, &mut app);
        assert!(!app.assembly.shown);
        app.show_assembly(true);
        assert!(!app.assembly.shown && app.shown_scene().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The result of a search and the popup are drawn, and without Bambu Studio the search ends in that popup.
    #[test]
    fn the_optimize_page_shows_the_result_and_what_is_missing() {
        let Ok(rs) = gpu() else { return };
        let shot = || Shot {
            size: [1440, 900],
            page: Page::Improve,
            calibrating: false,
            step: 0,
            advanced: false,
            settings: None,
            scale: 1.0,
            saving: false,
            assembly: false,
            item: 0,
            quit: false,
            sim: Sim::default(),
        };
        let dir = std::env::temp_dir().join(format!("layerlens-optimize-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let show = |app: &mut App| {
            let (live, found) = crate::optimize::tests::example();
            app.optimize.show_found("TinyMaker side.gcode.3mf", live, found);
        };
        let files = ["start.png", "result.png", "popup.png"].map(|f| dir.join(f));
        take_with(None, &files[0], shot(), |_| ()).expect("drawn");
        take_with(None, &files[1], shot(), show).expect("drawn");
        take_with(None, &files[2], shot(), |app| app.notice = Some(["THE SETTINGS CAN'T BE OPTIMIZED".into(), crate::bambu::MISSING.into()]))
            .expect("drawn");
        let pictures = files.map(|f| std::fs::read(f).expect("a picture"));
        assert!(pictures[0] != pictures[1] && pictures[0] != pictures[2]);
        // To look at them: LAYERLENS_KEEP=1 cargo test the_optimize_page
        if std::env::var_os("LAYERLENS_KEEP").is_none() {
            let _ = std::fs::remove_dir_all(&dir);
        }

        let ctx = egui::Context::default();
        let mut app = App::with_scenes(&ctx, rs, true, &[]);
        app.page = Page::Improve;
        let open = Some(("part.gcode.3mf".to_string(), Arc::new(Vec::new()), 1));
        app.optimize.start(open, None, &Default::default(), Arc::new(|| ()));
        let start = std::time::Instant::now();
        while app.notice.is_none() && start.elapsed().as_secs() < 10 {
            frame(&ctx, &mut app);
        }
        assert!(app.notice.as_ref().is_some_and(|n| n[1].contains("Bambu Studio must be installed")), "{:?}", app.notice);
        assert!(app.optimize.job.is_none() && app.optimize.found.is_none());
    }

    /// Looking at a flaw moves the camera, the lens and the view, and leaves all of them as they were.
    #[test]
    fn an_inspection_leaves_no_trace() {
        let Ok(rs) = gpu() else { return };
        let print = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../layerlens-engine/demo_assets/overhang-fail.gcode.3mf");
        if !print.exists() {
            return;
        }
        let ctx = egui::Context::default();
        let mut app = App::with_scenes(&ctx, rs, true, &[]);
        app.sim.config.enabled = true;
        app.sim.config.method = layerlens_simulate::config::Method::Fast;
        app.sim.switch(true);
        app.open(print, None);
        frame(&ctx, &mut app);
        app.setting.options_mut().lens.dof = true;
        app.camera.yaw = 0.9;
        frame(&ctx, &mut app);
        let (camera, setting, view, light) = (app.camera, app.setting.clone(), app.view, app.light);
        let scene = |app: &App| app.shown_scene().map(|s| (s.view(), s.setting())).expect("a scene");
        let before = scene(&app);

        app.page = Page::Check;
        frame(&ctx, &mut app);
        let found = app.inspection().expect("looked over");
        assert!(found.report.count(layerlens_inspect::Severity::Severe) > 0, "the slab hangs in the air");
        app.look_further(1);
        frame(&ctx, &mut app);
        let (shown, lens) = scene(&app);
        assert!(shown.frame.is_some() && shown.color_by == layerlens_render::ColorBy::Findings && !lens.options().lens.dof);
        assert!(app.camera != camera && app.setting == setting && app.view == view);

        // Back, and a click on the ring of the worst one leads there again.
        app.look_at(None);
        for _ in 0..3 {
            frame(&ctx, &mut app);
        }
        let shown = app.shown_scene().expect("a scene").clone();
        let drawn = app.sv.viewport().expect("drawn");
        let at = drawn.last_frame().and_then(|f| f.project(found.report.findings[0].at)).expect("in front");
        let (o, d) = drawn.ray(&shown, at).expect("a ray");
        let lines = crate::inspect::measures(&found, o, d, 0).expect("a line there");
        assert!(lines.iter().any(|l| l.starts_with("LAYER")) && lines.iter().any(|l| l.starts_with("WIDTH")), "{lines:?}");
        let rect = app.picture.expect("shown");
        let pos = rect.min + egui::Vec2::new(at[0], at[1]) / ctx.pixels_per_point();
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        for events in [vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)], vec![]] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1200.0, 700.0));
            let _ = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| app.ui(ui));
        }
        assert!(app.inspect.selected.is_some(), "the click chose nothing");

        app.page = Page::Preview;
        frame(&ctx, &mut app);
        assert!(app.camera == camera && app.setting == setting && app.view == view && app.light == light);
        assert!(scene(&app) == before);
        // Without a simulation there is nothing to inspect.
        app.sim.switch(false);
        app.set_model_rotation(90.0);
        app.page = Page::Check;
        frame(&ctx, &mut app);
        assert!(app.inspection().is_none() && app.inspect.selected.is_none());
    }

    #[test]
    fn the_camera_and_the_scene_stay() {
        let Ok(rs) = gpu() else { return };
        let dir = std::env::temp_dir().join(format!("layerlens-camera-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let (file, print) = (dir.join("camera.toml"), dir.join("print.gcode"));
        std::fs::write(&print, layerlens_gcode::synth::cylinder(20.0, 30.0, [50.0, 50.0])).expect("print");
        let ctx = egui::Context::default();
        let start = || {
            let mut app = App::with_scenes(&ctx, rs.clone(), true, &[]);
            app.keep_camera(file.clone());
            app
        };
        let load = |app: &mut App, path: &Path| {
            app.open(path.to_path_buf(), None);
            frame(&ctx, app);
            assert!(app.doc.is_some());
        };

        // Without a change nothing is kept, and the app picks the scene.
        let mut app = start();
        load(&mut app, &print);
        app.save_camera();
        assert!(!file.exists());

        let book = app.catalog.get("book").expect("book");
        assert_ne!(app.setting.id(), "book");
        app.setting = app.setting.with_def(book);
        let lens = &mut app.setting.options_mut().lens;
        (lens.dof, lens.aperture_mm, lens.model, lens.focus) = (false, 7.0, layerlens_render::LensModel::ALL[2], Some([1.0; 3]));
        app.camera.yaw = 0.7;
        app.light.azimuth_deg = 20.0;
        app.samples = 128;
        app.output = crate::app::OutputSize::View;
        frame(&ctx, &mut app);
        app.save_camera();
        let check = |app: &App| {
            assert_eq!(app.setting.id(), "book");
            let l = app.setting.options().lens;
            assert_eq!((l.dof, l.aperture_mm, l.model, l.focus), (false, 7.0, layerlens_render::LensModel::ALL[2], None));
            assert_eq!((app.camera.yaw, app.light.azimuth_deg, app.samples), (0.7, 20.0, 128));
            assert!(app.output == crate::app::OutputSize::View);
        };
        load(&mut app, &print);
        check(&app);
        let mut app = start();
        check(&app);
        load(&mut app, &print);
        check(&app);

        // A scene file shows its own settings and leaves the kept ones alone.
        let scene =
            crate::lens::LensScene { setting: crate::lens::LensSetting { kind: Some("studio".into()), ..Default::default() }, ..Default::default() };
        let lens = dir.join("scene.lens");
        crate::lens::save(&lens, &scene, &std::fs::read(&print).expect("print")).expect("save");
        load(&mut app, &lens);
        assert_eq!(app.setting.id(), "studio");
        app.camera.yaw = 2.0;
        frame(&ctx, &mut app);
        load(&mut app, &print);
        check(&app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
