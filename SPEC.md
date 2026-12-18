# SPEC: LayerLens, a G-code renderer with print simulation

*Draft 2, 2026-11-27. "LayerLens" is a working name; replace it everywhere (wordmark, crates, binary) if renamed. This
document is self-contained: it describes everything needed to build the renderer, its library interfaces, the
standalone application and its visual design from scratch.*

---

## 1. Purpose

LayerLens turns a sliced print (G-code) into a photo-realistic image of the finished object, as if it had been printed
and photographed. It uses GPU path tracing with denoising, depth of field and a vignette, in a choice of settings
(studio, an open book on a pillow, the print bed), with a light you can drag.

It is **a mixture of real simulation and cheap tricks**:

- **Simulated from the G-code:** where plastic was deposited, how wide each line is, which filament, which layer, which
  direction the top lines run, where the seams are, and how light passes through stacked translucent filaments.
- **Faked where simulation costs too much and the eye can't tell:** the bead's rounded profile on walls, extrusion
  wobble, layer banding, gloss variation and the bed texture on the bottom face. These are normal maps and procedural
  detail on top of a coarse voxel volume.

The rule: **geometry at the voxel resolution is real; everything finer than a voxel is a convincing, data-driven
illusion.**

LayerLens ships in three forms (§12):

1. **Library crates** that other Rust projects embed to render G-code (headless, or into their own wgpu/egui
   application).
2. **A standalone desktop application** with a GUI (§13–§14).
3. **A command-line interface** for batch and CI rendering.

### Goals
- Render any common FFF G-code (single- and multi-material) with the look of real prints: layer lines on walls,
  toolpath texture on tops, colour changes and translucency.
- One user-chosen resolution knob, tied to the nozzle, that trades detail for speed and memory.
- Interactive camera, progressive refinement to a clean image, and product images up to 4K.
- A stable, documented, UI-free library API.

### Non-goals (v1)
- Physical process simulation: thermal flow, shrinkage, warping, sagging (beyond the optional bridge droop), stringing,
  ooze, under-extrusion (beyond the line width implied by E).
- Editing G-code, or slicing.
- Non-FFF processes (resin, SLS); non-planar or 5-axis toolpaths.
- Spectrally exact colour: colours are calibrated to look right (§16 targets), not measured.

## 2. Terms

| Term | Meaning |
|---|---|
| **Segment** | One extruding move (start, end, width, layer, filament, feature) after interpretation |
| **Layer** | All extrusions at one Z. Layers are indexed `0…L−1` with their own `z_top` and `height` (variable layer height allowed) |
| **Voxel** | A cell of the volume: **anisotropic**, `r × r` in XY (the resolution) and exactly one layer tall in Z |
| **Brick** | 8 × 8 × 8 voxels: the unit of sparse storage and empty-space skipping |
| **Feature** | The slicer's role for a segment: outer wall, inner wall, top, bottom, sparse infill, solid infill, bridge, support, ironing, wipe tower, skirt/brim |
| **TD** | Transmission distance of a filament: the thickness at which 5% of the light still gets through (the convention filament makers and colour-layering tools publish) |
| **spp** | Samples per pixel |
| **Setting** | The environment the print is shown in (studio, book, bed) |

Units are millimetres and radians unless stated otherwise. Z points up, and the bed's front-left corner is the
origin, as in G-code.

## 3. Inputs

### 3.1 Files
| Format | v1 | Notes |
|---|---|---|
| `.gcode` (plain text) | ✅ | Bambu Studio, Orca Slicer, PrusaSlicer, SuperSlicer, Cura |
| `.gcode.3mf` | ✅ | A zip with `Metadata/plate_N.gcode`; the user picks a plate if there are several |
| `.bgcode` (Prusa binary) | later | heatshrink + MeatPack decoding |

### 3.2 Interpretation (must handle)
- `G0`/`G1` (X Y Z E F) and `G2`/`G3` arcs (I J or R), tessellated to ≤ `r / 4` chord error.
- `G90`/`G91` and `M82`/`M83` (absolute/relative, XYZ and E separately), `G92` resets.
- Retraction (negative E), firmware retraction `G10`/`G11`, wipe moves (travel with negative E). None of these deposit.
- Tool and colour changes: `T0…Tn`, `M600`, Bambu AMS (`M620`/`M621` blocks), Prusa MMU.
- Metadata comments: `;LAYER_CHANGE`, `;Z:`, `;HEIGHT:`, `;WIDTH:`, `;TYPE:` (Prusa, Orca, Bambu); `;LAYER:`, `;TYPE:`
  (Cura). Seams are the first extrusion of each wall loop.
- Header metadata: nozzle diameter, filament diameter, filament colours (`filament_colour`, `extruder_colour`), filament
  types, print time per layer when present. Anything missing comes from settings with defaults: nozzle 0.4, filament
  1.75 mm.
- Z hop and vase mode. Layer Z is taken from extruding moves only. Spiral vase is bucketed into layers by `height`.
- Unknown commands are ignored and counted; parse warnings are reported (§12.4), never fatal unless no extrusion was
  found.

### 3.3 Derived per segment
- **Width** from extrusion volume: `w = E · π(d_f / 2)² / (len · h)`. A `;WIDTH:` comment wins when present. Clamp to
  `[0.5, 2.5] × nozzle`, and ignore segments shorter than `r / 4` for the estimate (they inherit the previous width).
- **Height** `h` = the layer height. **Direction** = `atan2(b − a)`, folded to `[0°, 180°)`.

### 3.4 Filaments
Each tool maps to a **filament**:

| Field | Meaning |
|---|---|
| name | for example "PLA Basic Jade White" |
| colour | sRGB |
| TD | in mm |
| surface | matte, basic, silk, or translucent; sets roughness and sheen (§7.1) |

The mapping is filled in this order:

1. Colour from the G-code header.
2. The closest match by colour (ΔE in CIELAB) in the user's **filament library** (§13.5) supplies TD and surface.
3. The user can override everything.

When the TD is unknown, it is estimated from lightness: `TD ≈ 0.6 + 5 · L*/100` mm. Estimated values are flagged in the
UI.

**Built-in library defaults** (sRGB, TD in mm, from manufacturer hex tables and community TD measurements; TDs vary by
spool):

| Name | Colour | TD |
|---|---|---|
| PLA Basic Jade White | #FFFFFF | 5.6 |
| PLA Basic Black | #000000 | 0.6 |
| PLA Basic Light Gray | #D1D3D5 | 1.7 |
| PLA Basic Gray | #8E9089 | 3.0 |
| PLA Basic Dark Gray | #545454 | 1.0 (estimated) |
| PLA Basic Blue Grey | #5B6579 | 3.08 |
| PLA Basic Beige | #F7E6DE | 8.0 |
| PLA Basic Red | #C12E1F | 4.0 |
| PLA Basic Orange | #FF6A13 | 5.28 |
| PLA Basic Yellow | #F4EE2A | 6.0 |
| PLA Basic Green | #00AE42 | 2.1 |
| PLA Basic Cobalt Blue | #0056B8 | 1.2 |
| PLA Basic Blue | #0A2989 | 4.0 |
| PLA Basic Brown | #9D432C | 1.1 |
| PLA Basic Magenta | #EC008C | 3.0 |
| PLA Basic Pink | #F55A74 | 5.3 |
| PLA Matte Ivory White | #FFFFFF | 3.4 |
| PLA Matte Charcoal | #000000 | 0.6 |
| PLA Matte Ash Gray | #9B9EA0 | 1.5 (estimated) |
| PLA Matte Marine Blue | #0078BF | 0.5 |
| PLA Matte Scarlet Red | #DE4343 | 1.8 |
| PLA Matte Mandarin Orange | #F99963 | 3.0 |

