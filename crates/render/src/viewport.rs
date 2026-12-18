//! Progressive viewport rendering, picking and still images.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use layerlens_toolpath::Feature;
use layerlens_voxel as voxel;

use crate::camera::{self, CameraFrame};
use crate::timer::{self, Timer};
use crate::{Camera, ColorBy, Error, Image, Light, Quality, Scene, Setting, Still};

/// Settle delay after the last movement before progressive rendering starts.
pub const SETTLE: Duration = Duration::from_millis(100);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Params {
    vol0: [f32; 4],
    vol1: [u32; 4],
    vol2: [u32; 4],
    cam_pos: [f32; 4],
    cam_fwd: [f32; 4],
    cam_right: [f32; 4],
    cam_up: [f32; 4],
    screen: [f32; 4],
    light_dir: [f32; 4],
    key: [f32; 4],
    horizon: [f32; 4],
    zenith: [f32; 4],
    ground: [f32; 4],
    center: [f32; 4],
    size: [f32; 4],
    setting: [u32; 4],
    frame: [u32; 4],
    misc: [f32; 4],
    under: [f32; 4],
    backdrop: [f32; 4],
    out_size: [f32; 4],
    full_size: [f32; 4],
    lens: [f32; 4],
    light_c: [f32; 4],
    light_u: [f32; 4],
    light_v: [f32; 4],
    light_n: [f32; 4],
    imp0: [f32; 4],
    imp1: [f32; 4],
}

const F_DOF: u32 = 1;
const F_VIGNETTE: u32 = 2;
const F_BACKLIT: u32 = 4;
const F_QUICK: u32 = 8;
const F_BY_FEATURE: u32 = 16;
const F_BY_TIME: u32 = 32;
const F_CUT: u32 = 64;
const F_DENOISE: u32 = 128;
const F_LINEAR_OUT: u32 = 256;
const F_GLOSS: u32 = 512;

/// Everything one dispatch needs.
pub(crate) struct Job {
    pub frame: CameraFrame,
    pub trace_size: [u32; 2],
    pub out_size: [u32; 2],
    pub full_size: [u32; 2],
    pub offset: [i32; 2],
    pub trace_scale: f32,
    pub first_sample: u32,
    pub spp: u32,
    pub max_spp: u32,
    pub quick: bool,
    pub denoise: bool,
    /// Re-run the filter passes (develop reuses the last filtered buffer otherwise).
    pub refilter: bool,
    pub seed: u32,
    /// Also write the linear colour (before the tone curve) to the filter buffer; needs `out_size == trace_size`.
    pub linear_out: bool,
    /// Trace only every `slices.0`-th band of 8 rows, starting at band `slices.1` ((1, 0) traces every row).
    pub slices: (u32, u32),
    /// Run the develop pass (skipped while a sample is only partly traced).
    pub develop: bool,
}

fn lin(c: [f32; 3], s: f32) -> [f32; 4] {
    [c[0] * s, c[1] * s, c[2] * s, 0.0]
}

