# LayerLens

Photo-realistic renders of sliced 3D prints. LayerLens reads G-code (`.gcode`, `.gcode.3mf`), voxelises the
deposited plastic and path-traces it on the GPU (wgpu: Metal, Vulkan, DX12) with layer lines, top-surface toolpaths,
seams, colour layering and filament translucency, in a studio, on an open book on a pillow, on the print bed, or on
a workbench cutting mat.

This is the app: GUI, command line, `.lens` scene files, and the bed and workbench scenes. Simulation and rendering are in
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
layerlens inspect project.gcode.3mf --assembly   # flaws, and how the parts fit (--json for scripts)
layerlens optimize project.3mf --out better.gcode.3mf --tries 14   # better slicer settings (needs Bambu Studio)
layerlens scenes                                 # list and validate scenes
layerlens screenshot ../layerlens-engine/demo_assets/benchy-medium.gcode.3mf --out ui.png --advanced   # offscreen GUI capture
```

GUI: drag orbits, Shift-drag moves the light, right/middle-drag pans, scroll zooms, double-click resets, Alt-click (or PICK IN VIEW)
focuses. ⌘/Ctrl+O open, ⌘/Ctrl+S save scene (`.lens`), ⌘/Ctrl+⇧+S save as, ⌘/Ctrl+E save image, `1`…`9`
scene, `[` `]` layers (LAYERS tab), `A` assembly, `I` inspect, Home hero camera.

A sliced project with several plates has two views, switched with PLATES / ASSEMBLY above the picture or with `A`. PLATES
shows one plate as it is printed. ASSEMBLY prints every plate with the same simulation, one after the other, takes the
objects off it and puts them together the way the slicer's assembly view has them; the parts appear as they are
finished. Wipe towers, skirts, supports and strings are left out, fallen plastic stays, and a part has its filament's own colour: nothing
shines through thin layers there. On the command line: `layerlens render project.gcode.3mf --assembly --out all.png`.

The CAMERA page (window header) holds the lens and focal length, depth of field, what is in focus and the vignette,
and with them the image size, the look and the samples of the saved image.

The SIMULATION page (window header) holds the settings of the print simulation. Changes are saved to the JSON file
given with `--sim`, or to `simulation.json` in the config folder, and the print follows when a slider is released. The
file also remembers whether the simulation is on.

METHOD chooses how it works. PROCESS, the default, follows the printer move by move: nozzle pressure, the room each line
finds, heat in the whole part, stress, and what sagged or curled before. The print grows in the view while it is simulated,
which takes from a second to about two minutes. FAST adds the effects to the finished print and is done in a second or two.

The INSPECT page (window header, or `I`) shows what is wrong with the simulated print: fallen, sagging, lifted or shifted lines,
weak or split layers, steps in a wall, a part that is knocked over, layer shifts, hits of the nozzle, supports that stick, how much the part shrinks, too little or too much plastic, seams, rough tops and strings. They are found when the simulation is done, coloured on the
grey print and marked with rings. A click on a ring or a line of the list goes there; `N` and `P` go through the list, `X` cuts
the print open at the spot, Esc goes back. Pointing at a line measures it against the plan. In the ASSEMBLY view the page also
measures how the parts fit: the gap as planned and as printed, the overlap that is left at the best place, and the play along
each axis. The sliders set what counts as tight, clashing, loose or open. The limits are estimates,
not checked against real prints yet.

The page also says by how much of the strength of solid plastic the supports hold, and when a print is so large that heat or stress
was followed more coarsely than usual.

The OPTIMIZE page (window header) looks for the slicer settings that print a part best. It needs **Bambu Studio** on the computer
(Flatpak, Snap, AppImage or installed) and says so if it is missing, and a project that still holds the models. Choose what
matters (smooth walls, strength, print time, little support), which settings may change, and how many versions to try. Each version is sliced again,
simulated and inspected; a Bayesian search picks the next one. At the end the page shows the settings, the flaws and the print time before and
after, and saves the best version as a new `.gcode.3mf`. Your file and your open Bambu Studio are left alone.

It can also switch supports on or off, choose trees or straight ones and tune them. Painted supports stand only below the faces where a
simulation without supports shows that the print fails; faces you painted yourself stay as they are. If nothing fails, it leaves
supports off.

The FILAMENTS page (window header) holds the filament library. NEW and DELETE edit it, and ⌘/Ctrl- or Shift-click
chooses several filaments to EXPORT to a TOML file; IMPORT reads such files back, several at once, and asks about the
filaments already in the library under the same name but with other values. Nothing reaches the disk until SAVE LIBRARY.

The scene, the view, the light and everything on the CAMERA page stay for the next print and the next start
(`camera.toml` in the config folder). Only a picked focus point and the bed plate start anew with each print. A `.lens`
file shows its own settings and leaves the kept ones alone.

The CALIBRATE button on the SIMULATION page matches the simulation to your printer: print the 3D printer test, compare
it with the sample pictures step by step, and apply the result to the same config. The samples and their settings are
in `assets/calibration`: `steps.toml` describes the steps, and `render.py` renders the pictures again after the
simulation has changed (about 15 to 20 minutes). The part is "All In One 3D Printer test" by majda107
([Thingiverse 2656594](https://www.thingiverse.com/thing:2656594)), remixed as "Ultimate 3D Printer Test Plate" by Sigala3D. The
defaults were compared with one from a Bambu Lab X2D.

## Scenes

The environments (studio, book on a pillow, print bed, workbench) are folders: a `scene.toml`
manifest and a `scene.wgsl` shader each. Add your own there, or in the config folder, and they hot-reload while the
app runs. `layerlens scenes` lists and validates them. The [scene guide](../layerlens-engine/crates/render/scenes/README.md) covers the interface, the
manifest and how to make scenes look real.

Not done: packaging (app bundle, installer, AppImage).

## Licence

MIT OR Apache-2.0. Fonts: SIL OFL 1.1 (see NOTICE).