## 4. Simulation model

### 4.1 What is real and what is faked

| Aspect | Real (from G-code) | Faked (trick) | Why it's fine |
|---|---|---|---|
| Shape at ≥ `r` scale | ✅ voxels from deposited lines | — | the silhouette and form are right |
| Wall position between voxels | ✅ per-layer 2D distance field (§5.3) | — | curved walls stay smooth at a coarse `r` |
| Layer lines on walls | layer index and height | bead profile as a **normal map** (§6.1), with real geometric bulge up close | the eye reads lines from shading, not silhouettes |
| Top surface lines | ✅ line direction and distance to the line centre per top voxel | ridge relief from that data (§6.2) | real data, cheap shading |
| Seams | ✅ seam positions | a small bump and blob (normal plus a tiny offset) | — |
| Colour layering | ✅ filament per voxel and per layer | — | — |
| Translucency | ✅ Beer–Lambert through voxels along the ray | depth cap at a few TD (§7.2) | deeper plastic contributes nothing visible |
| Bottom face | — | bed texture: smooth or textured PEI, glossy | the first layer copies the plate |
| Extrusion wobble and banding | — | per-layer seeded noise in the wall normal and a tiny width jitter | breaks CG perfection |
| Bridges and overhangs | ✅ geometry, bridge lines | optional sag: bridge segments droop by `k · span²` (default `k = 0.002 / mm`, capped at one layer) | cheap and plausible |
| Stringing and ooze | — | ❌ not v1 | — |

### 4.2 Deposition and voxelisation
For each layer `ℓ`, each segment is drawn into the layer's 2D slice as a **stadium** (a capsule footprint) of width `w`
around its centre line. Per voxel, the rasteriser keeps:

- **occupied**: covered by any footprint, with coverage ≥ 50% after supersampling 2 × 2 per voxel;
- **filament**: from the segment covering the voxel centre, the latest one winning (matches print order);
- **feature** of that segment;
- **line direction** and **signed distance to the nearest line centre**, for the top texture (§6.2);
- **2D edge distance**: the signed distance from the voxel centre to the boundary of the union of footprints in this
  layer (positive inside), quantised (§5.2).

After all layers, classification flags are set per voxel:

| Flag | When |
|---|---|
| `TOP` | the voxel above is empty |
| `BOTTOM` | the voxel below is empty, or it is layer 0 |
| `WALL` | an XY neighbour is empty |
| `SEAM` | within `w` of a seam point |
| `CORE` | deeper than the optical cap from any empty voxel (§7.2); stored per brick |

Rasterisation runs in parallel per layer and must be deterministic (same input → bit-identical volume).

### 4.3 Resolution
One user setting, **`r` = voxel size in XY**, given relative to the nozzle diameter `n`:

| Preset | `r` | Use |
|---|---|---|
| Draft | `n` (0.4 at a 0.4 nozzle; 0.2 at a 0.2 nozzle) | huge prints, fast preview; one voxel per line |
| **Standard (default)** | `n / 2` | two voxels per line: perimeters and infill gaps resolve |
| Hero | `n / 4` | close-ups and product shots of small prints |
| Custom | 0.05 – 1.0 mm | — |

Z resolution is always **one voxel per layer**: the layer is the natural, exact Z quantum. Variable layer heights come
from a per-layer table `z_top[ℓ]`, `height[ℓ]`.

If the estimated memory (§5.4) exceeds the device budget, the renderer **chooses the next coarser preset itself** and
reports it. It never crashes on a device limit.

## 5. Data structure

### 5.1 Sparse brick volume
- A **brick grid** covers the print's bounding box (wipe tower and skirt optional, toggled by feature).
- Each brick entry is: empty, `CORE` (solid and opaque, with only its filament and no per-voxel data), or an index to a
  **brick record**.
- A brick record holds a 512-bit occupancy mask (64 B) and an offset into the voxel attribute array. Voxel `i` inside
  the brick is found at `offset + popcount(mask below i)`.
- **Brick mips:** per brick, the average linear colour, coverage and dominant filament, for level of detail (§6.4) and
  the quick preview (§9.3).

### 5.2 Voxel attributes (32 bits per occupied voxel)

| Bits | Field |
|---|---|
| 4 | filament id (16 tools) |
| 4 | feature |
| 5 | flags: TOP, BOTTOM, WALL, SEAM, spare |
| 6 | top line direction (0–180° in 64 steps) |
| 6 | signed distance to line centre (± w/2 in 64 steps) |
| 7 | 2D edge distance (± 1.5 r in 128 steps) |

Per layer, `z_top` and `height` are kept in a table (f32 × 2 × L).

### 5.3 Sub-voxel walls: per-layer 2D distance field
Inside a layer, the wall surface is the zero set of the **bilinearly interpolated 2D edge distance** of the voxel and
its XY neighbours, combined with the **bead profile** in Z:

```
sdf(x, y, z) = edge2d(x, y) − bulge(u),   u = (z − z_bottom[ℓ]) / height[ℓ] ∈ [0, 1]
bulge(u)     = (h / 2) · (1 − √(1 − (2u − 1)²))      // stadium bead: inset by up to h/2 at the layer boundaries
```

- Far away, the ray hits the voxel box and shading takes its normal from the profile (a normal map, §6.1).
- Up close (when the pixel footprint is below `r / 2`), the ray marches `sdf` inside wall voxels for **real geometric
  layer lines**. It steps by the distance bound (at least `0.02 · r`), then bisects 12 times. A segment start looks
  back `2 × min_step` before bisecting, so thin features at cell borders aren't skipped and no seam shows between
  cells.

This one channel is the main trick that hides the voxel grid: a 0.2 mm grid renders round holes and curved walls
smoothly.

### 5.4 Memory budget (estimates, Standard preset)
Occupied voxels ≈ printed volume / voxel volume (`r² · h`).

| Print | Printed volume | r × r × h | Occupied voxels | Attributes (4 B) |
|---|---|---|---|---|
| Flat bookmark 40 × 120 × 1.3 mm | 6 cm³ | 0.2 × 0.2 × 0.08 | 1.9 M | 8 MB |
| Benchy | 15 cm³ | 0.2 × 0.2 × 0.2 | 1.9 M | 8 MB |
| 150 mm vase (spiral) | 40 cm³ | 0.2 × 0.2 × 0.2 | 5 M | 20 MB |
| Full-plate figurine, 15% infill | 200 cm³ | 0.2 × 0.2 × 0.2 | 25 M | 100 MB |
| Same at Hero (r = 0.1) | 200 cm³ | 0.1 × 0.1 × 0.2 | 100 M | 400 MB → `CORE` culling brings it to about 60–120 MB |

