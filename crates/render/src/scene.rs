//! The GPU scene: volume buffers, material table, setting resources and pipelines.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use layerlens_optics::Filament;
use layerlens_toolpath::{Bounds, Feature};
use layerlens_voxel::{self as voxel, Volume};
use rayon::prelude::*;
use wgpu::util::DeviceExt;

use crate::setting_gpu::{self, Layouts, SettingGpu};
use crate::{SceneError, Setting, View, shaders};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) struct Pipelines {
    pub layouts: Layouts,
    pub denoise_layout: wgpu::BindGroupLayout,
    pub demod: wgpu::ComputePipeline,
    pub atrous: wgpu::ComputePipeline,
    pub develop: wgpu::ComputePipeline,
}

fn storage(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only }, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

fn uniform(binding: u32, dynamic: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: dynamic, min_binding_size: None },
        count: None,
    }
}

impl Pipelines {
    fn new(device: &wgpu::Device) -> Pipelines {
        let denoise_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ll denoise"),
            entries: &[
                uniform(0, false),
                storage(1, true),
                storage(2, true),
                storage(3, true),
                storage(4, true),
                storage(5, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                uniform(7, true),
            ],
        });
        let den_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ll denoise"),
            source: wgpu::ShaderSource::Wgsl(shaders::denoise_source().into()),
        });
        let den_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ll denoise"),
            bind_group_layouts: &[Some(&denoise_layout)],
            immediate_size: 0,
        });
        let make = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&den_pl),
                module: &den_mod,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Pipelines { layouts: Layouts::new(device), demod: make("demodulate"), atrous: make("atrous"), develop: make("develop"), denoise_layout }
    }
}

/// Static facts about the volume the renderer needs on the CPU.
#[derive(Clone, Debug)]
pub(crate) struct Info {
    pub origin: [f32; 2],
    pub r: f32,
    pub nozzle: f32,
    pub dims: [u32; 3],
    pub brick_dims: [u32; 3],
    pub attr_chunk: u32,
    pub filament_count: u32,
    pub layers: Vec<[f32; 2]>,
    /// Number of string candidates after the material table.
    pub wires: u32,
    pub model_bounds: Bounds,
    pub bounds: Bounds,
}

pub(crate) struct State {
    pub filaments: Vec<Filament>,
    pub setting: Setting,
    pub view: View,
}

pub(crate) struct Inner {
    pub id: u64,
    pub version: AtomicU64,
    pub pipes: Pipelines,
    pub group0: wgpu::BindGroup,
    mats: wgpu::Buffer,
    setting_gpu: Mutex<Option<Arc<SettingGpu>>>,
    setting_error: RwLock<Option<SceneError>>,
    pub info: Info,
    pub state: RwLock<State>,
    pub volume: Arc<Volume>,
    min_thickness: RwLock<Option<f32>>,
}

/// A renderable scene: the volume on the GPU, the filament table, the setting and view options.
/// Cheap to clone (`Arc` inside); setters take `&self`.
#[derive(Clone)]
pub struct Scene(pub(crate) Arc<Inner>);

fn buf(device: &wgpu::Device, label: &str, data: &[u8]) -> wgpu::Buffer {
    // Bindings need at least a few bytes even when the array is empty; only then copy to pad.
    let padded;
    let contents = if data.len() < 16 {
        let mut v = data.to_vec();
        v.resize(16, 0);
        padded = v;
        &padded[..]
    } else {
        data
    };
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    })
}

fn material_bytes(filaments: &[Filament]) -> Vec<u8> {
    let mut m: Vec<[f32; 4]> = Vec::with_capacity(32);
    for i in 0..16 {
        let f = filaments.get(i).cloned().unwrap_or_else(|| Filament::from_color("default", layerlens_optics::DEFAULT_PALETTE[i % 8]));
        let c = f.linear();
        let k = f.absorption();
        m.push([c[0], c[1], c[2], f.surface.roughness()]);
        m.push([k[0], k[1], k[2], f.surface.id() as f32]);
    }
    bytemuck::cast_slice(&m).to_vec()
}

/// Per wire: (a, radius), (b, sag), (filament, chance, weight, 0).
fn wire_bytes(wires: &[layerlens_voxel::Wire]) -> Vec<u8> {
    let m: Vec<[f32; 4]> = wires
        .iter()
        .flat_map(|w| [[w.a[0], w.a[1], w.a[2], w.radius], [w.b[0], w.b[1], w.b[2], w.sag], [w.filament as f32, w.chance, w.weight, 0.0]])
        .collect();
    bytemuck::cast_slice(&m).to_vec()
}

