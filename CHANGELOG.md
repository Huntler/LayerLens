# Changelog

## 0.1.0-rc.4

The simulation calculates how the melt flows, instead of laying lines by rules. Built with
[layerlens-engine](https://github.com/Huntler/layerlens-engine) v0.1.0-rc.3.

### New

- Three simulations in the settings: ACCURATE (the new one, and the default), BALANCED (the one of rc.3) and QUICK.
- MELT in the advanced settings of the simulation: size of the nozzle's face, length of the melt zone, fineness of the flow, stiffness of
  the printer in z, and how much of the filament really arrives.
- The filament in the G-code decides how much plastic comes out: too high or too low a flow ratio shows in the print.

### Known limits

- ACCURATE is slow: minutes for a small print, hours for a large one. Making it faster is planned for the next version. BALANCED takes as
  long as before.
- IMPROVE compares its versions with BALANCED.

## 0.1.0-rc.3

LayerLens updates itself. Same engine as rc.2.

rc.1 and rc.2 cannot update themselves, so install this version by hand once.

### New

- At the start LayerLens looks on GitHub for a newer version and asks before it downloads and installs it. It then restarts
  with the print that was open.
- The AppImage, the `.tar.gz`, the macOS app, the Windows installer and the `.zip` update themselves. Other installations get a
  link to the download page.
- Settings: switch off the look at the start, or CHECK NOW. ABOUT names the engine.

### Known limits

- Downloads are checked against the release's checksums, not against a signature.
- Updating on Windows and macOS has not been tried on real machines.

## 0.1.0-rc.2

A new user interface, made for people who print and do not want to learn a renderer first. Built with the same engine as rc.1.

### New

- Pages in the order of the work: PREVIEW, CHECK, IMPROVE, PHOTO, and MY PRINTER beside them.
- A simple mode with the usual options and an advanced mode with all of them. MORE OPTIONS switches between them.
- Tutorials: short tips beside the buttons at the first visit of a page. Each one can be closed, all of them turned off, and
  `F1` or `?` shows them again.
- A question at the first start (simple or advanced, kind of printer), and a start page with samples and the files opened last.
- A settings window (gear at the top right, Ctrl/⌘ + comma): mode, text size, tutorials, detail, picture quality, simulation,
  filaments, all keys, and facts about the computer and the print.
- AS SLICED and AS PRINTED above the picture switch the simulation.
- The calibration remembers where you stopped, and CHECK says whether the printer is calibrated.
- The print time is the one the slicer wrote into the file.
- File dialogs no longer stop the window, and the quick simulation shows the sliced print until it is done.
- `layerlens screenshot --script` clicks through the app, for tests.

### Where things went

| rc.1 | rc.2 |
|---|---|
| VIEW | PREVIEW; scene and light on PHOTO |
| CAMERA | PHOTO |
| SIMULATION, CALIBRATE | MY PRINTER; its switch is AS PRINTED above the picture |
| INSPECT | CHECK |
| OPTIMIZE | IMPROVE |
| FILAMENTS | MANAGE FILAMENTS on PREVIEW, or the settings |
| RESOLUTION (DRAFT, STANDARD, HERO), memory budget, fast preview | settings, PICTURE (FAST, NORMAL, FINE) |
| ADVANCED of a section | advanced mode |

`layerlens screenshot --page` takes the new names; the old ones still work.

## 0.1.0-rc.1

First release candidate. Built with [layerlens-engine](https://github.com/Huntler/layerlens-engine) v0.1.0-rc.1
(see `ENGINE_REV`).

### In it

- GUI and command line (`render`, `info`, `inspect`, `optimize`, `scenes`, `screenshot`) for `.gcode` and
  `.gcode.3mf` files, and `.lens` scene files.
- GPU path-traced renders with layer lines, seams, colour layering and translucent filaments, in four
  environments: studio, book on a pillow, print bed and workbench. Own scenes hot-reload.
- Print simulation with a settings page and a calibration against a test print.
- Inspection of the simulated print for flaws, and the fit of an assembly of several plates.
- Optimizer for slicer settings and supports (needs Bambu Studio).
- Filament library with import and export.
- Packages: Linux x86_64 (AppImage, `.tar.gz`), macOS universal (`.dmg`), Windows x86_64 (installer, `.zip`),
  with file associations for `.gcode`, `.gcode.3mf` and `.lens`.

### Licence

- From this version on CC BY-NC-SA 4.0: non-commercial use, and changed versions under the same licence. Earlier commits were
  MIT OR Apache-2.0.

### Known limits

- The simulation constants are estimates; they are not measured on a calibration print yet.
- The limits of the inspection and the fit of assemblies are estimates, not checked against real prints.
- The optimizer scores come from that simulation and inspection, so they are estimates too.
- The Windows and macOS packages were built automatically and were not started on a real machine.
- The packages are not signed by a registered developer: macOS and Windows warn at the first start
  (see [packaging/README.md](packaging/README.md)).
- macOS: opening a file from Finder does not load it yet. Open it in the app, or drag it onto the window.
- Rendering and simulation need a GPU with Vulkan, Metal or DirectX 12.
- On Linux, the file dialogs (and in some setups start-up) need an XDG desktop portal or `zenity`.
- macOS: quitting with Cmd+Q does not ask about unsaved changes to the filament library (closing the window does).
- `.bgcode` is not read. Files from Bambu Studio, PrusaSlicer, OrcaSlicer and CuraEngine were tried; the Cura application itself
  and SuperSlicer were not. The optimizer works with Bambu Studio projects only.