pub(crate) fn make_params(scene: &Scene, light: &Light, job: &Job) -> Params {
    let info = &scene.0.info;
    let setting = scene.setting();
    let view = scene.view();
    let opts = *setting.options();
    let m = &setting.def.manifest;
    let l = light.clamped();
    let el = l.elevation_deg.to_radians();
    let (key, horizon, zenith, ground) = (m.light.key, m.light.horizon, m.light.zenith, m.light.ground);
    let center = info.model_bounds.center();
    let area = crate::AreaLight::new(&m.light, &l, center);
    // A flat, unshadowed, lit top at the print's centre shows exactly its albedo.
    let key_flat = area.map_or(el.sin(), |a| a.flat_at(center)).max(0.05);
    let flat: [f32; 3] = [0, 1, 2].map(|i| key[i] * key_flat + horizon[i] + 0.8 * (zenith[i] - horizon[i]));
    let norm = |c: [f32; 3]| [c[0] / flat[0], c[1] / flat[1], c[2] / flat[2], 0.0];
    let f = &job.frame;
    let b = info.model_bounds;
    let size = b.size();
    let max_td = scene.filaments().iter().map(|f| f.td_mm).fold(0.5f32, f32::max);
    let focus = match opts.lens.focus {
        Some(p) => camera::dot(camera::sub(p, f.eye), f.fwd),
        None => {
            let p = if m.camera.focus.eq_ignore_ascii_case("top") { [center[0], center[1], b.max[2]] } else { center };
            camera::dot(camera::sub(p, f.eye), f.fwd)
        }
    } + opts.lens.focus_shift_mm;
    let mut flags = 0;
    if opts.lens.dof {
        flags |= F_DOF;
    }
    if opts.lens.vignette {
        flags |= F_VIGNETTE;
    }
    if opts.backlit {
        flags |= F_BACKLIT;
    }
    if opts.reflections {
        flags |= F_GLOSS;
    }
    if job.quick {
        flags |= F_QUICK;
    }
    if job.denoise && !job.quick {
        flags |= F_DENOISE;
    }
    match view.color_by {
        ColorBy::Feature => flags |= F_BY_FEATURE,
        ColorBy::LayerTime => flags |= F_BY_TIME,
        ColorBy::Filament => {}
    }
    if view.cut_highlight {
        flags |= F_CUT;
    }
    if job.linear_out && job.out_size == job.trace_size {
        flags |= F_LINEAR_OUT;
    }
    let kind = 0u32;
    let (under, backdrop) = (m.colors.under, m.colors.backdrop);
    let backlight = if opts.backlit {
        let kmin = scene.filaments().iter().map(|f| f.absorption().iter().copied().fold(f32::MAX, f32::min)).fold(f32::MAX, f32::min);
        let kmin = if kmin.is_finite() { kmin } else { 1.0 };
        0.92 / (-kmin * scene.min_thickness()).exp().max(1e-4)
    } else {
        0.0
    };
    let max_layer = view.max_layer.unwrap_or(u32::MAX).min(info.layers.len().saturating_sub(1) as u32);
    let s = job.trace_scale;
    // Print imperfections (R5): the user's strength times the scene's weight per effect. Not in the by-feature or
    // by-time diagnostic views.
    let strength = if opts.imperfections.is_finite() { opts.imperfections.clamp(0.0, 1.0) } else { 0.0 };
    let strength = if view.color_by == ColorBy::Filament { strength } else { 0.0 };
    let imp = m.imperfections.weights().map(|w| w * strength);
    Params {
        vol0: [info.origin[0], info.origin[1], info.r, info.nozzle],
        vol1: [info.dims[0], info.dims[1], info.dims[2], info.attr_chunk],
        vol2: [info.brick_dims[0], info.brick_dims[1], info.brick_dims[2], info.filament_count],
        cam_pos: [f.eye[0], f.eye[1], f.eye[2], if opts.lens.dof { opts.lens.aperture_mm } else { 0.0 }],
        cam_fwd: [f.fwd[0], f.fwd[1], f.fwd[2], focus.max(1.0)],
        cam_right: [f.right[0], f.right[1], f.right[2], f.focal * s],
        cam_up: [f.up[0], f.up[1], f.up[2], 1.0 / (f.focal * s)],
        screen: [job.trace_size[0] as f32, job.trace_size[1] as f32, f.principal[0] * s, f.principal[1] * s],
        light_dir: {
            let d = l.direction();
            [d[0], d[1], d[2], m.light.angular_radius]
        },
        key: norm(key),
        horizon: norm(horizon),
        zenith: norm(zenith),
        ground: norm(ground),
        center: [center[0], center[1], center[2], b.max[2]],
        size: [size[0], size[1], size[2], 3.0 * max_td],
        setting: [kind, opts.plate.id(), flags, view.hidden_features as u32],
        frame: [job.first_sample, job.spp, job.seed, max_layer],
        misc: [opts.lens.vignette_strength, backlight, job.max_spp as f32, debug_mode()],
        under: lin(under, 1.0),
        backdrop: lin(backdrop, 1.0),
        out_size: [job.out_size[0] as f32, job.out_size[1] as f32, job.offset[0] as f32 * s, job.offset[1] as f32 * s],
        full_size: [job.full_size[0] as f32, job.full_size[1] as f32, job.offset[0] as f32, job.offset[1] as f32],
        lens: [f.k1, f.half_diag * s, job.slices.0.max(1) as f32, job.slices.1 as f32],
        light_c: area.map_or([0.0; 4], |a| [a.center[0], a.center[1], a.center[2], 1.0]),
        light_u: area.map_or([0.0; 4], |a| [a.u[0], a.u[1], a.u[2], a.norm]),
        light_v: area.map_or([0.0; 4], |a| [a.v[0], a.v[1], a.v[2], 0.0]),
        light_n: area.map_or([0.0, 0.0, 0.0, SHADOW_REACH], |a| [a.n[0], a.n[1], a.n[2], SHADOW_REACH]),
        imp0: [imp[0], imp[1], imp[2], imp[3]],
        imp1: [imp[4], imp[5], imp[6], if imp[1] > 0.0 { info.wires as f32 } else { 0.0 }],
    }
}

/// How far shadow rays toward the key light look (mm). Scene walls farther than this don't block the key light
/// (it stands in front of them, in the room).
const SHADOW_REACH: f32 = 160.0;

/// GPU buffers for one render target size.
pub(crate) struct Target {
    pub out_size: [u32; 2],
    accum: wgpu::Buffer,
    albedo: wgpu::Buffer,
    gbuf: wgpu::Buffer,
    /// Filter buffer A; after develop with `linear_out` it holds the linear colour.
    pub a: wgpu::Buffer,
    b: wgpu::Buffer,
    params: wgpu::Buffer,
    passes: wgpu::Buffer,
    pub texture: wgpu::Texture,
    view: wgpu::TextureView,
    groups: Option<(u64, wgpu::BindGroup, wgpu::BindGroup, wgpu::BindGroup)>,
}

const PASS_STRIDE: u64 = 256;

