//! Shader sources. Constants shared with Rust are generated from the Rust constants at load time.

use layerlens_voxel as voxel;

fn constants() -> String {
    format!(
        "const FEATURE_SHIFT: u32 = {}u;\nconst DIR_SHIFT: u32 = {}u;\nconst LINE_SHIFT: u32 = {}u;\nconst EDGE_SHIFT: u32 = {}u;\n\
         const EDGE_RANGE: f32 = {:.6};\nconst TOP: u32 = {}u;\nconst BOTTOM: u32 = {}u;\nconst WALL: u32 = {}u;\nconst SEAM: u32 = {}u;\n\
         const SHELL: u32 = {}u;\nconst BRICK_CORE: u32 = {}u;\n",
        voxel::attr::FEATURE_SHIFT,
        voxel::attr::DIR_SHIFT,
        voxel::attr::LINE_SHIFT,
        voxel::attr::EDGE_SHIFT,
        voxel::attr::EDGE_RANGE,
        voxel::TOP,
        voxel::BOTTOM,
        voxel::WALL,
        voxel::SEAM,
        voxel::SHELL,
        voxel::BRICK_CORE,
    )
}

const COMMON: &str = include_str!("shaders/common.wgsl");
const VOLUME: &str = include_str!("shaders/volume.wgsl");
const SCENE_API: &str = include_str!("shaders/scene_api.wgsl");
const TRACE: &str = include_str!("shaders/trace.wgsl");
const DENOISE: &str = include_str!("shaders/denoise.wgsl");

/// The path-tracing module for a scene shader, and the number of lines before the scene's first line (for mapping
/// compiler messages back to `scene.wgsl`).
pub fn trace_source(scene_wgsl: &str) -> (String, usize) {
    let head = [constants().as_str(), COMMON, VOLUME, SCENE_API, "// ---- scene.wgsl ----"].join("\n") + "\n";
    let start = head.lines().count();
    (head + scene_wgsl + "\n" + TRACE, start)
}

/// The denoise and develop module.
pub fn denoise_source() -> String {
    [constants().as_str(), COMMON, DENOISE].join("\n")
}
