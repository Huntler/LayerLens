//! GPU resources of a scene definition: its trace pipeline (prelude + `scene.wgsl`) and bind group 2 (textures,
//! sampler, parameters). Shader errors are captured, never a panic.

use wgpu::util::DeviceExt;

use crate::settings::{SceneError, SettingDef, TextureSource, generate};
use crate::shaders;

/// Bind group layouts shared by every trace pipeline.
pub(crate) struct Layouts {
    pub layout0: wgpu::BindGroupLayout,
    pub layout1: wgpu::BindGroupLayout,
    pub layout2: wgpu::BindGroupLayout,
    pub trace_pl: wgpu::PipelineLayout,
}

fn storage(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only }, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

fn uniform(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

impl Layouts {
    pub fn new(device: &wgpu::Device) -> Layouts {
        let e0: Vec<wgpu::BindGroupLayoutEntry> = (0..9).map(|i| storage(i, true)).collect();
        let layout0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("ll print"), entries: &e0 });
        let layout1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ll view"),
            entries: &[uniform(0), storage(1, false), storage(2, false), storage(3, false)],
        });
        let mut e2: Vec<wgpu::BindGroupLayoutEntry> = (0..4)
            .map(|i| wgpu::BindGroupLayoutEntry {
                binding: i,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            })
            .collect();
        e2.push(wgpu::BindGroupLayoutEntry {
            binding: 4,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        });
        e2.push(uniform(5));
        let layout2 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("ll scene resources"), entries: &e2 });
        let trace_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ll trace"),
            bind_group_layouts: &[Some(&layout0), Some(&layout1), Some(&layout2)],
            immediate_size: 0,
        });
        Layouts { layout0, layout1, layout2, trace_pl }
    }
}

/// A scene definition on the GPU.
pub(crate) struct SettingGpu {
    pub id: String,
    pub version: u64,
    pub trace: wgpu::ComputePipeline,
    pub group2: wgpu::BindGroup,
}

/// Rewrites `wgsl:LINE:COL` locations in compiler messages to `scene.wgsl:LINE:COL` (or `prelude:…`).
fn remap(msg: &str, scene_start: usize, scene_lines: usize) -> String {
    let mut out = String::with_capacity(msg.len());
    let mut rest = msg;
    while let Some(i) = rest.find("wgsl:") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 5..];
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        match digits.parse::<usize>() {
            Ok(line) if line > scene_start && line <= scene_start + scene_lines => {
                out.push_str(&format!("scene.wgsl:{}", line - scene_start));
            }
            Ok(line) => out.push_str(&format!("prelude:{line}")),
            Err(_) => out.push_str("wgsl:"),
        }
        rest = &after[digits.len()..];
    }
    out.push_str(rest);
    out
}

fn texture(device: &wgpu::Device, queue: &wgpu::Queue, w: u32, h: u32, srgb: bool, px: &[u8]) -> wgpu::TextureView {
    device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("ll scene texture"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: if srgb { wgpu::TextureFormat::Rgba8UnormSrgb } else { wgpu::TextureFormat::Rgba8Unorm },
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            px,
        )
        .create_view(&Default::default())
}

/// Compiles the trace pipeline and uploads the resources of a scene definition.
pub(crate) fn build(device: &wgpu::Device, queue: &wgpu::Queue, layouts: &Layouts, def: &SettingDef) -> Result<SettingGpu, SceneError> {
    let id = def.id.clone();
    let (source, scene_start) = shaders::trace_source(&def.wgsl);
    let scene_lines = def.wgsl.lines().count();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module =
        device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("ll trace"), source: wgpu::ShaderSource::Wgsl(source.into()) });
    let trace = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("trace_main"),
        layout: Some(&layouts.trace_pl),
        module: &module,
        entry_point: Some("trace_main"),
        compilation_options: Default::default(),
        cache: None,
    });
    if let Some(err) = pollster::block_on(scope.pop()) {
        // The full chain: the top-level message alone ("Function 'x' is invalid") doesn't say why.
        let mut msg = err.to_string();
        let mut src = std::error::Error::source(&err);
        while let Some(e) = src {
            msg.push_str(&format!("\n  caused by: {e}"));
            src = e.source();
        }
        return Err(SceneError::Shader { id, msg: remap(&msg, scene_start, scene_lines) });
    }

    // Textures: slots without one get a 1 × 1 transparent black texel.
    let max_dim = device.limits().max_texture_dimension_2d;
    let mut views: Vec<Option<wgpu::TextureView>> = vec![None, None, None, None];
    for t in &def.textures {
        let (w, h, px, srgb) = match &t.source {
            TextureSource::Image(bytes) => {
                let img = image::load_from_memory(bytes)
                    .map_err(|e| SceneError::Manifest { id: id.clone(), msg: format!("texture slot {}: {e}", t.slot) })?;
                let rgba = img.to_rgba8();
                (rgba.width(), rgba.height(), rgba.into_raw(), t.srgb)
            }
            TextureSource::Generator(name) => {
                let (w, h, px) =
                    generate(name).ok_or_else(|| SceneError::Manifest { id: id.clone(), msg: format!("unknown texture generator {name:?}") })?;
                // Generated textures are data (coverage, masks), never sRGB.
                (w, h, px, false)
            }
        };
        if w > max_dim || h > max_dim {
            return Err(SceneError::Manifest { id: id.clone(), msg: format!("texture slot {} is {w}×{h}; this GPU allows {max_dim}", t.slot) });
        }
        views[t.slot as usize] = Some(texture(device, queue, w, h, srgb, &px));
    }
    let blank = texture(device, queue, 1, 1, false, &[0, 0, 0, 0]);
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("ll scene sampler"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("ll scene params"),
        contents: bytemuck::cast_slice(&def.params()),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let mut entries: Vec<wgpu::BindGroupEntry> = (0..4)
        .map(|i| wgpu::BindGroupEntry { binding: i as u32, resource: wgpu::BindingResource::TextureView(views[i].as_ref().unwrap_or(&blank)) })
        .collect();
    entries.push(wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&sampler) });
    entries.push(wgpu::BindGroupEntry { binding: 5, resource: params.as_entire_binding() });
    let group2 =
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("ll scene resources"), layout: &layouts.layout2, entries: &entries });
    Ok(SettingGpu { id: def.id.clone(), version: def.version, trace, group2 })
}

/// Compiles a scene definition on `device` and reports shader or resource errors (line numbers relative to
/// `scene.wgsl`). This is what `layerlens scenes` runs to validate scene folders.
pub fn compile_setting(device: &wgpu::Device, queue: &wgpu::Queue, def: &SettingDef) -> Result<(), SceneError> {
    build(device, queue, &Layouts::new(device), def).map(|_| ())
}

#[cfg(test)]
mod tests {
    #[test]
    fn remaps_lines() {
        let m = super::remap("error\n   ┌─ wgsl:105:9\n  │\nnote at wgsl:12:1", 100, 20);
        assert!(m.contains("scene.wgsl:5:9"), "{m}");
        assert!(m.contains("prelude:12:1"), "{m}");
    }
}