impl Target {
    pub fn new(device: &wgpu::Device, trace_cap: u32, out_size: [u32; 2]) -> Target {
        let px = trace_cap.max(1) as u64;
        let mk = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: px * 16,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ll image"),
            size: wgpu::Extent3d { width: out_size[0].max(1), height: out_size[1].max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ll params"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut pass_data = vec![0u8; (PASS_STRIDE * 8) as usize];
        for i in 0..8u32 {
            let step: u32 = 1 << i.min(4);
            let at = (i as u64 * PASS_STRIDE) as usize;
            pass_data[at..at + 4].copy_from_slice(&step.to_le_bytes());
        }
        let passes = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor { label: Some("ll passes"), contents: &pass_data, usage: wgpu::BufferUsages::UNIFORM },
        );
        Target {
            out_size,
            accum: mk("ll accum"),
            albedo: mk("ll albedo"),
            gbuf: mk("ll gbuf"),
            a: mk("ll denoise a"),
            b: mk("ll denoise b"),
            params,
            passes,
            texture,
            view,
            groups: None,
        }
    }

    fn groups(&mut self, device: &wgpu::Device, scene: &Scene) -> &(u64, wgpu::BindGroup, wgpu::BindGroup, wgpu::BindGroup) {
        if self.groups.as_ref().is_none_or(|g| g.0 != scene.id()) {
            let p = &scene.0.pipes;
            let g1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ll view"),
                layout: &p.layouts.layout1,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.params.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: self.accum.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: self.albedo.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: self.gbuf.as_entire_binding() },
                ],
            });
            let den = |src: &wgpu::Buffer, dst: &wgpu::Buffer| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("ll denoise"),
                    layout: &p.denoise_layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: self.params.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: self.accum.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 2, resource: self.albedo.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 3, resource: self.gbuf.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 4, resource: src.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 5, resource: dst.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&self.view) },
                        wgpu::BindGroupEntry {
                            binding: 7,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &self.passes,
                                offset: 0,
                                size: wgpu::BufferSize::new(16),
                            }),
                        },
                    ],
                })
            };
            let ab = den(&self.a, &self.b);
            let ba = den(&self.b, &self.a);
            self.groups = Some((scene.id(), g1, ab, ba));
        }
        self.groups.as_ref().expect("just set")
    }

    /// Records one trace dispatch (plus denoise and develop) and submits it. With a timer, the trace and filter
    /// passes are timed on the GPU and tagged with `work`.
    pub fn run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene,
        light: &Light,
        job: &Job,
        timer: Option<(&mut Timer<Work>, Work)>,
    ) {
        let params = make_params(scene, light, job);
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        let group0 = &scene.0.group0;
        let Some(sg) = scene.setting_gpu(device, queue) else { return };
        let p = &scene.0.pipes;
        let (_, g1, ab, ba) = self.groups(device, scene);
        let mut timer = timer.and_then(|(t, work)| t.begin().map(|slot| (t, work, slot)));
        let writes = |first: u32| timer.as_ref().map(|(t, _, slot)| t.writes(*slot, first));
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("ll frame") });
        let wg = |s: [u32; 2]| (s[0].div_ceil(8), s[1].div_ceil(8));
        let trace = job.spp > 0;
        let filter = job.denoise && job.refilter && !job.quick;
        // Three passes (trace, filter, develop) so the first two can be timed on their own.
        if trace {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("ll trace"), timestamp_writes: writes(timer::TRACE) });
            pass.set_pipeline(&sg.trace);
            pass.set_bind_group(0, group0, &[]);
            pass.set_bind_group(2, &sg.group2, &[]);
            pass.set_bind_group(1, g1, &[]);
            // Each slice takes every k-th band of 8 rows (see `trace_main`).
            let bands = job.trace_size[1].div_ceil(8).div_ceil(job.slices.0.max(1));
            let (x, y) = wg([job.trace_size[0], bands * 8]);
            pass.dispatch_workgroups(x, y, 1);
        }
        if filter {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("ll filter"), timestamp_writes: writes(timer::FILTER) });
            let (x, y) = wg(job.trace_size);
            pass.set_pipeline(&p.demod);
            pass.set_bind_group(0, ba, &[0]);
            pass.dispatch_workgroups(x, y, 1);
            pass.set_pipeline(&p.atrous);
            for i in 0..5u32 {
                let g = if i % 2 == 0 { ab } else { ba };
                pass.set_bind_group(0, g, &[(i as u64 * PASS_STRIDE) as u32]);
                pass.dispatch_workgroups(x, y, 1);
            }
        }
        if job.develop {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("ll develop"), timestamp_writes: None });
            pass.set_pipeline(&p.develop);
            pass.set_bind_group(0, ba, &[0]);
            let (ox, oy) = wg(job.out_size);
            pass.dispatch_workgroups(ox, oy, 1);
        }
        queue.submit([enc.finish()]);
        if let Some((t, work, slot)) = timer.as_mut() {
            t.submitted(queue, *slot, *work, trace, filter);
        }
    }
}

/// What a pixel shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// World point in mm.
    pub world: [f32; 3],
    /// Layer index.
    pub layer: u32,
    /// Feature.
    pub feature: Feature,
    /// Filament index.
    pub filament: u8,
}

/// Progress of a viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    /// Samples accumulated so far.
    pub samples: u32,
    /// The sample limit.
    pub max_samples: u32,
    /// The image is final.
    pub done: bool,
    /// The quick preview is showing.
    pub quick: bool,
    /// More frames are needed (keep redrawing).
    pub needs_redraw: bool,
}

/// GPU time a frame of whole samples aims at, in ms, without a frame budget.
const BATCH_TARGET_MS: f32 = 16.0;
/// Most row slices one sample is split into.
const MAX_SLICES: u32 = 16;
/// Most samples traced in one frame.
const MAX_BATCH: u32 = 32;
/// Shortest interval between filter runs while refining.
const FILTER_INTERVAL: Duration = Duration::from_millis(66);

