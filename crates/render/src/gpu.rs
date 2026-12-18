//! Device creation and limits.

use crate::Error;

/// The limits LayerLens asks for: the adapter's maximum storage-buffer sizes and counts (so large volumes fit),
/// everything else at the defaults.
pub fn required_limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
    let a = adapter.limits();
    wgpu::Limits {
        max_storage_buffers_per_shader_stage: a.max_storage_buffers_per_shader_stage.max(8),
        max_storage_buffer_binding_size: a.max_storage_buffer_binding_size,
        max_buffer_size: a.max_buffer_size,
        max_storage_textures_per_shader_stage: a.max_storage_textures_per_shader_stage.max(4),
        max_texture_dimension_2d: a.max_texture_dimension_2d.max(8192),
        max_compute_workgroup_storage_size: a.max_compute_workgroup_storage_size,
        max_bind_groups: a.max_bind_groups.max(4),
        ..wgpu::Limits::default().using_resolution(a.clone())
    }
}

/// Optional features LayerLens uses when the adapter has them: timestamp queries, for pacing progressive frames
/// by GPU time.
pub fn optional_features(adapter: &wgpu::Adapter) -> wgpu::Features {
    adapter.features() & wgpu::Features::TIMESTAMP_QUERY
}

/// Creates a headless device and queue on the best adapter (for hosts without their own GPU setup).
pub fn headless_device() -> Result<(wgpu::Device, wgpu::Queue), Error> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))
    .map_err(|e| Error::GpuUnavailable(e.to_string()))?;
    let limits = required_limits(&adapter);
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("layerlens"),
        required_features: optional_features(&adapter),
        required_limits: limits,
        ..Default::default()
    }))
    .map_err(|e| Error::GpuUnavailable(e.to_string()))
}

/// The volume memory budget for a device: 50% of `max_buffer_size`, attributes split across buffers no larger
/// than `max_storage_buffer_binding_size`.
pub fn budget(device: &wgpu::Device) -> layerlens_voxel::Budget {
    let l = device.limits();
    layerlens_voxel::Budget::for_limits(l.max_buffer_size, l.max_storage_buffer_binding_size)
}