fn layer_bytes(v: &Volume) -> Vec<u8> {
    let tmax = v.layer_time.iter().copied().fold(1e-3f32, f32::max);
    let l: Vec<[f32; 4]> =
        v.layers.iter().zip(v.layer_time.iter().chain(std::iter::repeat(&0.0))).map(|(l, t)| [l[0], l[1], t / tmax, 0.0]).collect();
    bytemuck::cast_slice(&l).to_vec()
}

/// Bounds of solid voxels, all and without wipe tower / skirt.
fn voxel_bounds(v: &Volume) -> (Bounds, Bounds) {
    let merge = |(a, m): (Bounds, Bounds), (b, n): (Bounds, Bounds)| (a.union(&b), m.union(&n));
    let (mut all, mut model) = (0..v.brick_dims[2]).into_par_iter().map(|bz| slab_bounds(v, bz)).reduce(|| (Bounds::EMPTY, Bounds::EMPTY), merge);
    if all.is_empty() {
        all = Bounds { min: [0.0; 3], max: [1.0; 3] };
    }
    if model.is_empty() {
        model = all;
    }
    (all, model)
}

/// Whether `b` lies inside `outer` (both closed boxes).
fn contains(outer: &Bounds, lo: [f32; 3], hi: [f32; 3]) -> bool {
    !outer.is_empty() && (0..3).all(|i| outer.min[i] <= lo[i] && hi[i] <= outer.max[i])
}

/// [`voxel_bounds`] of one layer of bricks. A brick whose box already lies inside the model bounds found so far is
/// skipped: none of its voxels can grow either box (the model box is inside the box of everything).
fn slab_bounds(v: &Volume, bz: u32) -> (Bounds, Bounds) {
    let mut all = Bounds::EMPTY;
    let mut model = Bounds::EMPTY;
    let bd = v.brick_dims;
    let lo_l = (bz * 8) as usize;
    let hi_l = ((bz * 8 + 7) as usize).min(v.layers.len() - 1);
    let (z_lo, z_hi) = (lo_l..=hi_l).fold((f32::MAX, f32::MIN), |(lo, hi), l| (lo.min(v.z_bottom(l)), hi.max(v.layers[l][0])));
    for by in 0..bd[1] {
        for bx in 0..bd[0] {
            let e = v.brick_grid[((bz * bd[1] + by) * bd[0] + bx) as usize];
            if e == 0 {
                continue;
            }
            let x0 = v.origin[0] + (bx * 8) as f32 * v.r;
            let y0 = v.origin[1] + (by * 8) as f32 * v.r;
            if e & voxel::BRICK_CORE != 0 {
                let lo = [x0, y0, v.z_bottom(lo_l)];
                let hi = [x0 + 8.0 * v.r, y0 + 8.0 * v.r, v.layers[hi_l][0]];
                for b in [&mut all, &mut model] {
                    b.add(lo);
                    b.add(hi);
                }
                continue;
            }
            // The far corner exactly as the voxel loop computes it for the last voxel, so skipping stays exact.
            let far = [x0 + 7.0 * v.r + v.r, y0 + 7.0 * v.r + v.r, z_hi];
            if contains(&model, [x0, y0, z_lo], far) {
                continue;
            }
            let rec = (e - 1) as usize;
            let mask = &v.masks[rec];
            let mut k = v.offsets[rec] as usize;
            for (wi, &word) in mask.iter().enumerate() {
                let mut w = word;
                while w != 0 {
                    let bit = w.trailing_zeros() as usize;
                    w &= w - 1;
                    let i = wi * 32 + bit;
                    let a = v.attrs[k];
                    k += 1;
                    if a & voxel::SHELL != 0 {
                        continue;
                    }
                    let (lx, ly, lz) = (i & 7, (i >> 3) & 7, i >> 6);
                    let l = (bz as usize * 8 + lz).min(v.layers.len() - 1);
                    let lo = [x0 + lx as f32 * v.r, y0 + ly as f32 * v.r, v.z_bottom(l)];
                    let hi = [lo[0] + v.r, lo[1] + v.r, v.layers[l][0]];
                    all.add(lo);
                    all.add(hi);
                    let f = Feature::from_id(((a >> voxel::attr::FEATURE_SHIFT) & 15) as u8);
                    if !matches!(f, Feature::WipeTower | Feature::SkirtBrim) {
                        model.add(lo);
                        model.add(hi);
                    }
                }
            }
        }
    }
    (all, model)
}