/// What a frame submitted, for the cost estimates: `spp` samples (0 = the filter alone) over 1 / `slices` of the
/// rows, at `px` trace pixels, for the scene with id `scene`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Work {
    spp: u32,
    slices: u32,
    px: u64,
    scene: u64,
}

/// A progressive renderer that owns its target texture.
pub struct Viewport {
    size: [u32; 2],
    points_to_px: f32,
    target: Option<Target>,
    /// Samples completed on every pixel.
    samples: u32,
    /// Sample limit for progressive rendering (default 256).
    pub max_samples: u32,
    /// Run the denoiser.
    pub denoise: bool,
    /// GPU time per refining frame in ms, for a smooth UI while the image refines: a sample slower than this is
    /// traced in row slices over several frames, and the filter gets a frame of its own when it doesn't fit.
    /// `None` (the default) traces whole samples, which converges fastest: on Apple GPUs short frames let the
    /// clocks drop (about 2.4× slower to 64 samples at 1080p with a 15 ms budget on an M3 Pro). Needs GPU timestamps
    /// ([`crate::optional_features`]); ignored without them.
    pub frame_budget_ms: Option<f32>,
    key: Vec<u32>,
    last_move: Option<Instant>,
    /// The next row slice of the pass in progress (0 = between passes).
    slice: u32,
    /// Row slices and samples of the pass in progress (fixed until it completes).
    pass: (u32, u32),
    /// The sample count the filtered buffer was made from.
    filtered: Option<u32>,
    last_filter: Option<Instant>,
    /// Estimated GPU time of one sample and of one filter run, in ms per trace pixel (so a resize rescales them),
    /// for the scene with id `cost_scene`.
    trace_px: Option<f32>,
    filter_px: Option<f32>,
    cost_scene: u64,
    /// GPU timestamps (created on the first draw), when the device has them.
    timer: Option<Timer<Work>>,
    timer_checked: bool,
    /// Without timestamps: CPU-measured time of the last trace frame, and the old controller's batch (1 to 32
    /// samples, doubled under 11 ms and halved over 24 ms; no slices, the filter always appended).
    cpu_timing: Arc<Mutex<Option<(Work, f32)>>>,
    cpu_batch: u32,
    last_frame: Option<CameraFrame>,
    seed: u32,
    pixel_budget: u64,
}

impl Viewport {
    /// A viewport of `size` pixels.
    pub fn new(device: &wgpu::Device, size: [u32; 2]) -> Viewport {
        let lim = device.limits();
        let pixel_budget = (lim.max_storage_buffer_binding_size / 48).min(1920 * 1080);
        Viewport {
            size,
            points_to_px: 1.0,
            target: None,
            samples: 0,
            max_samples: 256,
            denoise: true,
            frame_budget_ms: None,
            key: Vec::new(),
            last_move: None,
            slice: 0,
            pass: (1, 1),
            filtered: None,
            last_filter: None,
            trace_px: None,
            filter_px: None,
            cost_scene: 0,
            timer: None,
            timer_checked: false,
            cpu_timing: Arc::new(Mutex::new(None)),
            cpu_batch: 1,
            last_frame: None,
            seed: 0,
            pixel_budget,
        }
    }

    /// Resizes (in pixels) and sets the points-to-pixels factor used for panning.
    pub fn resize(&mut self, size: [u32; 2], points_to_px: f32) {
        self.points_to_px = points_to_px;
        if size != self.size {
            self.size = [size[0].max(1), size[1].max(1)];
            self.target = None;
            self.reset_progress();
        }
    }

    /// Current size in pixels.
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// The target texture (Rgba8Unorm), once something was drawn.
    pub fn texture(&self) -> Option<&wgpu::Texture> {
        self.target.as_ref().map(|t| &t.texture)
    }

    /// Restarts progressive rendering.
    pub fn restart(&mut self) {
        self.reset_progress();
        self.key.clear();
    }

    fn reset_progress(&mut self) {
        self.samples = 0;
        self.slice = 0;
        self.filtered = None;
    }

    fn internal_size(&self) -> ([u32; 2], f32) {
        let px = self.size[0] as u64 * self.size[1] as u64;
        if px <= self.pixel_budget {
            return (self.size, 1.0);
        }
        let s = (self.pixel_budget as f64 / px as f64).sqrt() as f32;
        ([((self.size[0] as f32 * s) as u32).max(1), ((self.size[1] as f32 * s) as u32).max(1)], s)
    }

    fn state_key(scene: &Scene, camera: &Camera, light: &Light, size: [u32; 2], extra: u32) -> Vec<u32> {
        let c = camera.clamped();
        let l = light.clamped();
        vec![
            scene.id() as u32,
            scene.version() as u32,
            c.yaw.to_bits(),
            c.pitch.to_bits(),
            c.zoom.to_bits(),
            c.pan[0].to_bits(),
            c.pan[1].to_bits(),
            l.azimuth_deg.to_bits(),
            l.elevation_deg.to_bits(),
            size[0],
            size[1],
            extra,
        ]
    }

