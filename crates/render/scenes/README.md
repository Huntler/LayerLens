# Scenes

A **scene** is the environment the print is photographed in: the studio desk, the book on a pillow, the print bed,
the workbench.
Each scene is a folder. `studio`, `book` and the template ship with the renderer (`crates/render/scenes/`), `bed` and
`workbench` with the LayerLens app (`scenes/`). Put your own in the app's `scenes/`:

```
scenes/
├── studio/            built-in
│   ├── scene.toml     manifest: label, hero camera, lens, light, colours, textures, parameters
│   └── scene.wgsl     geometry and materials: three WGSL functions
├── book/
├── bed/
├── workbench/         cutting mat, bit kit and its lid: SDF props, metals, dirt, a PNG texture
├── _template/         a commented starting point (folders starting with "_" are ignored)
└── README.md          this file
```

In the code and the spec a scene is called a *setting* (`render::Setting`, `render::SettingDef`); `render::Scene` is
something else (the print on the GPU).

## Quick start

```sh
cp -r crates/render/scenes/_template scenes/desk   # the folder name is the scene's id
$EDITOR scenes/desk/scene.toml                # label, camera, light …
$EDITOR scenes/desk/scene.wgsl                # geometry and materials
layerlens scenes                              # lists every scene and compiles each on the GPU
layerlens demo_assets/benchy-medium.gcode.3mf # the new scene appears in the scene picker
```

While the app runs, **scene folders hot-reload**: save `scene.toml`, `scene.wgsl` or a texture and the view updates
within a second. A shader error shows in the footer (hover it for the full compiler message, with line numbers
relative to `scene.wgsl`). The app keeps rendering the last version that compiled, or the studio as a fallback.

From the command line:

```sh
layerlens render print.gcode.3mf --setting workbench --out shot.png --size 2048x2048 --samples 512
```

## Where scenes are loaded from

Later sources override earlier ones with the same id:

1. **Built-in:** embedded into the binary at build time. A folder added to `crates/render/scenes/` is embedded
   automatically; one in the app's `scenes/` must also be listed in `apps/layerlens-app/src/scenes.rs`.
2. **`./scenes`** in the current directory, when it exists. Running from a checkout therefore loads the app's
   scenes from disk, so they hot-reload without a rebuild. For `studio` and `book`, add
   `--scenes crates/render/scenes`.
3. **The user's config folder:** `~/Library/Application Support/de.layerlens.LayerLens/scenes` (macOS),
   `~/.config/layerlens/scenes` (Linux), `%APPDATA%\layerlens\LayerLens\config\scenes` (Windows).
4. **`LAYERLENS_SCENES`:** one or more folders, separated like `PATH`.
5. **`--scenes DIR`** on the command line (GUI, `render`, `scenes`).

`layerlens scenes` prints the search path and where each scene came from.

## `scene.toml`

Every key is optional. `_template/scene.toml` lists all of them with their defaults.