impl Scene {
    /// Uploads a volume and builds the pipelines. The volume is copied; use [`Scene::from_arc`] to share it.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, volume: &Volume, filaments: &[Filament], setting: Setting) -> Scene {
        Scene::from_arc(device, queue, Arc::new(volume.clone()), filaments, setting)
    }

    /// Like [`Scene::new`], sharing the volume (kept for picking).
    pub fn from_arc(device: &wgpu::Device, queue: &wgpu::Queue, volume: Arc<Volume>, filaments: &[Filament], setting: Setting) -> Scene {
        let v = &*volume;
        let pipes = Pipelines::new(device);
        let max_binding = device.limits().max_storage_buffer_binding_size;
        let chunk = ((max_binding / 4) as usize).min(v.attrs.len().max(1)).max(1);
        // Per record: 16 mask words, then 16 prefix offsets (attribute index of the first voxel of each word).
        let mut records: Vec<u32> = Vec::with_capacity(v.masks.len() * 32);
        for (m, o) in v.masks.iter().zip(&v.offsets) {
            records.extend_from_slice(m);
            let mut acc = *o;
            for w in m {
                records.push(acc);
                acc += w.count_ones();
            }
        }
        let mut buffers =
            vec![buf(device, "ll grid", bytemuck::cast_slice(&v.brick_grid)), buf(device, "ll records", bytemuck::cast_slice(&records))];
        for i in 0..4 {
            let s = (i * chunk).min(v.attrs.len());
            let e = ((i + 1) * chunk).min(v.attrs.len());
            if s < e || i == 0 {
                buffers.push(buf(device, "ll attrs", bytemuck::cast_slice(&v.attrs[s..e])));
            } else {
                buffers.push(buf(device, "ll attrs (unused)", &[]));
            }
        }
        if v.attrs.len() > 4 * chunk {
            log::error!("attribute data exceeds four bindings; the far end of the volume will read as empty");
        }
        buffers.push(buf(device, "ll mips", bytemuck::cast_slice(&v.mips)));
        buffers.push(buf(device, "ll layers", &layer_bytes(v)));
        // The material table, then the string candidates (R5): three vec4 per wire after the 32 material entries.
        let mut mat_data = material_bytes(filaments);
        mat_data.extend_from_slice(&wire_bytes(&v.wires));
        let mats = buf(device, "ll materials", &mat_data);
        let (bounds, model_bounds) = voxel_bounds(v);
        let info = Info {
            origin: v.origin,
            r: v.r,
            nozzle: v.nozzle,
            dims: v.dims,
            brick_dims: v.brick_dims,
            attr_chunk: chunk as u32,
            filament_count: v.filament_count,
            layers: v.layers.clone(),
            wires: v.wires.len() as u32,
            model_bounds,
            bounds,
        };
        let group0 = make_group0(device, &pipes.layouts.layout0, &buffers, &mats);
        let scene = Scene(Arc::new(Inner {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            version: AtomicU64::new(0),
            pipes,
            group0,
            mats,
            setting_gpu: Mutex::new(None),
            setting_error: RwLock::new(None),
            info,
            state: RwLock::new(State { filaments: filaments.to_vec(), setting, view: View::default() }),
            volume,
            min_thickness: RwLock::new(None),
        }));
        let _ = scene.setting_gpu(device, queue);
        scene
    }

    /// The current scene definition's GPU resources, compiled on first use and whenever the definition changes.
    /// A scene that fails to compile falls back to the built-in studio; the error is kept ([`Scene::setting_error`]).
    pub(crate) fn setting_gpu(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Arc<SettingGpu>> {
        let def = self.setting().def;
        let mut cur = self.0.setting_gpu.lock().ok()?;
        if let Some(g) = cur.as_ref()
            && g.id == def.id
            && g.version == def.version
        {
            return Some(g.clone());
        }
        let result = setting_gpu::build(device, queue, &self.0.pipes.layouts, &def);
        let g = match result {
            Ok(g) => {
                if let Ok(mut e) = self.0.setting_error.write() {
                    *e = None;
                }
                g
            }
            Err(err) => {
                log::error!("{err}");
                if let Ok(mut e) = self.0.setting_error.write() {
                    *e = Some(err);
                }
                // Keep showing something: the last good pipeline of any scene, else the built-in studio.
                if let Some(g) = cur.as_ref() {
                    return Some(g.clone());
                }
                setting_gpu::build(device, queue, &self.0.pipes.layouts, &crate::Setting::studio().def).ok()?
            }
        };
        let g = Arc::new(g);
        *cur = Some(g.clone());
        Some(g)
    }

    /// The error of the current scene definition, if it failed to compile (the renderer then shows a fallback).
    pub fn setting_error(&self) -> Option<SceneError> {
        self.0.setting_error.read().ok().and_then(|e| e.clone())
    }

    pub(crate) fn bump(&self) {
        self.0.version.fetch_add(1, Ordering::Relaxed);
    }

    /// A process-unique id.
    pub fn id(&self) -> u64 {
        self.0.id
    }
    /// Increments whenever filaments, setting or view change.
    pub fn version(&self) -> u64 {
        self.0.version.load(Ordering::Relaxed)
    }
    /// The current setting.
    pub fn setting(&self) -> Setting {
        self.0.state.read().map(|s| s.setting.clone()).unwrap_or_default()
    }
    /// The current view options.
    pub fn view(&self) -> View {
        self.0.state.read().map(|s| s.view).unwrap_or_default()
    }
    /// The current filaments.
    pub fn filaments(&self) -> Vec<Filament> {
        self.0.state.read().map(|s| s.filaments.clone()).unwrap_or_default()
    }
    /// The volume (for picking and statistics).
    pub fn volume(&self) -> &Arc<Volume> {
        &self.0.volume
    }
    /// Framing bounds (without wipe tower and skirt).
    #[allow(clippy::misnamed_getters)]
    pub fn bounds(&self) -> Bounds {
        self.0.info.model_bounds
    }
    /// Bounds of everything deposited.
    pub fn full_bounds(&self) -> Bounds {
        self.0.info.bounds
    }
    /// Number of layers.
    pub fn layer_count(&self) -> u32 {
        self.0.info.layers.len() as u32
    }

    /// Replaces the filament table (rewrites the material buffer only).
    pub fn set_filaments(&self, queue: &wgpu::Queue, filaments: &[Filament]) {
        queue.write_buffer(&self.0.mats, 0, &material_bytes(filaments));
        if let Ok(mut s) = self.0.state.write() {
            s.filaments = filaments.to_vec();
        }
        if let Ok(mut m) = self.0.min_thickness.write() {
            *m = None;
        }
        self.bump();
    }

    /// Changes the setting. A new or changed scene definition is compiled right away; check
    /// [`Scene::setting_error`] afterwards.
    pub fn set_setting(&self, device: &wgpu::Device, queue: &wgpu::Queue, setting: Setting) {
        if let Ok(mut s) = self.0.state.write() {
            s.setting = setting;
        }
        let _ = self.setting_gpu(device, queue);
        self.bump();
    }

    /// Changes clipping and display options.
    pub fn set_view(&self, view: View) {
        if let Ok(mut s) = self.0.state.write() {
            if s.view == view {
                return;
            }
            s.view = view;
        }
        self.bump();
    }

    /// Thinnest solid column thickness in mm (sampled), for backlit exposure.
    pub(crate) fn min_thickness(&self) -> f32 {
        if let Ok(m) = self.0.min_thickness.read()
            && let Some(v) = *m
        {
            return v;
        }
        let v = &*self.0.volume;
        let stride = (((v.dims[0] as u64 * v.dims[1] as u64) / 120_000) as f64).sqrt().ceil().max(1.0) as usize;
        let mut best = f32::MAX;
        for y in (0..v.dims[1] as usize).step_by(stride) {
            for x in (0..v.dims[0] as usize).step_by(stride) {
                let mut t = 0.0;
                for z in 0..v.dims[2] as usize {
                    if v.solid(x as i64, y as i64, z as i64) {
                        t += v.layers[z][1];
                    }
                }
                if t > 0.0 {
                    best = best.min(t);
                }
            }
        }
        let best = if best == f32::MAX { 1.0 } else { best };
        if let Ok(mut m) = self.0.min_thickness.write() {
            *m = Some(best);
        }
        best
    }
}

fn make_group0(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, buffers: &[wgpu::Buffer], mats: &wgpu::Buffer) -> wgpu::BindGroup {
    let mut entries: Vec<wgpu::BindGroupEntry> =
        buffers.iter().enumerate().map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() }).collect();
    entries.push(wgpu::BindGroupEntry { binding: 8, resource: mats.as_entire_binding() });
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("ll scene"), layout, entries: &entries })
}