    /// Folds finished frames' GPU times into the cost estimates.
    fn update_costs(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let ema = |old: Option<f32>, new: f32| Some(old.map_or(new, |o| 0.5 * (o + new)));
        if let Some(timer) = self.timer.as_mut() {
            for (w, trace, filter) in timer.collect(device, queue) {
                // Readings of a previous scene arrive a few frames late; they don't describe this one.
                if w.scene != self.cost_scene {
                    continue;
                }
                let px = w.px.max(1) as f32;
                if let Some(f) = filter {
                    self.filter_px = ema(self.filter_px, f / px);
                }
                if let Some(t) = trace.filter(|_| w.spp > 0) {
                    self.trace_px = ema(self.trace_px, t * w.slices as f32 / w.spp as f32 / px);
                }
            }
            return;
        }
        // CPU timing includes waiting for the callback (a frame interval under vsync), so it only steers the batch
        // within a wide band, as before.
        if let Some((w, ms)) = self.cpu_timing.lock().ok().and_then(|mut g| g.take())
            && w.spp > 0
        {
            if ms < 11.0 {
                self.cpu_batch = (self.cpu_batch * 2).min(MAX_BATCH);
            } else if ms > 24.0 {
                self.cpu_batch = (self.cpu_batch / 2).max(1);
            }
        }
    }

    /// Row slices and samples for the next pass: whole samples filling [`BATCH_TARGET_MS`] (or the frame budget),
    /// or, with a frame budget a sample doesn't fit, one sample split into row slices that each fit it.
    fn plan(&self, interactive: bool) -> (u32, u32) {
        if self.timer.is_none() {
            return (1, self.cpu_batch);
        }
        let budget = self.budget(interactive);
        match (self.costs().0, budget) {
            (None, _) => (1, 1),
            (Some(e), Some(b)) if e > b => (((e / b).ceil() as u32).clamp(1, MAX_SLICES), 1),
            (Some(e), Some(b)) => (1, ((b / e.max(1e-3)).floor() as u32).clamp(1, MAX_BATCH)),
            (Some(e), None) => {
                // Grow to what fits the target, shrink only past twice the target: frames shorter than the display
                // interval let the GPU clock down, which reads as slower samples and would shrink the batch further.
                let fit = ((BATCH_TARGET_MS / e.max(1e-3)).floor() as u32).clamp(1, MAX_BATCH);
                let cur = self.pass.1.max(1);
                let batch = if fit > cur || e * cur as f32 > 2.0 * BATCH_TARGET_MS { fit } else { cur };
                (1, batch)
            }
        }
    }

    /// The frame budget in effect: interactive drawing with GPU timestamps only.
    fn budget(&self, interactive: bool) -> Option<f32> {
        self.frame_budget_ms.filter(|b| interactive && self.timer.is_some() && *b > 0.0)
    }

    /// Estimated GPU time of one sample and of one filter run at the current size, in ms.
    fn costs(&self) -> (Option<f32>, Option<f32>) {
        let px = self.trace_pixels() as f32;
        (self.trace_px.map(|t| t * px), self.filter_px.map(|f| f * px))
    }

    fn trace_pixels(&self) -> u64 {
        let (s, _) = self.internal_size();
        s[0] as u64 * s[1] as u64
    }

    /// Whether the filter should run once `n` samples are in: on the first few, the last, and otherwise at most
    /// every [`FILTER_INTERVAL`] and at most a fifth of the GPU time.
    fn filter_due(&self, n: u32, now: Instant) -> bool {
        let interval = FILTER_INTERVAL.max(Duration::from_secs_f32(4.0 * self.costs().1.unwrap_or(0.0) / 1000.0));
        self.filtered != Some(n) && (n <= 4 || n >= self.max_samples || self.last_filter.is_none_or(|t| now - t >= interval))
    }

