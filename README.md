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

## Updates

At the start of the window LayerLens asks GitHub which releases of LayerLens and which tags of the engine there are, and which
engine a new release is built with. The request names only the program and its version; GitHub sees your address, as for any
download. If there is a newer version, LayerLens asks first, then downloads it, checks it against the release's checksums,
installs it and restarts. An installation that it cannot replace (built from source, from a package manager, or in a folder it
cannot write to) gets a link to the download page.

Turn it off under Settings > General > Look for updates at the start. CHECK NOW looks when you ask. The command line never looks.

## Files

LayerLens opens `.gcode`, `.gcode.3mf` and its own `.lens` scenes. Files from Bambu Studio, PrusaSlicer, OrcaSlicer and CuraEngine
are tested.

## First steps

At the first start LayerLens asks whether you want the simple or the advanced mode and what kind of printer you have. Short tips
then point at the buttons of each page. Close one with ×, or turn them all off; `?` or `F1` shows the tips of a page again.

No file at hand? The start page has two samples: a boat that prints well, and an overhang that falls down.

| Page | For |
|---|---|
| PREVIEW | what the print looks like, its colours, and every layer |
| CHECK | what would go wrong, before you print |
| IMPROVE | better slicer settings |
| PHOTO | scene, light, lens, and saving the picture |
| MY PRINTER | calibration, and how your printer prints |

Simple mode shows the usual options. MORE OPTIONS at the end of a column switches to advanced mode, which shows all of them.
AS SLICED and AS PRINTED above the picture switch between the clean toolpaths and the simulated print.

## Keys

| Control | Does |
|---|---|
| Drag / right-drag / scroll | turn / move / zoom |
| Shift-drag | move the light |
| Alt-click | focus on a point |
| `1` … `9` | scene |
| `[` `]` | layer down, layer up |
| Home, double-click | reset the camera |
| `I` | look for flaws, and back |
| `N` `P` `X` | next flaw, previous flaw, cut the print open |
| `A` | all plates put together |
| `R`, Shift + `R` | turn the print by 90° |
| `F1` | tips for this page |
| Ctrl/⌘ + O, S, E | open, save scene, save image |
| Ctrl/⌘ + comma | settings |
| Ctrl/⌘ + plus, minus | larger, smaller texts |

## Preview

Layer lines, seams, colour changes and translucent filament. Click a colour to try another one. Filaments come from a library with
colour, surface and translucency; add your own, and import or export them as TOML files.

## Check

Lists what is wrong with the simulated print: sagging or fallen lines, weak layers, lifted corners, gaps, strings, supports that
stick and more. Click a flaw to see it and what helps against it.

A project with several plates can also be shown put together as in the slicer. CHECK then measures how the parts fit: gaps,
overlaps and play.

## Improve

Choose what matters (smooth walls, strength, print time, little support). LayerLens slices, simulates and checks several versions and
saves the best one as a new file; yours stays as it is. It can also place supports only where the print would fail.
Needs [Bambu Studio](https://bambulab.com/download) and a project that contains the models.

## Photo

The print in a studio, on an open book, on the print bed or on a workbench. Lens and focal length, depth of field, focus, vignette,
image size and look. Pictures can have any size. The settings stay for the next print.

## My printer

The simulation shows the print as the printer would make it, flaws included. The print grows in the view while it is simulated. The settings
offer three ways: ACCURATE calculates how the melt flows and takes seconds for a small print and minutes for a large one, BALANCED takes
less than half as long, QUICK seconds. [How it works](https://github.com/Huntler/layerlens-engine#how-the-simulation-works).

Calibrate it for your own printer: print a test part, compare it step by step with sample pictures, and apply the result. You can stop
and go on later. In advanced mode every effect has a slider too.
The part is "[All In One 3D Printer test](https://www.thingiverse.com/thing:2656594)" by majda107, remixed as "Ultimate 3D Printer
Test Plate" by Sigala3D.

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