**Budget:** at most 50% of the adapter's `max_buffer_size`. Attribute data is split across buffers no larger than
`max_storage_buffer_binding_size` (often 128 MB by default). Request the adapter's maximum limits at device creation
and check them before allocating.

## 6. Surface detail (the tricks)

### 6.1 Walls (`WALL` voxels, side hits)
- **Bead profile normal map:** the shading normal tilts up or down by `0.85 · asin(2u − 1)`, so every layer reads as a
  rounded bead (lower half facing down, upper half up). Between beads, a **cavity** term darkens the crease:
  `cavity = 1 − 0.45 · exp(−(min(u, 1−u) / 0.12)²)`. The strength fades with distance: when a layer is under 1.5
  pixels, it becomes a roughness increase of up to +0.15.
- **Per-layer variation:** a seeded random offset per layer (`hash(ℓ)`) shifts the bead's lateral position by ±3% of
  `w` and the tint by ±1%: the subtle banding of real prints.
- **Wobble:** low-frequency value noise along the wall (period 2–10 mm, amplitude 0.01 mm), applied to the normal only.
- **Seams:** at `SEAM` voxels, a small vertical bump (+0.03 mm), a short gap and a slightly glossier blob.
- **Overhang underside** (`BOTTOM` above air, not layer 0): roughness +0.2, with droopy normal noise.

### 6.2 Tops (`TOP` voxels, up hits)
- **Ridge relief:** each top line is a rounded ridge. Its height is `relief · (1 − s²)^½` for `s = dist_to_centre /
  (w/2)`, where `relief = 0.18 · h` is the depth of the groove between lines. The normal comes from the stored line
  direction. Lines meet in shallow, slightly darker and rougher valleys: `cavity −0.3`, roughness +0.15 in the groove.
- **Feature-aware:** top and solid infill use the profile above; ironing is almost flat (`relief × 0.15`) and glossier
  (roughness −0.15); sparse infill is shown as is (visible through translucency and openings).
- **Perimeter loops** follow the stored direction, so concentric outer lines and diagonal infill show up naturally.
- **Rounded corners:** where a top edge meets a wall, the edge is rounded with radius `min(n / 2, r)`. This comes from
  the 2D distance field: `sdf` is offset by the radius and the radius added back.

### 6.3 Bottom (`BOTTOM` on layer 0)
The bed texture, selectable:

| Plate | Look |
|---|---|
| Smooth PEI (default) | glossy, roughness 0.2, faint random scratches |
| Textured PEI | pebble normal map (0.3 mm cells), matte, roughness 0.7 |
| Engineering plate | semi-gloss, roughness 0.35 |

Elephant's foot is optional: +3% width on layer 0.

### 6.4 Level of detail
When the pixel footprint covers more than a brick, rays stop at the brick mips (average colour, coverage as opacity).
Mid distances use voxels with normal maps; close up, the sdf march of §5.3 takes over. Each switch is blended over
one octave of footprint to avoid popping.

## 7. Materials and optics

### 7.1 Surface reflection
Lambert diffuse plus a GGX specular lobe for a dielectric (PLA, F0 = 0.04):

```
h = normalize(v + l);  a = max(rough², 1e−3)
D = a² / (π · ((n·h)² (a² − 1) + 1)²)
k = (rough + 1)² / 8;  G = G1(n·v) · G1(n·l),  G1(x) = x / (x (1 − k) + k)
F = 0.04 + 0.96 (1 − v·h)⁵
f = albedo · (1 − F) + π · D G F / (4 (n·v)(n·l))   // returned pre-multiplied by π; the light terms below include it
```

| Surface | Roughness | Extra |
|---|---|---|
| matte | 0.75 | — |
| basic | 0.45 | — |
| silk | 0.25 | an anisotropic sheen along the line direction (stretch the lobe 3× along the direction) |
| translucent | 0.30 | Beer–Lambert transport is more pronounced (§7.2) |

### 7.2 Translucency: the filament optics model
Each filament has a linear colour `c` (from sRGB) and a TD. Absorption per mm and channel:

```
base = −ln(0.05) / max(TD, 0.01)
k_ch = base · (1 + 1.5 · (max(c) − c_ch))   // the brightest channel at the TD rate; others faster, so light tints
T(t)  = exp(−k · t)                          // transmission through t mm
```

**Front-lit colour** of a stack (light enters from above, is scattered back or passes on, so layers below count twice):

```
over(c_below, t) = c · (1 − T(t)²) + c_below · T(t)²
column colour    = fold over(·) from the bottom up, starting with the colour of what lies under the print
```

What lies underneath is the setting's surface (for example white paper: linear `[0.82, 0.80, 0.75]`).

In the renderer:

- **Flat-print fast path:** for columns that are a single solid stack from the bed to the top, with no air inside, the
  top colour is the closed-form fold above. It is precomputed per top voxel column on the CPU and stored in the brick's
  mip data or a per-column table. This is exact for colour-layered prints and costs nothing at render time.
- **General path:** a ray that enters plastic continues inside the voxels. At each change of filament it scatters
  back with probability `1 − T²` of the segment it crossed (Russian roulette on luminance) and takes the filament
  colour; otherwise it accumulates `T` and continues. It exits through walls into the scene.
- **Optical cap:** stop after `3 × max TD` inside plastic and use the opaque colour of the current filament. Bricks
  deeper than the cap from any surface are stored as `CORE` with no per-voxel data. This is the main memory and compute
  saver for big prints.
- **Backlit mode** (lithophanes): a diffuse light plane behind the print and transmission through the full thickness.
  Exposure is set so that the thinnest part of the print shows 92% white.

## 8. Settings (environments)