    /// Draws one frame: the quick preview while moving (and for the settle delay), else the next batch of samples.
    ///
    /// While refining, each frame traces as many whole samples as fit about [`BATCH_TARGET_MS`] of GPU time (at
    /// least one), with the filter appended when it is due. With [`Viewport::frame_budget_ms`] set, a sample slower
    /// than the budget is traced as row slices over several frames (the image updates when the sample is complete),
    /// and a due filter that doesn't fit the budget gets a frame of its own.
    pub fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene, camera: &Camera, light: &Light, quality: Quality) -> Status {
        let now = Instant::now();
        if !self.timer_checked {
            self.timer_checked = true;
            self.timer = Timer::new(device, queue);
        }
        let interactive = matches!(quality, Quality::Interactive { .. });
        let moving = matches!(quality, Quality::Interactive { moving: true });
        if moving {
            self.last_move = Some(now);
        }
        let settling = interactive && self.last_move.is_some_and(|t| now - t < SETTLE);
        let (internal, scale) = self.internal_size();
        if self.target.as_ref().is_none_or(|t| t.out_size != self.size) {
            self.target = Some(Target::new(device, internal[0] * internal[1], self.size));
            self.reset_progress();
        }
        let frame = camera.frame_lens(&scene.bounds(), &scene.setting().def, self.size, self.points_to_px, scene.setting().options().lens.model);
        self.last_frame = Some(frame);
        let key = Viewport::state_key(scene, camera, light, self.size, self.max_samples ^ (self.denoise as u32) << 16);
        if moving || settling {
            let half = [(internal[0] / 2).max(1), (internal[1] / 2).max(1)];
            let job = Job {
                frame,
                trace_size: half,
                out_size: self.size,
                full_size: self.size,
                offset: [0, 0],
                trace_scale: scale * 0.5,
                first_sample: 0,
                spp: 1,
                max_spp: 1,
                quick: true,
                denoise: false,
                refilter: false,
                seed: self.seed,
                linear_out: false,
                slices: (1, 0),
                develop: true,
            };
            self.seed = self.seed.wrapping_add(1);
            if let Some(t) = self.target.as_mut() {
                t.run(device, queue, scene, light, &job, None);
            }
            self.reset_progress();
            self.key.clear();
            return Status { samples: 0, max_samples: self.max_samples, done: false, quick: true, needs_redraw: true };
        }
        if key != self.key {
            self.key = key;
            self.reset_progress();
        }
        if scene.id() != self.cost_scene {
            // Another print costs differently: start over at one sample per frame.
            self.cost_scene = scene.id();
            self.trace_px = None;
            self.filter_px = None;
            self.pass = (1, 1);
            self.cpu_batch = 1;
        }
        self.update_costs(device, queue);
        let denoise = self.denoise;
        let complete = |vp: &Viewport| vp.samples >= vp.max_samples && (!denoise || vp.filtered == Some(vp.samples));
        if complete(self) {
            return Status { samples: self.samples, max_samples: self.max_samples, done: true, quick: false, needs_redraw: false };
        }
        let base = Job {
            frame,
            trace_size: internal,
            out_size: self.size,
            full_size: self.size,
            offset: [0, 0],
            trace_scale: scale,
            first_sample: self.samples,
            spp: 0,
            max_spp: self.max_samples,
            quick: false,
            denoise,
            refilter: false,
            seed: 0,
            linear_out: false,
            slices: (1, 0),
            develop: true,
        };
        let own_frame = self.budget(interactive).is_some() || self.samples >= self.max_samples;
        let (job, work) = if own_frame && self.slice == 0 && self.samples > 0 && denoise && self.filter_due(self.samples, now) {
            // The filter alone: with a frame budget, it did not fit after the last sample (without one it is
            // appended to the next trace frame).
            self.filtered = Some(self.samples);
            self.last_filter = Some(now);
            (Job { refilter: true, ..base }, Work { spp: 0, slices: 1, px: self.trace_pixels(), scene: scene.id() })
        } else {
            if self.slice == 0 {
                self.pass = self.plan(interactive);
            }
            let (slices, batch) = self.pass;
            let spp = batch.min(self.max_samples - self.samples).max(1);
            let completes = self.slice + 1 >= slices;
            let after = self.samples + spp;
            let due = completes && denoise && self.filter_due(after, now);
            let fits = match self.budget(interactive) {
                None => true,
                Some(b) => {
                    let (t, f) = self.costs();
                    t.zip(f).is_some_and(|(t, f)| t * spp as f32 / slices as f32 + f <= b)
                }
            };
            let filter = due && fits;
            // A due filter that doesn't fit runs next frame; develop waits for it so the image never shows a
            // stale filter result.
            let job = Job { spp, slices: (slices, self.slice), develop: completes && (!due || filter), refilter: filter, ..base };
            if completes {
                self.slice = 0;
                self.samples = after;
                if filter {
                    self.filtered = Some(after);
                    self.last_filter = Some(now);
                }
            } else {
                self.slice += 1;
            }
            (job, Work { spp, slices, px: self.trace_pixels(), scene: scene.id() })
        };
        let t0 = Instant::now();
        if let Some(t) = self.target.as_mut() {
            t.run(device, queue, scene, light, &job, self.timer.as_mut().map(|t| (t, work)));
        }
        if self.timer.is_none() {
            let timing = self.cpu_timing.clone();
            queue.on_submitted_work_done(move || {
                if let Ok(mut g) = timing.lock() {
                    *g = Some((work, t0.elapsed().as_secs_f32() * 1000.0));
                }
            });
        }
        let done = complete(self);
        Status { samples: self.samples, max_samples: self.max_samples, done, quick: false, needs_redraw: !done }
    }

    /// What the pixel at `px` (in pixels) shows, traced on the CPU against the volume.
    pub fn pick(&self, scene: &Scene, px: [f32; 2]) -> Option<Hit> {
        let frame = self.last_frame?;
        let (o, d) = frame.ray(px);
        let view = scene.view();
        let v = scene.volume();
        let h = crate::cpu::trace(v, o, d, 1e5, view.max_layer, view.hidden_features)?;
        let dec = voxel::decode(h.attr);
        Some(Hit { world: h.point, layer: h.cell[2] as u32, feature: Feature::from_id(dec.feature), filament: dec.filament })
    }

    /// The camera frame of the last draw.
    pub fn last_frame(&self) -> Option<CameraFrame> {
        self.last_frame
    }
}

fn read_texture(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture, w: u32, h: u32) -> Result<Vec<u8>, Error> {
    let row = (w * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ll readback"),
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) },
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    let slice = buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| Error::Readback(e.to_string()))?;
    rx.recv().map_err(|e| Error::Readback(e.to_string()))?.map_err(|e| Error::Readback(e.to_string()))?;
    let data = slice.get_mapped_range().map_err(|e| Error::Readback(e.to_string()))?;
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let s = (y * row) as usize;
        out.extend_from_slice(&data[s..s + (w * 4) as usize]);
    }
    drop(data);
    buf.unmap();
    Ok(out)
}

