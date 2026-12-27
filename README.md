# LayerLens

See your sliced 3D print before you print it. LayerLens reads G-code, simulates how the printer lays down the plastic, and
renders the result photo-realistically on the GPU.

It is an app with a window and a command line, for Linux, macOS and Windows. The simulation and the renderer live in
[layerlens-engine](https://github.com/Huntler/layerlens-engine).

> **Release candidate.** Many constants of the simulation, the limits of the inspection and the scores of the optimizer are
> estimates. See the [changelog](CHANGELOG.md) for known limits.

## Install

Download a package from the [releases](https://github.com/Huntler/LayerLens/releases):

| System | Package |
|---|---|
| Linux x86_64 | `.AppImage` or `.tar.gz` |
| macOS 11 or later | `.dmg` |
| Windows x86_64 | installer or `.zip` |

You need a graphics card with Vulkan, Metal or DirectX 12. The packages are not signed, so macOS and Windows warn at the first
start: [what to do](packaging/README.md#unsigned-builds).

## Files

LayerLens opens `.gcode`, `.gcode.3mf` and its own `.lens` scenes. Files from Bambu Studio, PrusaSlicer, OrcaSlicer and CuraEngine
are tested.

## Render

Layer lines, seams, colour changes and translucent filament, in a studio, on an open book, on the print bed or on a
workbench. Save pictures of any size with SAVE IMAGE.

| Control | Does |
|---|---|
| Drag / right-drag / scroll | orbit / pan / zoom |
| Shift-drag | move the light |
| Alt-click | focus on a point |
| `1` … `9` | scene |
| `[` `]` | layer down, layer up |
| Home, double-click | reset the camera |
| Ctrl/⌘ + O, S, E | open, save scene, save image |

## Camera

Lens and focal length, depth of field, focus, vignette, image size and look. The settings stay for the next print.

## Simulation

Shows the print as the printer would make it, flaws included. The print grows in the view while it is simulated, which takes from
a second to about two minutes. Every effect has a slider. [How it works](https://github.com/Huntler/layerlens-engine#how-the-simulation-works).

## Calibrate

Matches the simulation to your own printer: print a test part, compare it step by step with sample pictures, and apply the result.
The part is "[All In One 3D Printer test](https://www.thingiverse.com/thing:2656594)" by majda107, remixed as "Ultimate 3D Printer
Test Plate" by Sigala3D.

## Inspect

Press `I` for a list of what is wrong with the simulated print: sagging or fallen lines, weak layers, lifted corners, gaps, strings,
supports that stick and more. Click an entry to see it, step through with `N` and `P`, and cut the print open with `X`.

## Assembly

Press `A` to see all plates of a project put together as in the slicer. INSPECT then also measures how the parts fit: gaps, overlaps
and play.

## Optimize

Searches for better slicer settings. Choose what matters (smooth walls, strength, print time, little support); LayerLens slices, simulates and
inspects several versions and saves the best one as a new file. It can also place supports only where the print would fail.
Needs [Bambu Studio](https://bambulab.com/download) and a project that contains the models.

## Filaments

A library of filaments with colour, surface and translucency. Add your own, and import or export them as TOML files.

## Scenes

A scene is a folder with a `scene.toml` and a `scene.wgsl` shader. Put your own in the config folder; they reload while the app runs. See the
[scene guide](https://github.com/Huntler/layerlens-engine/blob/main/crates/render/scenes/README.md).

## Command line

```sh
layerlens print.gcode.3mf                                  # open the window
layerlens render print.gcode.3mf --out print.png --size 2048x2048 --samples 512
layerlens info print.gcode.3mf --json                      # layers, tools, colours, size
layerlens inspect print.gcode.3mf --assembly               # flaws, and how the parts fit
layerlens optimize project.3mf --out better.gcode.3mf --tries 14
layerlens --help                                           # everything else
```

## Build from source

Needs stable Rust 1.92 or later, [Git LFS](https://git-lfs.com) and the engine next to this folder:

```sh
git clone https://github.com/Huntler/layerlens-engine
git clone https://github.com/Huntler/LayerLens
cd LayerLens
cargo run --release
cargo test --release     # GPU tests skip without a GPU
```

[packaging/README.md](packaging/README.md) explains how to build the packages.

## Licence

[CC BY-NC-SA 4.0](LICENSE): you may use, change and share LayerLens for non-commercial purposes if you name the authors.
Forks and other changed versions that you share must use the same licence. Fonts and libraries keep their own licences, see [NOTICE](NOTICE).