Every setting declares where the print rests (its "rest point": the centre of the print's bottom face goes there) and
whether it applies depth of field and the vignette. All settings share the **studio light**:

| Light | Value |
|---|---|
| Key light | a softbox: radiance (linear) `[2.2, 2.1, 1.95]`, angular radius 0.05 rad, direction by azimuth/elevation; default azimuth 135° (from the upper left), elevation 40° |
| Sky (environment) | `sky(d) = horizon + (zenith − horizon) · √max(d_z, 0)`; horizon `[0.62, 0.58, 0.52]`, zenith `[0.78, 0.82, 0.88]`; below the horizon `[0.08, 0.075, 0.07]` |
| Exposure normalisation | all light is divided by the irradiance of a flat, unshadowed, lit top: `flat = key · max(sin(elevation), 0.05) + horizon + 0.8 · (zenith − horizon)`. A flat lit top then shows exactly its albedo, so on-screen colours can be compared with the optics model |
| Minimum elevation | 5° (the light can't go under the table) |

### 8.1 Studio
- A desk of linear albedo `[0.36, 0.34, 0.31]` (roughness 0.9) that fades into a dark backdrop `[0.05, 0.05, 0.06]`
  over 260 mm from the print's centre: `c · e^(−d/260) + backdrop · (1 − e^(−d/260))`.
- Rays that miss everything get the backdrop. There is no depth of field and no vignette by default; both can be
  switched on.

### 8.2 Book on a pillow (for flat prints: bookmarks, cards, coasters)
A procedural height field around the print. Coordinates `q` are relative to the print's centre; the print lies on the
pages, across the spine:

| Element | Geometry | Surface |
|---|---|---|
| **Pages** | two pages, each 128 × 196 mm, spine at `x = 0`. Height `−2.4 · e^(−|x|/7) − 1.8 · smoothstep(100, 128, |x|)` (a valley into the spine and a curl at the fore edge), minus `0.8 · smoothstep(86, 98, |y|)` (droop at top and bottom) | warm paper sRGB (243, 234, 214); cloudy formation and fibres along the grain (value noise: `0.6 · cloud + 0.4 · fibre`, colour ×(0.94 + 0.08 f)); paper tooth tilts the normal by 0.035 × the noise gradient; fanned sheet edges near the fore edge as fine darker lines; **typeset text** (below) mixed in as ink sRGB (34, 30, 28) at 92%; roughness 0.85 (+0.1 on ink) |
| **Page block edges** | the 14 mm thick block's sides | sRGB (236, 226, 204) with per-sheet shading in lines 1/11 mm apart; roughness 0.9 |
| **Cover** | 2.5 mm boards protruding 4 mm round the page block | leather brown sRGB (82, 52, 36), slight grain; roughness 0.5 |
| **Pillow** | a rounded square, half-size 212 × 196 mm (superellipse, exponent 4), 70 mm high. Profile `(1 − r^2.2)^0.8`, piping along the seam (+2.2 mm Gaussian at r = 0.975, σ 0.012), pressed down round the book | knitted wool in muted stripes repeating every 190 mm: rust (164, 94, 70) 34 mm, oatmeal (226, 214, 192) 58, mustard (200, 158, 86) 22, oatmeal 46, sage (146, 158, 132) 30. V-stitch relief (stitch 5.2 × 4.2 mm, two slanted loops, ±1.4 mm), per-stitch shade ±12%, cavity 0.62–1.0, roughness 0.95; piping as a twisted rust cord (150, 84, 62) |
| **Table** | light oak planks 145 mm wide, running across | sRGB (206, 170, 126), per-plank shade ±14%, flowing grain, thin dark joints; roughness 0.55. Rays that miss see the oak at 70% |

**The typeset pages:**
- Two facing pages rasterised at 12 px/mm into a single-channel coverage texture, sampled with linear filtering.
- Text: lorem ipsum in EB Garamond (OFL), 10.5 pt on 13.5 pt leading, justified, with first-line indents. Margins:
  inner 18 mm, outer 15 mm, top 24 mm, bottom 26 mm.
- Running heads in letter-spaced small capitals: "LOREM IPSUM" on the left page, "DOLOR SIT AMET" on the right.
  Page numbers 24 and 25.
- The two pages carry different paragraphs.

**Camera effects in this setting:**
- **Depth of field:** a thin lens with an aperture radius of 7 mm, focused on the plane through the print's top centre
  facing the camera.
- **Vignette:** `m · (1 − 0.45 · (|u|·|v|)^1.3 − 0.22 · (|uv| / √2)^2.6)`, with `u, v ∈ [−1, 1]` from the image centre.
  It is darker into the corners than along the edges.

**Default hero camera:** yaw 0, pitch 1.36 rad (almost top-down), zoom 0.31, so the book and the pillow fill the
frame.

### 8.3 Print bed (for 3D prints)
- A textured or smooth plate (as in §6.3, 256 × 256 mm, dark grey (40, 40, 42)), with the print at its real G-code
  position.
- A soft dark enclosure behind it, giving a gradient backdrop.
- Depth of field is on (aperture 3 mm, focus on the print's bounding box centre); the vignette is on.

## 9. Rendering pipeline

GPU only, on `wgpu` compute shaders (WGSL), running on Metal, Vulkan and DX12.

### 9.1 Camera
- Orbit camera around the target (the print's bounding box centre). The eye direction is
  `(cos p · sin y, −cos p · cos y, sin p)` for yaw `y` and pitch `p`, at a distance of `2.2 × max(size_x, size_y)`.
- Pitch is clamped to ±1.45 rad. Near the top (|p| > 1.4) the up hint switches from +Z to +Y.
- **Zoom** scales the focal length, which is first fitted so the bounding box fills 86% of the view from the default
  angle; zoom is clamped to 0.15–30. **Pan** is a screen-space offset in points.
- Double-click resets to the setting's hero camera.

### 9.2 Passes
1. **Trace** (compute, 8 × 8 workgroups).
   - Primary rays with sub-pixel jitter and a thin lens (when depth of field is on).
   - Two-level DDA through the brick grid, then the voxels, skipping empty space; then the surface detail of §6.
   - The setting's height field is marched with distance-bounded steps (step `max(gap / (|d_z| + 2.5 · |d_xy|), 0.04)`)
     and 14 bisection steps.
   - Shading: next-event estimation to the key light (one point on the softbox, shadow ray up to 160 mm), plus one
     cosine-weighted sky sample for ambient occlusion (reach 30 mm). A blocked sky sample sees `0.18 × albedo` (the
     print) or the desk colour × the zenith sky × 0.6.
   - Translucency (§7.2); 2–3 bounces with Russian roulette.
   - Results add up in an accumulation buffer (RGB sum and sample count).
2. **G-buffer** (on the first sample): normal, depth, the albedo averaged over samples, luminance moments.
3. **Denoise** (SVGF-style, run every displayed frame):
   - **Demodulate:** lighting = radiance / max(albedo, 0.03). The per-pixel variance of the mean comes from luminance
     moments. Below 4 spp it is taken from a 5 × 5 neighbourhood on the same surface (weights:
     `(n·n_q)^32 · exp(−|z − z_q| / (0.004 z))`).
   - **5 à-trous passes** with steps 1, 2, 4, 8, 16: a 5 × 5 B-spline kernel `[1/16, 1/4, 3/8, 1/4, 1/16]`, edge-stopped
     by normal `(n·n_q)^32`, depth `exp(−|z − z_q| / (0.004 z · step))` and luminance `exp(−|l − l_q| / σ_l)`, with
     `σ_l = 4 √(variance prefiltered over 3 × 3) + 1e−4`. Variance propagates with the squared weights. Backdrop
     pixels only blend with backdrop.
4. **Develop:**
   - Remodulate with the albedo.
   - Blend from denoised towards raw as samples grow: `mix(clean, raw, smoothstep(0, 1, spp / max_spp))`.
   - Apply the vignette (when on).
   - **Tone:** a film shoulder that leaves values ≤ 0.8 untouched and eases brighter ones towards white:
     `x ≤ 0.8 ? x : 0.8 + 0.2 (1 − e^(−(x − 0.8) / 0.2))`.
   - Convert to sRGB and store into an `Rgba8Unorm` storage texture.

### 9.3 Interaction and refinement
- **While the camera moves:** the quick preview (brick mips plus voxel tops, 1 spp, half resolution, no denoiser
  history), targeting 60 fps. The setting is drawn too, so the background never jumps.
- **After 100 ms of stillness** (the settle delay): progressive path tracing up to the sample limit (default 256;
  16 with FAST PREVIEW on in the output section, for quick testing), with a batch of samples per frame sized
  to about 16 ms of GPU time. The previous picture stays up until the first pass of the new view lands, so a
  settings change never flashes the quick preview.
- Overlays, in HUD type (§14.2) in grey 200: "RENDERING n/256" or "RENDERED" at the bottom left of the view, and
  "LIGHT 135° · 40° HIGH" at the top left while the light is being dragged.

### 9.4 Resolution limits
- **Pixel budget:** `min(max_storage_buffer_binding_size / 48 B, 1920 × 1080)`. The largest per-pixel buffer is 48 B
  (G-buffer: 3 × vec4). A bigger viewport renders at a reduced internal scale and is upscaled with linear filtering.
- **Product images:** up to 4096 × 4096, in tiles if the budget requires.

### 9.5 Tricks that hide compute limits
| Trick | Hides |
|---|---|
| Settle delay plus a quick preview | path tracing cost during interaction |
| Denoiser plus albedo demodulation | low spp noise |
| Normal maps instead of geometry below `r` | voxel resolution |
| Per-layer 2D distance field | staircase walls at a coarse `r` |
| Brick mips and LOD blending | aliasing and traversal cost far away |
| Depth of field focused on the print | blocky or aliased background and far parts |
| Optical cap and `CORE` bricks | memory and steps inside big solid prints |
| Closed-form column colours for flat prints | the translucency cost where it matters most |
| Vignette plus tone curve | the edges of the environment, and a CG look |
| Seeded per-layer noise | "too perfect" CG walls |

## 10. Performance targets
Reference machines: an Apple M-series (M2 Pro class) and a mid-range discrete GPU (RTX 3060 class). Measure with no
other GPU load.

| Step | Target |
|---|---|
| Parse + interpret, 20 MB G-code | < 1 s (multi-threaded by layer chunks) |
| Voxelise, 25 M occupied voxels | < 2 s (parallel by layer) |
| Upload + first quick frame | < 300 ms after voxelising |
| Quick preview while orbiting, full HD | ≥ 30 fps (60 target) |
| Converged viewport (≈ 64 spp + denoise), full HD | < 3 s |
| Product image 2048², 512 spp | < 30 s |
| GPU memory, the biggest case in §5.4 at Standard | < 1 GB |

## 11. Architecture

### 11.1 Workspace
```
layerlens/
├── Cargo.toml                 workspace; shared lints and dependency versions
├── crates/
│   ├── toolpath/  layerlens-toolpath the print as data: Toolpaths          (no GPU, no UI)
│   ├── gcode/     layerlens-gcode    parse + interpret → Toolpaths          (no GPU, no UI)
│   ├── voxel/     layerlens-voxel    Toolpaths → Volume                     (no GPU, no UI)
│   ├── optics/    layerlens-optics   filaments, TD model, colour maths      (no GPU, no UI)
│   ├── render/    layerlens-render   wgpu path tracer, settings, denoiser  (no UI)
│   └── egui/      layerlens-egui     an egui viewport widget around render  (optional for hosts)
├── apps/
│   └── layerlens-app/  the standalone application and CLI (one binary)
├── scenes/        the app's own scenes: bed, workbench
└── assets/fonts/  Inter, Archivo, Geist Mono (+ OFL licence files)
```

### 11.2 Data flow
```
file ─▶ gcode::read ─▶ Toolpaths ─▶ voxel::build ─▶ Volume ─▶ render::Scene ─▶ Viewport / still image
                         │                                      ▲
                         └── filaments (header) ─▶ optics ──────┘   (+ Setting, Camera, Light)
```

Each stage is a pure function of its inputs, except the GPU stage, and can be cached: changing the camera re-renders
only, changing filaments rebuilds the scene's material table only, and changing the resolution rebuilds the volume.

### 11.3 Threading
- Parsing and voxelising run on worker threads (`rayon`). They report progress through a callback and stop early on a
  cancellation token.
- GPU work is recorded on the caller's thread with the caller's `wgpu::Device` and `wgpu::Queue`. The library never
  creates a window or an event loop.
- All public data types are `Send + Sync`; `Scene` is cheap to clone (`Arc` inside).

## 12. Interfaces

### 12.1 Library: embedding in other Rust projects
Requirements:
- Published as normal crates with semantic versioning, documented (`#![deny(missing_docs)]` on the public surface),
  with examples in `examples/`.
- No global state, no logging setup (it uses the `log` facade), no window or event loop.
- **Bring your own GPU:** every GPU entry point takes `&wgpu::Device` and `&wgpu::Queue`. A helper creates a headless
  device for hosts that don't have one.
- Errors are typed (`thiserror`), never panics on bad input.
- **Cargo features:** `gcode-3mf` (zip, default on), `bgcode` (later), `egui` (the widget crate), `settings-book`
  (embeds EB Garamond and the page texture; default on).

**API sketch:**
```rust
use layerlens::{gcode, voxel, optics, render};

// 1. Read
let paths: gcode::Toolpaths = gcode::read_path("benchy.gcode", &gcode::Options::default(), &progress, &cancel)?;
// or gcode::read_bytes(&bytes, ...) / gcode::read_3mf(&bytes, plate, ...)
let report: &gcode::Report = paths.report();          // warnings, unknown commands, flavour, stats

// 2. Filaments (defaults from the header, overridable)
let mut filaments: Vec<optics::Filament> = paths.header_filaments(&optics::Library::builtin());
filaments[0].td_mm = 1.2;

// 3. Volume
let volume: voxel::Volume = voxel::build(&paths, voxel::Resolution::Standard, &voxel::Budget::for_limits(&device.limits()), &progress, &cancel)?;
// volume.resolution() reports a downgrade, if any.

// 4. Scene + render
let scene = render::Scene::new(&device, &queue, &volume, &filaments, render::Setting::Book(Default::default()));
let mut viewport = render::Viewport::new(&device, [1280, 720]);        // owns the target texture
let camera = render::Camera::hero(&scene);
let light = render::Light::default();
loop {
    let status = viewport.draw(&device, &queue, &scene, &camera, &light, render::Quality::Interactive { moving: false });
    // viewport.texture() → wgpu::Texture (Rgba8Unorm) to show; status.samples, status.done
}

// One-shot still image
let image: render::Image = render::still(&device, &queue, &scene, &camera, &light, [2048, 2048], render::Still { samples: 512, denoise: true })?;
image.save_png("shot.png")?;
```

**Core types:**

| Type | Contents |
|---|---|
| `gcode::Toolpaths` | layers (`z_top`, `height`, segments), tool table, header metadata, bounds, `Report` |
| `gcode::Segment` | `a`, `b`, `width`, `filament`, `feature`, `seam_start` |
| `optics::Filament` | `name`, `color: [u8; 3]`, `td_mm`, `surface` |
| `optics::Library` | a list of filaments; `builtin()`; `closest(color)` |
| `voxel::Resolution` | `Draft`, `Standard`, `Hero`, `Custom(mm)` |
| `voxel::Volume` | bricks, attributes, layer table, mips, stats (`occupied`, `bytes`) |
| `render::Setting` | `Studio(StudioOptions)`, `Book(BookOptions)`, `Bed(BedOptions)`; each with its rest point, DoF and vignette switches |
| `render::Camera` | `yaw`, `pitch`, `zoom`, `pan: [f32; 2]`; `hero(&Scene)` |
| `render::Light` | `azimuth_deg`, `elevation_deg` |
| `render::View` | clipping: `max_layer`, hidden features |
| `render::Viewport` | progressive renderer with the settle logic; `draw()`, `texture()`, `resize()`, `pick(px) → Option<Hit>` (world point, layer, feature: for focus-by-click and tooltips) |
| `render::Image` | RGBA8 pixels plus size; `save_png` |

**The egui widget** (`layerlens-egui`, for hosts built on egui/eframe with the wgpu renderer):
```rust
let mut view = layerlens_egui::SceneView::new(render_state);   // eframe's wgpu RenderState
view.show(ui, &scene, &mut camera, &mut light);                // orbit/pan/zoom/shift-drag light, overlays, settle delay
```

### 12.2 Standalone application
One binary, `layerlens`: the GUI by default, or the CLI when given a subcommand.

- `layerlens [FILE]` opens the GUI, optionally with a G-code, `.gcode.3mf` or `.lens` scene file.
- Files can be dropped on the window; the app registers as an opener for `.gcode`, `.gcode.3mf` and `.lens`.

### 12.3 Command line
```
layerlens render <in.gcode|in.gcode.3mf|in.lens> --out shot.png
    [--size 2048x2048] [--samples 512] [--no-denoise]
    [--setting studio|book|bed] [--camera YAW,PITCH,ZOOM[,PANX,PANY]] [--light AZ,EL]
    [--resolution draft|standard|hero|<mm>] [--max-layer N] [--hide wipe-tower,skirt,support]
    [--filament T0=#RRGGBB:TD[:matte|basic|silk|translucent]] ...
    [--plate N] [--backlit]
layerlens info <file>           # layers, tools, colours, features, bounds, memory estimate (text or --json)
layerlens screenshot <file> --out ui.png [--size WxH] [--page view|filaments]   # GUI design review
```
- Exit codes: 0 success, 1 bad input, 2 GPU unavailable, 3 out of budget at Draft.
- Progress goes to stderr; `--json` puts machine-readable output on stdout.

### 12.4 Scene file `.lens`
A self-contained scene: a readable header line `LAYERLENS SCENE 1`, then TOML, then a NUL byte, then the G-code file's
bytes (or `.gcode.3mf` bytes) as is. The TOML holds:

| Section | Fields |
|---|---|
| `source` | file name, plate |
| `filament` | per tool: name, colour, TD, surface |
| `resolution` | the voxel resolution |
| `view` | max layer, hidden features |
| `setting` | the setting and its options |
| `camera` | yaw, pitch, zoom, pan |
| `light` | azimuth, elevation |
| `output` | image size and samples |

Unknown keys are ignored. Out-of-range values are clamped, never rejected.

## 13. The application (GUI)

### 13.1 Window
- Default size 1440 × 900; minimum 1100 × 640. Dark appearance only.
- **The header is the title bar.**
  - Linux and Windows: no system decorations. Dragging the header's empty space moves the window, double-click
    maximises. Minimise, maximise and close are drawn at the right (each 46 px wide; close turns red `#C42B1C` on
    hover), and a 5 px resize band runs along the window edges (none when maximised or fullscreen).
  - macOS: the native frame with a transparent title bar and the traffic lights inside the header; the header's
    content starts 84 px from the left.

### 13.2 Layout
```
┌──────────────────────────────────────────────────────────────────────────────────────────────┐
│ LayerLens │ [VIEW|FILAMENTS] │ BENCHY.GCODE  ORCA · 4 TOOLS · 312 LAYERS       [OPEN] [SAVE IMAGE] │ header 56
├────────────────────┬─────────────────────────────────────────────────────────────────────────┤
│ 01 / FILE          │ 07 / RENDER                                [STUDIO|BOOK|BED]  [VIEW|LAYERS]│
│ 02 / FILAMENTS     │ ┌─────────────────────────────────────────────────────────────────────┐ │
│ 03 / RESOLUTION    │ │                                                                     │ │
│ 04 / VISIBILITY    │ │                  path-traced viewport                               │ │
│ 05 / LIGHT & LENS  │ │                                                                     │ │
│ 06 / OUTPUT        │ │ RENDERING 96/256                                                    │ │
│  (scrolls)         │ └─────────────────────────────────────────────────────────────────────┘ │
│  340 px            │ DRAG ORBITS · SHIFT-DRAG MOVES THE LIGHT · RIGHT-DRAG PANS · SCROLL ZOOMS │
├────────────────────┴─────────────────────────────────────────────────────────────────────────┤
│ READY · 312 LAYERS · 1.9 M SEGMENTS · 1.9 M VOXELS · 8 MB · STANDARD 0.20 MM · 256 SPP        │ footer 32
└──────────────────────────────────────────────────────────────────────────────────────────────┘
```
- **Left column** (340 px, scrolls): the numbered control sections.
- **Main area:** the viewport, with 20 px margins round it. The eyebrow row above it holds the setting cells and the
  VIEW/LAYERS toggle (LAYERS shows the layer slider along the right edge of the viewport). A one-line hint sits below
  it.
- **Header** (56 px): the wordmark (22 px), a hairline rule, page cells, a rule, the file name (ink) followed by
  metadata (faint), then the buttons on the right: **Open** (secondary) and **Save image** (primary).
- **Footer** (32 px): the status on the left (Ready in green, work in the accent, errors in red), then mono stats
  separated by "·".
- **Empty state** (no file): the viewport area shows a centred display heading "Drop a G-code file" (26 px), a muted
  line "or open one · .gcode · .gcode.3mf · .lens", and the Open button.
- **Errors:** shown in the footer in red, with the full text in a tooltip; nothing modal.

### 13.3 Control sections
Each section is "NN / NAME" with an **Advanced +/−** switch at the right. Its simple controls are always visible; the
fine-tuning folds away. A small accent dot next to "Advanced +" marks a closed section whose hidden settings differ
from their defaults.

| # | Section | Simple | Advanced |
|---|---|---|---|
| 01 | **File** | file name, slicer flavour, plate cells (`.gcode.3mf` with several plates), warnings count (click: list) | parse report (unknown commands, estimated widths), filament diameter override |
| 02 | **Filaments** | one row per tool: swatch (34 × 34), name, "TD 1.20 MM · #RRGGBB" (faint; "ESTIMATED" in warn colour when estimated), surface cells MATTE/BASIC/SILK; click the row to pick from the library (an unfolding list) | TD slider (0.1–10 mm), colour hex input, "Save to library" |
| 03 | **Resolution** | cells DRAFT/STANDARD/HERO, a readout "0.20 MM · 1.9 M VOXELS · 8 MB" | custom slider (0.05–1.0 mm), memory budget readout, "auto-downgraded" warning |
| 04 | **Visibility** | layer range readout and slider (also on the viewport's LAYERS tab), toggles: wipe tower, skirt/brim, supports | colour by: FILAMENT/FEATURE/LAYER TIME (the last two in the quick preview only), cut-face highlight |
| 05 | **Light & lens** | light readouts "AZIMUTH 135°", "ELEVATION 40°" (Shift-drag in the view to change them) | depth of field on/off, aperture slider (0–15 mm), focus by clicking in the view, vignette on/off and strength, bed plate (SMOOTH/TEXTURED/ENGINEERING), backlit on/off |
| 06 | **Output** | size cells 1080/2048/4096 (square) or VIEW (the viewport's aspect), "Save image" | samples (64–2048), denoise on/off, PNG metadata on/off |

### 13.4 Viewport interaction
| Input | Action |
|---|---|
| Drag | orbit (yaw −0.008 rad/px horizontally, pitch +0.008 rad/px vertically) |
| Shift-drag | move the light (azimuth −0.5°/px, elevation −0.3°/px), shown in the overlay |
| Right- or middle-drag | pan |
| Scroll or pinch | zoom (`zoom · exp(Δ/300)`) |
| Double-click | reset to the hero camera |
| Alt-click | focus depth of field on the clicked point |
| Cursors | grab, grabbing while dragging, crosshair while moving the light |

### 13.5 Filaments page
Header cells VIEW | FILAMENTS switch the left column and the main area to the **filament library**: a list (swatch,
name, TD) on the left, and an editor on the right with name, colour (hex plus picker), TD slider, surface cells, a
source note, and a **layer wedge** preview. The wedge shows 1–12 layers of the filament over black and over white,
computed with the optics model.

The library is stored as `filaments.toml` in the user's config folder (`directories` crate, qualifier
`de`/`layerlens`/`LayerLens`). It is never overwritten on start; built-in presets missing from it are appended.

### 13.6 Keyboard
⌘/Ctrl+O open, ⌘/Ctrl+S save scene (`.lens`), ⌘/Ctrl+⇧+S save as, ⌘/Ctrl+E save image, `1`/`2`/`3` setting, `[` `]`
previous and next layer (LAYERS tab), Home for the hero camera.

## 14. Design language

A dark, technical, editorial look: **hard edges, hairline rules, upper-case mono labels, a single violet accent**. No
rounded corners anywhere, no drop shadows except on popups, no gradients in the chrome, and no third-party logos or
icon fonts: all icons are drawn with lines.

### 14.1 Colour tokens
Widgets read tokens; nothing hard-codes a colour.

| Token | Value | Use |
|---|---|---|
| `bg` | `#121316` | page, panels, cards |
| `sunken` | `#060607` | wells, inputs, hovered rows, the viewport's letterbox |
| `ink` | `#F2F1EE` | body text |
| `ink_strong` | `#FFFFFF` | headings, hovered text |
| `muted` | `#F2F1EE` at 60% | secondary text, labels |
| `faint` | `#F2F1EE` at 38% | tertiary text, indices, hints |
| `line` | `#F2F1EE` at 15% | hairlines (1 px) |
| `line_strong` | `#F2F1EE` at 40% | outlined buttons, slider track |
| `accent` | `#8B5CF6` | surfaces: slider fill, selection, focus, the "tuned" dot |
| `accent_ink` | `#A78BFA` | accent text and icons (6.8:1 on `bg`) |
| `invert_bg` / `invert_fg` | `#FFFFFF` / `#0B0B0C` | primary buttons, selected cells |
| `good` | `#3FD6B8` | ready, success |
| `warn` | `#FFC14D` | warnings, estimated values |
| `bad` | `#FF6259` | errors |

Popup shadow: offset (0, 8), blur 24, black at 55%. Text selection: `accent` with a white stroke. All coloured text
must meet WCAG AA (4.5:1) on `bg`, enforced by a unit test.

### 14.2 Type
Four bundled variable fonts (SIL OFL), with their licence files shipped and credited in a `NOTICE` file:

| Role | Face | Size | Details |
|---|---|---|---|
| Display: headings, wordmark | Archivo, weight 620, width 118% | 22–26 px | letter spacing −0.02 em (wordmark −0.03 em) |
| Body | Inter 400 (optical size 14) | 14 px | — |
| Medium / semibold | Inter 500 / 600 | 13.5 px (buttons' fallback) | — |
| **HUD labels** | Geist Mono 500 | 11 px | **UPPER CASE**, letter spacing 0.15 em |
| **Button and tag labels** | Geist Mono 700 | 11 px | **UPPER CASE**, letter spacing 0.12 em |
| Monospace values | Geist Mono 400 | 13 px | — |
| Book pages (render only) | EB Garamond | 10.5 / 13.5 pt | §8.2 |

Text drawn upper case is announced to screen readers as written. Fonts are rendered without subpixel binning (they
carry no hinting).

### 14.3 Metrics
| Token | Value |
|---|---|
| Control height (buttons, cells, inputs, sliders) | 34 px |
| Header / footer | 56 / 32 px |
| Left column | 340 px |
| Item spacing | 8 × 6 px; inside sections 8 px vertical |
| Section rhythm | 18 px above the eyebrow, 12 px eyebrow to content, 18 px to the closing hairline |
| Panel margins | 20 px |
| Button padding | 16 px each side (label width + 32), at least the requested width |
| Corner radius | 0 everywhere |

### 14.4 Components
- **Wordmark:** "Layer" in `ink_strong` and "Lens" in `accent_ink`, set in the display face. No logo mark.
- **Eyebrow:** "01 / FILE": the index and slash in `faint`, the name in `muted`, both in HUD type.
- **Rule:** a 1 px vertical hairline the height of the header, dividing header groups.
- **Buttons** (34 px tall, square):
  - **Primary:** an `invert_bg` block with an `invert_fg` label; fill at 80% on hover.
  - **Secondary:** `bg` with a 1 px `line_strong` outline and an `ink` label; it inverts on hover.
  - Disabled: everything at 50%. A pointing-hand cursor while enabled.
- **Cells** (segmented choice): options side by side in one hairline box with hairline dividers. Each option has
  12 px padding and a left-aligned HUD label. Selected: `invert_bg` with an `invert_fg` label. Hovered: `sunken`
  with `ink_strong`. Otherwise transparent with `muted`.
- **Slider:**
  - A 2 px `line_strong` track inset 6 px, filled in `accent` up to the handle.
  - The handle is a 10 × 18 px rectangle, `invert_bg`, or `ink_strong` when hot.
  - A faint 12 px tick marks the default; double-click resets to it. Arrow keys step.
- **Param row:** the HUD label in `muted` on the left and the value with its unit on the right (in `accent_ink` when it
  differs from the default, otherwise `ink`), with the slider across the full width below.
- **Readout:** the label in `faint` on the left and the value on the right on one line ("SWAP 2 · 0.56 MM").
- **Advanced switch:** a HUD label "ADVANCED +" or "ADVANCED −", `faint`, or `ink_strong` when hovered or open. It is
  preceded by a 3 px `accent` dot when closed and tuned.
- **Icon button:** a 34 × 34 square outlined in `line_strong`, inverting on hover. Line icons with a 1.25 px stroke,
  drawn in code (rotate, flip, fit, eye, layers).
- **Swatch:** a filled square in the filament's colour with a hairline outline.
- **Viewport frame:** no border. The image sits on `sunken`, with overlays in HUD type in grey 200 and 12 px from the
  corners.
- **Hint line:** HUD type in `faint` under a view, with phrases joined by " · ". It never wraps: it is truncated with
  "…" in narrow windows.
- **Tooltips and popups:** square, `bg` with a 1 px `line_strong` border, the popup shadow, and 4 px margins.
- **No combo boxes:** choices are cells (≤ 4 options) or an unfolding list inside the section (more options).

### 14.5 Voice
- Labels are short nouns in upper-case HUD type ("RESOLUTION", "SAVE IMAGE").
- Messages are plain sentences in sentence case that say what happened and what to do ("Couldn't open benchy.gcode:
  no extrusion moves found.").
- Numbers carry units ("0.20 MM", "8 MB"). Use "·" as the separator.

## 15. Engineering standards
- Rust 2024 edition, stable toolchain (MSRV pinned in the workspace). `unsafe_code = "forbid"` in every crate.
- `rustfmt` with `max_width = 150` and `use_small_heuristics = "Max"`.
- Clippy: deny `cognitive_complexity` (threshold 30), `too_many_arguments` and `wildcard_imports`; warn on `dbg_macro`
  and `todo`. CI runs clippy with `-D warnings` on all targets.
- Dependencies: `egui` + `eframe` (wgpu renderer only, no glow), `wgpu`, `bytemuck`, `rayon`, `zip`, `toml` + `serde`,
  `image` (PNG only), `ab_glyph` (page typesetting), `rfd` (file dialogs), `directories`, `log` + `env_logger`,
  `thiserror`, `pollster` (headless device creation).
- Shader constants that also exist on the CPU side are generated from the Rust constants at build or load time, so
  they can never drift.
- **A CPU reference implementation** of the optics model and of a single-ray trace (no GPU) is kept for tests only. It
  is not a runtime fallback. Without a usable GPU the app shows the quick preview where possible, and a clear message.
- **User data is sacred:** the filament library and scene files are never overwritten without an explicit save.
- Licence: MIT OR Apache-2.0. Font licences (OFL) are shipped and credited in `NOTICE`.

## 16. Acceptance criteria

| # | Test | Pass |
|---|---|---|
| A1 | Parser fixtures: a 20 mm cube from Bambu Studio, Orca, PrusaSlicer and Cura; arcs on and off; `M600`; 4-colour AMS | layer count, bounds and tool changes exact; extruded volume within 2% of the slicer's reported `filament used [mm3]` |
| A2 | Voxel volume vs. extruded volume (Standard) | within 5% |
| A3 | Flat 4-colour print, front-lit, top view | each plateau's rendered colour within ΔE 2 of the closed-form fold in §7.2 |
| A4 | Cylinder Ø20 at Draft (`r = n`) | no visible staircase at the default framing; silhouette deviation < r/4 |
| A5 | Benchy at Standard, default camera | layer lines visible on the hull, top lines on the deck, seam line visible; side-by-side review against a photo |
| A6 | Memory guard on a 128 MB-binding device | drops to a coarser preset with a message; no device-lost error |
| A7 | Determinism | same seed → identical image; snapshot tests at 16 spp with a ΔE tolerance (mean < 1, 95th percentile < 3) |
| A8 | Denoiser | at 1 spp the denoised image is closer (lower mean ΔE) to a 1024 spp reference than the raw one, and never adds bias at 256 spp (ΔE < 0.5 to raw) |
| A9 | Performance | §10 targets on the reference machines, as CI benchmarks |
| A10 | Library | the examples compile and run headless in CI; public items documented; no panics in fuzzed G-code (`cargo fuzz`, 1 h) |
| A11 | GUI | a screenshot review (`layerlens screenshot`) of the empty state, view page, filaments page and every advanced section open; no text overflows at 1100 × 640; colour contrast test green |

## 17. Milestones

| # | Deliverable | Contents | Effort |
|---|---|---|---|
| S1 | `gcode` | parser, interpreter, flavours, arcs, `.gcode.3mf`, report, fixtures, fuzzing (A1) | 1.5 weeks |
| S2 | `optics` + `voxel` | the filament model and library; stadium rasteriser, attributes, flags, bricks, mips, budget and presets (A2) | 2 weeks |
| S3 | `render` core | wgpu pipeline, camera, the studio setting, the brick DDA, shading, accumulation, denoiser, develop, still images, headless example (A7, A8) | 2.5 weeks |
| S4 | Surface detail | wall normal maps, the per-layer 2D distance field, top ridges, seams, bottom plate, LOD (A4, A5) | 2 weeks |
| S5 | Translucency | closed-form column colours, voxel transport with the optical cap, `CORE` bricks, backlit (A3) | 1.5 weeks |
| S6 | Settings | book on a pillow (pages, typesetting, paper, knit, oak), print bed, DoF, vignette, hero cameras | 1.5 weeks |
| S7 | Application | window and chrome, design system, layout, sections, filaments page, viewport widget, scene files, CLI (A11) | 3 weeks |
| S8 | Polish | performance (A9), memory guard (A6), docs and examples (A10), packaging (macOS app bundle, Windows installer, Linux AppImage) | 2 weeks |

About 16 weeks in total. S1–S3 give a working library that renders any G-code in the studio. S4–S6 make it look
printed and photographed. S7 makes it a product.

## 18. Risks and open questions
- **Thin features below `r`** (0.2 mm walls at Draft) vanish or alias. Mitigation: coverage-based occupancy plus the
  2D distance field; warn when `r > min(width)`.
- **Overlaps** (infill overlapping perimeters by 10–25%): "last writer wins" can shift the colour borders of
  multi-material walls slightly. This is acceptable for v1.
- **Vase mode and non-planar Z:** the layer bucketing approximates. A later "segment mode" (capsule primitives in a
  BVH, no voxels) could serve those files.
- **Device limits differ widely** (integrated GPUs, browsers). The budget logic must be conservative and tested on a
  128 MB-binding device.
- **Open:**
  - Bambu-first (`.gcode.3mf`, AMS colours), or all slicers equally from the start?
  - Should the setting follow the print automatically (book for flat prints under 5 mm tall, bed otherwise)?
  - Is a web build (wasm + WebGPU) a goal? That would keep `render` free of native-only dependencies and require a
    browser-sized memory budget.
  - Final product name.
