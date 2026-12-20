# LayerLens

Photo-realistic renders of sliced 3D prints. LayerLens reads G-code (`.gcode`, `.gcode.3mf`), voxelises the
deposited plastic and path-traces it on the GPU (wgpu: Metal, Vulkan, DX12) with layer lines, top-surface toolpaths,
seams, colour layering and filament translucency, in a studio, on the print bed, or inside
a 3D scan of your own.

This is the app: GUI, command line, `.lens` scene files, and the bed and custom scenes. Simulation and rendering are in
[`layerlens-engine`](../layerlens-engine), which also holds the design ([SPEC.md](../layerlens-engine/SPEC.md),
[DECISIONS.md](../layerlens-engine/DECISIONS.md)) and the demo prints.

## Build

Check out `layerlens-engine` next to this folder, then:

```sh
cargo build --release   # the `layerlens` binary
cargo test --release    # GPU tests skip without a GPU
```

Rust 2024, stable toolchain.

## Use

```sh
layerlens                                        # GUI
layerlens ../layerlens-engine/demo_assets/benchy-medium.gcode.3mf    # GUI with a file
layerlens render ../layerlens-engine/demo_assets/multi-color-big.gcode.3mf --out fox.png --size 2048x2048 --samples 512 --setting studio
layerlens info ../layerlens-engine/demo_assets/cube-simple.gcode.3mf --json
layerlens scenes                                 # list and validate scenes
layerlens screenshot ../layerlens-engine/demo_assets/benchy-medium.gcode.3mf --out ui.png --advanced   # offscreen GUI capture
```

GUI: drag orbits, Shift-drag moves the light, right/middle-drag pans, scroll zooms, double-click resets, Alt-click (or PICK IN VIEW)
focuses. ⌘/Ctrl+O open, ⌘/Ctrl+S save scene (`.lens`), ⌘/Ctrl+⇧+S save as, ⌘/Ctrl+E save image, `1`…`9`
scene, `[` `]` layers (LAYERS tab), Home hero camera.

The CAMERA page (window header) holds the lens and focal length, depth of field, what is in focus and the vignette,
and with them the image size, the look and the samples of the saved image.

The SIMULATION page (window header) holds the settings of the print simulation. Changes are saved to the JSON file
given with `--sim`, or to `simulation.json` in the config folder, and the print follows when a slider is released. The
file also remembers whether the simulation is on.

The FILAMENTS page (window header) holds the filament library. NEW and DELETE edit it, and ⌘/Ctrl- or Shift-click
chooses several filaments to EXPORT to a TOML file; IMPORT reads such files back, several at once, and asks about the
filaments already in the library under the same name but with other values. Nothing reaches the disk until SAVE LIBRARY.

The scene, the view, the light and everything on the CAMERA page stay for the next print and the next start
(`camera.toml` in the config folder). Only a picked focus point and the bed plate start anew with each print. A `.lens`
file shows its own settings and leaves the kept ones alone.

The SCENES page (window header) changes the values of the shown scene: colours and light, how far the studio desk reaches,
the size of the bed. It also imports the capture for the CUSTOM scene:

- `.fbx`: a mesh with one texture inside, as Scaniverse exports it (binary FBX).
- `.ply`: Gaussian splats (uncompressed 3DGS), or a point cloud with colours, which looks coarse up close and may have
  holes.

Until then CUSTOM can't be chosen. LayerLens copies the file to `splats/` in the config folder, looks for a level surface to
stand the print on, and offers sliders for the size of the capture and the place of the print. The capture shows its own
colours (of splats only the base colour, no view-dependent shine), and the print casts its shadow on it. Everything is kept in `scenes.toml`
in the config folder and also counts for `layerlens render`. A `.lens` file names its scene but holds neither the capture nor
these values.

The CALIBRATE button on the SIMULATION page matches the simulation to your printer: print the 3D printer test, compare
it with the sample pictures step by step, and apply the result to the same config. The samples and their settings are
in `assets/calibration`: `steps.toml` describes the steps, and `render.py` renders the pictures again after the
simulation has changed.

## Scenes

The environments are folders (the studio is in the engine, the bed in `scenes/bed`, CUSTOM in `scenes/_custom`): a `scene.toml`
manifest and a `scene.wgsl` shader each. Add your own there, or in the config folder, and they hot-reload while the
app runs. `layerlens scenes` lists and validates them. The [scene guide](../layerlens-engine/crates/render/scenes/README.md) covers the interface, the
manifest and how to make scenes look real.

Not done: packaging (app bundle, installer, AppImage).

## Licence

MIT OR Apache-2.0. Fonts: SIL OFL 1.1 (see NOTICE).