/// Copies the first `len` bytes of a GPU buffer to the CPU.
fn read_buffer(device: &wgpu::Device, queue: &wgpu::Queue, src: &wgpu::Buffer, len: u64) -> Result<Vec<u8>, Error> {
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ll readback linear"),
        size: len,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_buffer_to_buffer(src, 0, &buf, 0, len);
    queue.submit([enc.finish()]);
    let slice = buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| Error::Readback(e.to_string()))?;
    rx.recv().map_err(|e| Error::Readback(e.to_string()))?.map_err(|e| Error::Readback(e.to_string()))?;
    let out = slice.get_mapped_range().map_err(|e| Error::Readback(e.to_string()))?.to_vec();
    buf.unmap();
    Ok(out)
}

/// A still image before the tone curve: linear RGB (scene-referred, diffuse white ≈ 1, after the vignette), the
/// input of the `looks` feature's CPU develop.
#[derive(Clone, Debug, PartialEq)]
pub struct LinearImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Row-major linear RGB.
    pub rgb: Vec<[f32; 3]>,
    /// PNG text metadata, carried over to the developed image.
    pub metadata: Vec<(String, String)>,
    /// The camera's focal length in pixels (for cos⁴ vignetting).
    pub focal_px: f32,
    /// The optical centre in pixels (the principal point).
    pub center: [f32; 2],
}

/// Everything a still render needs (kept in one struct so the entry points stay small).
struct StillRequest<'a> {
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
    scene: &'a Scene,
    camera: &'a Camera,
    light: &'a Light,
    size: [u32; 2],
    opts: Still,
    progress: &'a dyn layerlens_toolpath::Progress,
    cancel: &'a layerlens_toolpath::Cancel,
    /// A look's camera roll and aim (P6); `None` frames as the camera says.
    framing: Option<crate::camera::Framing>,
}

/// The rendered tiles: display pixels (RGBA8) or linear colour, plus the metadata.
enum Tiles {
    Display(Image),
    #[cfg_attr(not(feature = "looks"), allow(dead_code))]
    Linear(LinearImage),
}

/// Renders a still image (tiled, so any size up to 4096² fits; each tile is denoised with an apron).
pub fn still(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &Scene,
    camera: &Camera,
    light: &Light,
    size: [u32; 2],
    opts: Still,
) -> Result<Image, Error> {
    still_with_progress(device, queue, scene, camera, light, size, opts, &(), &layerlens_toolpath::Cancel::new())
}

/// [`still`] with progress ("RENDERING IMAGE", 0–1, after every batch of samples) and cancellation, checked between
/// batches (a batch is at most 16 samples of one 1024² tile, well under a second on current GPUs).
#[allow(clippy::too_many_arguments)]
pub fn still_with_progress(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &Scene,
    camera: &Camera,
    light: &Light,
    size: [u32; 2],
    opts: Still,
    progress: &dyn layerlens_toolpath::Progress,
    cancel: &layerlens_toolpath::Cancel,
) -> Result<Image, Error> {
    let req = StillRequest { device, queue, scene, camera, light, size, opts, progress, cancel, framing: None };
    match render_tiles(&req, false)? {
        Tiles::Display(img) => Ok(img),
        Tiles::Linear(_) => unreachable!("display tiles were requested"),
    }
}

#[cfg(feature = "looks")]
/// [`still_with_progress`] developed with a look (see [`crate::look`]). A look that changes nothing (Clean, or
/// strength 0) takes the exact GPU path of [`still_with_progress`]; any other look renders linear colour and
/// develops it on the CPU, so blurs and smoothing see the whole image instead of single tiles.
#[allow(clippy::too_many_arguments)]
pub fn still_developed(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &Scene,
    camera: &Camera,
    light: &Light,
    size: [u32; 2],
    opts: Still,
    develop: &crate::look::Develop,
    progress: &dyn layerlens_toolpath::Progress,
    cancel: &layerlens_toolpath::Cancel,
) -> Result<Image, Error> {
    let framing = develop.framing(size);
    let identity = develop.is_identity();
    let req = StillRequest { device, queue, scene, camera, light, size: framing.size, opts, progress, cancel, framing: Some(framing) };
    let mut img = match render_tiles(&req, !identity)? {
        Tiles::Display(img) => img,
        Tiles::Linear(lin) => {
            progress.report("DEVELOPING", 1.0);
            crate::look::develop(&lin, develop)
        }
    };
    if let Some((_, text)) = img.metadata.iter_mut().find(|(k, _)| k == "LayerLens") {
        text.push_str(&format!(" look={} strength={:.2} seed={}", develop.id, develop.strength, develop.seed));
    }
    Ok(img)
}

