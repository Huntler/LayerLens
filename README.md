# LayerLens

Photo-realistic renders of sliced 3D prints. LayerLens reads G-code (`.gcode`, `.gcode.3mf`), voxelises the
deposited plastic and path-traces it on the GPU (wgpu: Metal, Vulkan, DX12) with layer lines, top-surface toolpaths,
seams, colour layering and filament translucency, in a studio, on an open book on a pillow, on the print bed, or on
a workbench cutting mat.

See [SPEC.md](SPEC.md) for the design and [DECISIONS.md](DECISIONS.md) for the choices and deviations.

## Build

```sh
cargo build --release            # library crates + the `layerlens` binary
cargo test --release --workspace # GPU tests skip without a GPU
```

Rust 2024, stable toolchain.

## Use

```sh
layerlens                                        # GUI
layerlens demo_assets/benchy-medium.gcode.3mf    # GUI with a file
layerlens render demo_assets/multi-color-big.gcode.3mf --out fox.png --size 2048x2048 --samples 512 --setting studio
layerlens info demo_assets/cube-simple.gcode.3mf --json
layerlens scenes                                 # list and validate scenes
layerlens screenshot demo_assets/benchy-medium.gcode.3mf --out ui.png --advanced   # offscreen GUI capture
```

GUI: drag orbits, Shift-drag moves the light, right/middle-drag pans, scroll zooms, double-click resets, Alt-click (or PICK IN VIEW)
focuses. ⌘/Ctrl+O open, ⌘/Ctrl+S save scene (`.lens`), ⌘/Ctrl+⇧+S save as, ⌘/Ctrl+E save image, `1`…`9`
scene, `[` `]` layers (LAYERS tab), Home hero camera.

## Scenes

The environments (studio, book on a pillow, print bed, workbench) are folders: a `scene.toml`
manifest and a `scene.wgsl` shader each. Add your own there, or in the config folder, and they hot-reload while the
app runs. `layerlens scenes` lists and validates them. The [scene guide](crates/render/scenes/README.md) covers the interface, the
manifest and how to make scenes look real.

## Workspace

| Crate | Role |
|---|---|
| `layerlens-toolpath` | the print as data (`Toolpaths`): the only input of the voxeliser and renderer |
| `layerlens-gcode` | parser + interpreter → `Toolpaths`; `.gcode.3mf`; `synth` fixtures |
| `layerlens-optics` | filaments, TD model, colour maths, library (TOML) |
| `layerlens-voxel` | stadium rasteriser → sparse brick `Volume`, budget and presets |
| `layerlens-render` | wgpu path tracer, settings, SVGF denoiser, stills, CPU reference |
| `layerlens-egui` | `SceneView` widget for egui/eframe hosts |
| `apps/layerlens-app` | the `layerlens` binary (GUI + CLI), `.lens` scene files, the bed and workbench scenes |

The crates are the render engine and know nothing about the app. `layerlens-render` has two optional features, both on by
default: `settings-book` (the book scene and its font) and `looks` (photo post-processing).

Library example: `cargo run --release -p layerlens-render --example render_file -- in.gcode out.png`.

## Status against §16 (measured on an Apple M3 Pro, idle GPU)

| # | Result |
|---|---|
| A1 | Bambu cube/Benchy/fox: layer counts exact, deposited volume within 0.6–1.1% of the header. **Not covered:** Orca, PrusaSlicer and Cura fixtures, arcs-off and `M600` from real slicers (only synthetic/unit tests). |
| A2 | Standard: cube +2.2%, synthetic within 5%; Benchy −7.6% (overlapping perimeters merge in the union of footprints), fox +6.9% with comment widths (−1.7% with E-derived widths, `Options::width_from_e`). |
| A3 | Passes against the §7.2 fold rendered through the §7.1 shading (worst ΔE 1.43); against the bare fold, the dark blue plateau is ΔE 3.1 because of the dielectric sheen. |
| A4 | Ø20 cylinder at Draft renders without a staircase (visual check only; the silhouette deviation isn't measured). |
| A5 | Benchy shows layer lines, top lines and seams (visual check only; no side-by-side with a photo). |
| A6 | Fox at Hero with 128 MB bindings drops to a coarser preset with a message (test). |
| A7 | Identical images for identical input (test). No snapshot tests against stored images. |
| A8 | Denoised 1 spp is closer to a 1024-spp reference than raw; bias at 256 spp below ΔE 0.5, measured on 4 × 4 averages (test). |
| A9 | Parse 46 MB fox 0.21 s · voxelise 25 M voxels 0.54 s · first quick frame 268 ms · quick preview 1080p: Benchy 272 fps, fox 98 fps · 64 spp + denoise 1080p: Benchy 1.8 s, **fox 4.5 s (target 3 s)** · 2048² × 512 spp: **Benchy 47 s, fox 88 s (target 30 s)** · fox volume 168 MB. Not run as CI benchmarks; no RTX 3060 measurement. |
| A10 | Examples build and run headless; `#![deny(missing_docs)]` on library crates; a garbage-input test instead of the 1 h `cargo fuzz` run. |
| A11 | `layerlens screenshot` covers the empty state, view page, filaments page, advanced sections and 1100 × 640 (reviewed by eye); the contrast test passes. |

Not done: S8 packaging (app bundle, installer, AppImage), `.bgcode`, silk anisotropy, bridge droop, rounded top edges.

## Licence

MIT OR Apache-2.0. Fonts: SIL OFL 1.1 (see NOTICE).