| Section | Key | Meaning |
|---|---|---|
| | `label` | UI label, upper case (default: the folder name) |
| | `description` | One sentence, shown by `layerlens scenes` |
| | `order` | Position in the scene picker (built-ins use 1–4). Keys `1`…`9` select the first nine scenes. |
| `[auto]` | `max_print_height_mm` | Pick this scene automatically for prints lower than this (the smallest matching limit wins) |
| | `default` | The fallback when no height rule matches (the bed says `true`) |
| `[camera]` | `yaw`, `pitch`, `zoom` | The hero camera, in radians. Yaw 0 looks from −Y towards +Y; pitch ±1.45; zoom 1 fits the print's box to 86% of the view |
| | `frame_min` | `[x, y]` mm: frame at least this box around the print, so small prints still show the scene |
| | `focus` | Automatic depth-of-field target: `"center"` (bounding-box centre) or `"top"` (centre of the top face) |
| `[lens]` | `dof`, `aperture_mm` | Depth of field and its strength (thin-lens aperture radius) |
| | `vignette`, `vignette_strength` | Vignette |
| | `model` | `"none"`, `"23mm"`, `"27mm"`, `"35mm"` |
| `[plate]` | `default` | The print's bottom-face texture: `"smooth"`, `"textured"`, `"engineering"` |
| `[light]` | `key` | Linear radiance of the key light: the irradiance on a surface at the print's centre facing it |
| | `kind` | `"softbox"` (a rectangle facing the print) or `"window"` (vertical, as in a wall) |
| | `distance` | Distance of the light from the print's centre in mm; light falls off with distance across the scene. The user's azimuth and elevation (Shift-drag) place it around the print |
| | `size` | `[width, height]` of the light in mm: larger gives softer shadows |
| | `angular_radius` | Without `distance`: an infinitely distant light of this radius in radians (every point gets the same light) |
| | `horizon`, `zenith`, `ground` | The sky: `horizon + (zenith − horizon)·√up` above the horizon, `ground` below |
| `[imperfections]` | `strength` | Default of the user's IMPERFECTIONS control, 0–1 (`--imperfections PERCENT` on the CLI). 0 renders a perfect print |
| | `banding`, `strings`, `scars`, `layer_color`, `dust`, `fingerprints`, `bloom` | Weight of each print imperfection: 1 = a typical print (default), 0 = off, up to 3 |
| `[colors]` | `under` | Linear colour beneath the print. It shows through translucent bottoms, e.g. white paper in the book |
| | `backdrop` | A linear colour your shader can read as `P.backdrop` |
| `[[texture]]` | `slot` | 0–3: read as `scene_tex0` … `scene_tex3` |
| | `file` | A PNG in the scene folder |
| | `generator` | Instead of a file: `"typeset-pages"` (the book's two pages, coverage in `.r`) |
| | `srgb` | `true` for colour images (decoded to linear when sampled); `false` for data: normals, heights, roughness, masks |
| `[params]` | `values` | Up to 8 rows of up to 4 numbers, read as `scene_params[0]` … `scene_params[7]` (`vec4<f32>`) |

Use `[params]` for anything you want to tune without touching the shader: sizes, colours, roughness, noise scales.
Edits hot-reload like everything else.

## `scene.wgsl`: the interface

A scene implements exactly these three functions:

```wgsl
// Closest hit of a ray with the scene geometry, closer than tmax; no_hit() for a miss.
// Camera, bounce, shadow (key light) and ambient-occlusion rays all call it.
fn scene_trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32) -> SHit

// The material at a hit: m is the material id that scene_trace put into SHit.mat.
fn scene_surface(p: vec3<f32>, n: vec3<f32>, m: u32) -> Surf

// What a camera ray sees when it hits nothing (bounce rays see the [light] sky instead).
fn scene_background(rd: vec3<f32>) -> vec3<f32>
```

```wgsl
struct SHit { t: f32, n: vec3<f32>, mat: u32 }                    // t = BIG means "no hit"; n = geometric normal
struct Surf { albedo: vec3<f32>, rough: f32, n: vec3<f32>, cavity: f32, metal: f32 }
```

Start with `var s: Surf;`: WGSL zero-initialises it, so fields you don't set (such as `metal`) are 0.

- `albedo` is linear reflectance (0–1). Use `rgb8(r, g, b)` to convert sRGB bytes. For a metal it is the
  reflectance colour F0: steel about 0.55, chrome and nickel 0.6–0.65, blue anodised aluminium (0.03, 0.17, 0.62).
- `rough` is GGX roughness (0.05 polished … 1 chalky).
- `metal` is 0 for dielectrics (plastic, paper, paint, wood: F0 = 0.04) and 1 for bare metal. Metals reflect what is
  around them: their bounce follows the GGX lobe and sees scene geometry up to 120 mm away, the `[light]` sky beyond.
  In-between values blend the two (dirty or coated metal).
- `n` is the shading normal; perturb it for bumps, grain and weave. Keep it on the same side as the geometric normal.
- `cavity` (0–1) darkens ambient and indirect light in creases.

**Coordinates.** Millimetres, Z up. The print sits at its G-code position with its bottom face on z = 0. Build your
scene around `print_center()` (the scene must not intersect the print). The bed scene uses absolute coordinates
because the plate is fixed; the others place everything relative to the print centre.

### What the prelude provides

The shared code is compiled before your file: `crates/render/src/shaders/common.wgsl`, `volume.wgsl` and
`scene_api.wgsl`.

| Name | What |
|---|---|
| `no_hit()`, `closer(a, b)` | Building blocks for `scene_trace` |
| `ray_plane_z(ro, rd, z, tmax) -> f32` | Distance to the plane z = const from above, else `BIG` |
| `ray_box(ro, rd, bmin, bmax, tmax, mat) -> SHit` | Axis-aligned box |
| `ray_sphere(ro, rd, center, radius, tmax, mat) -> SHit` | Sphere |
| `print_center()`, `print_size()`, `print_top()` | The print's bounding box (mm) |
| `bed_plate(p, n, P.setting.y) -> Surf` | The PEI plate the user selected (smooth/textured/engineering) |
| `scene_tex0…3`, `scene_samp` | Your textures. Sample with `textureSampleLevel(scene_tex0, scene_samp, uv, 0.0)`; the sampler is linear and repeats |
| `scene_params[0…7]` | Your `[params]` |
| `P.backdrop.xyz`, `P.under.xyz` | The `[colors]` values |
| `hash11`, `hash21`, `vnoise`, `fbm` | Value noise and 4-octave fBm: the main tools for natural variation |
| `rgb8`, `srgb_to_lin`, `lin_to_srgb`, `luminance` | Colour helpers |
| `PI`, `BIG` | Constants |

**Reserved names.** Everything above, plus the renderer's own functions and globals: `P`, `layers`, `voxel`, `sky`,
`trace_volume`, `world_trace`, `print_surface`, `brdf`, `metal_sample`, `Lobe`, `path`, … Give your own functions and
constants a scene prefix (`wb_leg`, `WB_M_TOP`) to avoid clashes. A clash is reported as `redefinition of …`. WGSL
also reserves many ordinary words as keywords (`patch`, `filter`, `sample`, `type`, `target`, `module`, …); the
compiler names them (`name `patch` is a reserved keyword`).

## Writing realistic scenes

**Scale is everything.** The print is a few centimetres; real wood grain, paper fibres and fabric weave have
millimetre-sized structure. Model detail at its real size in mm, and check it close up (zoom 5–10) as well as at the
hero framing.

**Albedo ranges.** Real materials sit between about 0.03 (black rubber, charcoal) and 0.85 (fresh snow, white paper).
Avoid pure 0 and 1. The book's paper is sRGB (243, 234, 214); the oak table is (206, 170, 126).

**Roughness.** Paper and fabric 0.85–0.95, raw wood 0.6–0.8, oiled wood 0.45–0.55, leather 0.5, PEI 0.2–0.7.
Very low roughness (< 0.15) looks wet. Vary roughness slightly with noise; uniform roughness looks CG.

**Break up perfection.**
- Multiply albedo by `0.94 + 0.12 * fbm(q * scale)` for large blotches.
- Add per-element shade with `hash21(cell)` (planks, tiles, stitches, sheets).
- Perturb the normal with the gradient of a noise height.

The book's `paper()`, `oak()` and `knit()` functions are worked examples of all three.

**Contact and shadows come for free.** The key light casts shadows of the print onto the scene, and of the scene onto
the print, because `scene_trace` answers shadow rays too. Put the scene's surface exactly at z = 0 under the print so
it really rests on it. Leave a gap and the print floats.

**Curved and organic shapes: height fields.** The book scene marches a height field `h(x, y)` with distance-bounded
steps, then bisects for a precise hit (`trace_book` in `book/scene.wgsl`). It is the easiest way to model pillows,
cloth, terrain and carved surfaces. Keep the height function cheap, because it is evaluated many times per ray. Put
an early exit above the highest point (`BOOK_HMAX`) so upward shadow rays return at once.

**Hard-surface props: signed distance fields.** For objects made of rounded boxes, cylinders and holes (tools, trays,
boxes), write a distance function and sphere-trace it *inside the prop's bounding box only*: `wb_lid_trace` and
`wb_kit_trace` in `workbench/scene.wgsl` are worked examples .
- Rounded boxes come from a 2D rounded rectangle extruded with rounded edges (`wb_rrect`, `wb_extrude`). Holes are
  `max(solid, -hole)` and assemblies are `min(a, b)`.
- Repeated parts (60 bits in foam) use domain repetition: look up the cell under the point and evaluate only that
  cell's part and the neighbours that lean into it. Cap the step at about one cell, or the march jumps into a
  neighbour it didn't look at.
- Use a small hit threshold (0.0005 mm + 0.00005·t) and take the normal from central differences (ε ≈ 0.006 mm). A
  loose threshold or a minimum step lands hits inside the solid, and the normals show contour-like terraces.
- Put millimetre detail (knurling, foam pores, machining marks) into the shading normal, not the geometry.
- Dirt sells it: dust that collects along walls and in creases (`wb_dust`, a haze that grows near edges),
  lint fibres (`wb_lint`), oxidised spots and fingerprints as albedo and roughness masks (`wb_grime`), worn-bright
  knurl peaks, and scratches.

**Clutter and wear (IMPROVEMENT.md R7, R8).** Large, empty, evenly lit surfaces look synthetic. A real desk
always has a few things on it that have nothing to do with the subject. The workbench is the worked example
(`wb_clutter_trace`, `wb_smudge`, `wb_mat_height`).
- **Break up big planes.**
  - Give a wall a slight gradient: darker up high and towards one side.
  - Give it a horizontal line, such as a skirting board or cable trunking.
  - Add one fitting, such as a socket or a switch.
- **Lead the eye with a line,** such as a cable across the back of the surface. It is easy to get wrong: a
  cable of perfect capsules on a smooth curve looked artificial on the workbench and was removed.
- **Frame the shot with something near the camera.** Put a prop at a frame edge, nearer than the focus (a tape roll,
  a mug, a hand tool). Depth of field blurs it, which says "photo".
- **Leave one or two small things around:** a pen, crumpled paper, a scrap of print.
  - Keep each clear of the print by a margin that grows with `print_size()`.
  - Check the hero framing with a small and with a large print.
- **Show the surfaces were used:**
  - knife cuts and scuffs;
  - fingerprints and wipes on anything with a sheen, as roughness masks with ridges that fade to their mean below
    a pixel;
  - dust and crumbs that collect along walls;
  - a mat warped by a few tenths of a millimetre, with lifted edges, so its reflections wobble. Put that in the
    shading normal, not the geometry, so the print still rests on z = 0.
- **Put the amounts in `[params]`,** so a scene can be tidied up without editing the shader (the workbench's `[5]`
  and `[6]`).
- **Bound every prop by a box tested first.** Shadow and bounce rays run `scene_trace` too. The workbench's clutter
  costs about 12 % of its quick-preview frame rate.

**Fine printed patterns** (grids, scales, text) alias: there are no mipmaps, and the quick preview doesn't jitter
pixels. Filter procedurally: the workbench mat computes the pixel footprint (`wb_footprint`: distance ×
`P.cam_up.w`, widened at grazing angles), draws each line with a footprint-wide edge (`wb_line`) and fades the pattern
to its mean coverage once the footprint approaches the spacing. Text comes from a small glyph atlas (`digits.png`)
that the shader lays out.

**Matching a photo.** Model at the photo's real scale; for example, a cutting mat's grid is exactly 10 mm. Then render
from a similar viewpoint and compare side by side. Close-ups (`--camera YAW,PITCH,ZOOM,PANX,PANY` with a large zoom and
pan) show whether detail holds up.

**Performance.** `scene_trace` runs for every camera, bounce and shadow ray: keep it analytic where you can and bound
loops. Test each prop's bounding box first. A slow scene shows up as a slow quick-preview while orbiting.
`SCENE=<id> cargo run --release -p layerlens-render --example bench_viewport -- print.gcode.3mf` measures it. The
workbench, with about 60 sphere-traced bits, runs at about 40% of the studio's
quick-preview frame rate (117 vs 283 fps at 1080p on an M3 Pro), which is still interactive.

**Lighting.** The `[light]` values are linear radiance. Exposure is normalised so that a flat, unshadowed, lit top
at the print's centre shows exactly its albedo (elsewhere the key light's distance falloff makes it brighter or darker), so you can change the light's colour and balance without blowing out the image.
- A warm `key` with a cool `zenith` reads as window light.
- A larger `size` gives a big, soft source; a smaller `distance` gives a stronger gradient across the scene.
- A darker `horizon` and `ground` give a moody, low-key look.

**Depth of field and the vignette** hide aliasing in distant detail and focus the eye on the print. Most photographic
scenes want them on (`[lens]`).

**Textures.** PNG, up to the GPU's limit (usually 8192 or 16384 px). There are no mipmaps: a texture minified a lot
shimmers, so size it for its on-screen footprint and let depth of field soften distant parts. Set `srgb = false` for
anything that isn't colour.

**Compare renders.** `cargo run --release -p layerlens-render --example image_diff -- a.png b.png` prints the mean
and maximum ΔE between two renders. It is useful when tuning a scene against a reference photo or an earlier version.

## Limits (for now)

- The sky is the parametric `[light]` sky, not a shader function: exposure normalisation integrates it in closed
  form. Custom sky shaders and HDR environment maps would need a GPU pre-integration pass.
- Four textures, eight `vec4` parameters, no mipmaps, PNG only.
- Scene surfaces are opaque: dielectrics and metals, no glass or subsurface scattering. Dielectric scene surfaces
  show the key light's highlight but don't reflect their surroundings (a glossy black mat doesn't mirror the wall).