fn render_tiles(r: &StillRequest<'_>, linear: bool) -> Result<Tiles, Error> {
    let (device, queue, scene) = (r.device, r.queue, r.scene);
    let opts = r.opts;
    let (w, h) = (r.size[0].clamp(1, 4096), r.size[1].clamp(1, 4096));
    let tile = 1024u32;
    let apron = if opts.denoise { 32u32 } else { 0 };
    let mut frame = r.camera.frame_lens(&scene.bounds(), &scene.setting().def, [w, h], 1.0, scene.setting().options().lens.model);
    if let Some(f) = r.framing {
        // Roll first (about the view axis), then aim, so the print lands exactly on the aimed pixel.
        frame = frame.rolled(f.roll);
        if let Some(px) = f.aim {
            frame = frame.aimed(frame.target, px);
        }
    }
    let cap = (tile + 2 * apron) * (tile + 2 * apron);
    if cap as u64 * 16 > device.limits().max_storage_buffer_binding_size {
        return Err(Error::Budget("tile buffers exceed the storage binding limit".into()));
    }
    let mut pixels = if linear { Vec::new() } else { vec![0u8; (w * h * 4) as usize] };
    let mut rgb = if linear { vec![[0f32; 3]; (w * h) as usize] } else { Vec::new() };
    let spp_total = opts.samples.max(1);
    let mut target: Option<Target> = None;
    let tiles = (w.div_ceil(tile) * h.div_ceil(tile)) as u64;
    let total_work = tiles * spp_total as u64;
    let mut work_done = 0u64;
    r.progress.report("RENDERING IMAGE", 0.0);
    for ty in (0..h).step_by(tile as usize) {
        for tx in (0..w).step_by(tile as usize) {
            let tw = tile.min(w - tx);
            let th = tile.min(h - ty);
            let ox = tx as i32 - apron as i32;
            let oy = ty as i32 - apron as i32;
            let full = [tw + 2 * apron, th + 2 * apron];
            if target.as_ref().is_none_or(|t| t.out_size != full) {
                target = Some(Target::new(device, full[0] * full[1], full));
            }
            let t = target.as_mut().expect("target");
            let mut done = 0;
            while done < spp_total {
                if r.cancel.is_cancelled() {
                    return Err(Error::Cancelled);
                }
                let spp = 16.min(spp_total - done);
                let last = done + spp >= spp_total;
                let job = Job {
                    frame,
                    trace_size: full,
                    out_size: full,
                    full_size: [w, h],
                    offset: [ox, oy],
                    trace_scale: 1.0,
                    first_sample: done,
                    spp,
                    max_spp: (spp_total.max(2) * 3).div_ceil(2),
                    quick: false,
                    denoise: opts.denoise && last,
                    refilter: true,
                    seed: 0,
                    linear_out: linear && last,
                    slices: (1, 0),
                    develop: true,
                };
                t.run(device, queue, scene, r.light, &job, None);
                device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| Error::Readback(e.to_string()))?;
                done += spp;
                work_done += spp as u64;
                r.progress.report("RENDERING IMAGE", work_done as f32 / total_work.max(1) as f32);
            }
            if linear {
                let data = read_buffer(device, queue, &t.a, full[0] as u64 * full[1] as u64 * 16)?;
                let texels: &[[f32; 4]] = bytemuck::cast_slice(&data);
                for y in 0..th {
                    let src = ((y + apron) * full[0] + apron) as usize;
                    let dst = ((ty + y) * w + tx) as usize;
                    for x in 0..tw as usize {
                        let p = texels[src + x];
                        rgb[dst + x] = [p[0], p[1], p[2]];
                    }
                }
            } else {
                let data = read_texture(device, queue, &t.texture, full[0], full[1])?;
                for y in 0..th {
                    let src = (((y + apron) * full[0] + apron) * 4) as usize;
                    let dst = (((ty + y) * w + tx) * 4) as usize;
                    pixels[dst..dst + (tw * 4) as usize].copy_from_slice(&data[src..src + (tw * 4) as usize]);
                }
            }
        }
    }
    let metadata = still_metadata(r, spp_total);
    Ok(if linear {
        Tiles::Linear(LinearImage { width: w, height: h, rgb, metadata, focal_px: frame.focal, center: frame.principal })
    } else {
        Tiles::Display(Image { width: w, height: h, pixels, metadata })
    })
}

fn still_metadata(r: &StillRequest<'_>, spp_total: u32) -> Vec<(String, String)> {
    let setting = r.scene.setting();
    let l = r.light.clamped();
    let c = r.camera.clamped();
    vec![
        ("Software".into(), format!("LayerLens {}", env!("CARGO_PKG_VERSION"))),
        (
            "LayerLens".into(),
            format!(
                "setting={} camera={:.4},{:.4},{:.4},{:.1},{:.1} light={:.1},{:.1} samples={} denoise={}",
                setting.id(),
                c.yaw,
                c.pitch,
                c.zoom,
                c.pan[0],
                c.pan[1],
                l.azimuth_deg,
                l.elevation_deg,
                spp_total,
                r.opts.denoise
            ),
        ),
    ]
}

#[allow(dead_code)]
fn _assert_send_sync() {
    fn f<T: Send + Sync>() {}
    f::<Scene>();
    f::<Setting>();
}

/// Debug output (`LAYERLENS_DEBUG=normals|albedo|faces`), for development only.
fn debug_mode() -> f32 {
    match std::env::var("LAYERLENS_DEBUG").as_deref() {
        Ok("normals") => 1.0,
        Ok("albedo") => 2.0,
        Ok("faces") => 3.0,
        _ => 0.0,
    }
}
