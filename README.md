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
a second to about two minutes. Every effect has a slider. [How it works](#how-the-simulation-works).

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

Needs stable Rust 1.92 or later and the engine next to this folder:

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

## How the simulation works

The simulation follows the G-code move by move, in the order the printer makes the moves, so every line meets what the earlier ones left behind.
It is a model of **lines**, not of the fluid inside them: each piece of line, a *bead*, has a position, a width, a height and a
temperature history. The same file, settings and seed always give the same print.

```
G-code ─▶ firmware planner ─▶ nozzle ─▶ laid line ─▶ gravity ─▶ next layer
              + vibration     pressure     │  ▲       what hangs sags or falls
                                           ▼  │
                                   heat in the whole part
G-code ─▶ stress in the growing part ─────────────────▶ bends the finished print
```

### 1. Motion

The planner of the firmware is rebuilt: trapezoidal speeds with full look-ahead, limited at corners by jerk (Marlin, Bambu), square corner
velocity (Klipper) or junction deviation. This gives the true speed and time at every point.

Each axis then rings like a weight on a spring. With $e$ the distance from the commanded position and $a$ the acceleration:

$$e'' + 2\zeta\omega\,e' + \omega^2 e = -a$$

The acceleration is constant within a ramp, so this is solved exactly instead of in small steps. Input shaping (ZV, MZV) splits
each command into delayed impulses. Friction in the guides makes an axis trail behind.

### 2. Nozzle

The melt runs through a melt zone, a cone and the bore. Its viscosity follows the Cross-WLF model: it falls with temperature and with shear.
The pressure comes slice by slice from the shear stress $\tau$ at the wall:

$$\Delta P = \frac{4\,\tau\,L}{D}$$

Melt, filament and Bowden tube give way under this pressure, so the flow lags behind the feeder (about 31 ms for PLA with a direct
drive, 238 ms for TPU). Thin starts, thick corners, seams, ooze and strings all follow from this one store of plastic. Pressure advance and
retraction act on it as they do on the printer.

### 3. The laid line

Plastic fills the room that is really there: down to the plastic below and sideways to its neighbours. A line of cross-section $A$ and height
$h$ has round sides, so its width is

$$w = \frac{A}{h} + \left(1 - \frac{\pi}{4}\right) h$$

Surplus is squeezed to the free side, upwards and back into the nozzle; a shortage leaves a gap. Thin, hot walls lean away from the
nozzle and come back, which makes lumps. The first layer adds bed shape, squeeze and elephant foot.

### 4. Heat and welding

The heat equation is solved on a grid that fills as the plastic is laid, in cells of 0.6 mm (larger for very big prints):

$$\rho c\,\frac{\partial T}{\partial t} = \nabla\cdot(k\,\nabla T) + q$$

Free faces lose heat to air moved by the fans, and the first layer loses it to the plate. The part fan is a jet around the nozzle that reaches faces
turned away from it less.

Two lines weld while the polymer chains can crawl across the seam (reptation). The strength reached is

$$s \sim \left(\int \frac{dt}{t_\mathrm{rep}(T)}\right)^{1/4}$$

where the reptation time $t_\mathrm{rep}$ follows from the same viscosity curve as the flow. It gives the strength of every layer.

### 5. Plastic in the air

Where too little of a line's width has plastic below it, the nozzle cannot press it down and it becomes a **strand**: a chain of short pieces, each
with three rings of their own temperature. Weight, air drag, tension, bending, contact and friction are solved together in every step (implicit
Euler with Newton's method). Each ring is a viscoelastic Maxwell body, so one law covers melt, rubber and glass.

There is no rule for the longest possible bridge. A strand spans a gap, droops, sticks to what it touches while hot, or falls, and the next
layer is laid on whatever came of it.

### 6. Stress and warping

Every new layer shrinks on the cooler one below. A coarse grid of elastic cells is solved as the part grows. The plate holds like springs that let go
where they are pulled harder than the grip of this plastic on this plate, so corners lift. Afterwards the part cools to room temperature.
Where the stress is higher than the weld, layers split. The nozzle can hit what stands too high, knock over a slender part, or
make a motor lose steps, which shifts all later layers.

### 7. Rendering

The beads go into a bounding volume hierarchy and are path-traced as round-sided bodies, so grooves cast real shadows. A voxel copy of the print
tells how deep each filament lies and lets light shine through thin, translucent layers.

### Inspection and optimization

INSPECT compares every simulated bead with the planned one and groups the differences into flaws. OPTIMIZE uses Bayesian optimization: a
Gaussian process learns from the versions tried so far how good others are likely to be, and picks the most promising one next.

### How far to trust it

Parts of the model were compared with published measurements:

| What | Compared with | Result |
|---|---|---|
| Sag of cooling PLA strands | Pricci, *Polymers* 2025, 17(21), 2858 | 0.79 × the measured sag on average |
| Lift of ABS blocks, 30 to 120 mm | Ramian et al., *Materials* 2021, 14(22), 7070 | 0.98 × on average, each within 25 %; one factor is fitted |
| Weld strength of PLA | Heuer et al., *Manufacturing Rev.* 2021, 8, 32 | same order of magnitude |

Overhangs and bridges were also adjusted to photos of a test part from a Bambu Lab X2D. Other values are estimates, above all the grip of the plate and the
stress that stays in the plastic. [CONSTANTS.md](https://github.com/Huntler/layerlens-engine/blob/main/CONSTANTS.md) lists every
constant and marks the estimated ones. Treat the result as a well-founded guess, not as a guarantee.
