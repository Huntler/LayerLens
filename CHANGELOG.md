# Changelog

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
