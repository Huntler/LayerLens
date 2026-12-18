# Decisions and deviations from SPEC.md (draft 2)

## Open questions (§18), decided
- **Slicers:** all slicers are parsed (Prusa/Orca/SuperSlicer `;TYPE:`, Bambu `; FEATURE:` / `; CHANGE_LAYER`, Cura
  `;LAYER:`), tested on Bambu Studio first because the demo files are Bambu `.gcode.3mf`.
- **Automatic setting:** yes. Prints under 5 mm tall open in the book, everything else on the bed; the user can switch.
  The bed plate defaults to the header's `curr_bed_type`.
- **Web build:** not a goal for v1 (native wgpu only).
- **Name:** "LayerLens" kept.

## Bambu specifics the spec doesn't list
- Layers come from `; CHANGE_LAYER`, `; Z_HEIGHT:`, `; LAYER_HEIGHT:`; widths from `; LINE_WIDTH:`.
- Nothing before the first layer marker deposits (start G-code purges), nor anything tagged `FEATURE: Custom`.
- `T1000`/`T255` are sentinels, not tools. AMS flushes are E-only moves and never deposit.
- Bambu's header "total filament volume [cm^3]" is really mm³.

## Deviations and simplifications
- **Translucency:** the "general path" scattering through the volume is implemented as a deterministic march along
  the inward normal on primary hits (the front-lit fold of whatever lies below, with the optical cap). It equals the
  closed-form fold on flat prints, so no separate per-column table is stored. Light does not exit through other walls.
- **Indirect light:** one cosine sky sample per vertex with occlusion out to 30 mm; a blocked sample continues the
  path from the occluder (up to 3 vertices, Russian roulette). Bounce rays use voxel boxes beyond 1.5 r.
- **Sub-voxel walls:** empty voxels next to the surface are stored too (flag `SHELL`, the spare flag bit) so the
  interpolated edge distance has values on both sides of the surface.
- **Records:** 16 mask words plus 16 per-word prefix offsets (one popcount per lookup) instead of one offset.
- **Coverage:** 4 × 4 sub-samples (the spec says at least 2 × 2); an exact half is decided by the centre sample.
- **Brick mips** store the dominant and second filament with shares and coverage; colour comes from the material table.
- **Not implemented:** silk anisotropic sheen (silk is just lower roughness), bridge droop, rounded top edges, `.bgcode`.
- **Colour by FEATURE / LAYER TIME** applies to the progressive render too, not only the quick preview.
- **Camera:** near the top (|pitch| > 1.4) the up hint is the far horizontal direction (continuous orbit), not a
  fixed +Y. The studio and bed hero cameras (not specified) are yaw 0.55/0.5, pitch 0.42/0.5, zoom 1.3/1.2. Book
  framing fits at least a 120 × 40 mm box.
- **Stills** end at about 74% raw / 26% denoised (`max_spp = 1.5 × samples` in the develop blend); the viewport
  follows the spec blend.
- **Denoiser** re-filters at most ~15 times per second (and on early and final frames); develop reuses the last result.
- **Fonts:** static instances generated from the bundled variable fonts (see NOTICE).
- **Budget:** `voxel::Budget::for_limits(max_buffer_size, max_storage_buffer_binding_size)` takes numbers, so
  `layerlens-voxel` has no wgpu dependency; `render::budget(&device)` wraps it.
- `Viewport::pick(&scene, px)` takes the scene (CPU ray against the volume).
- **Defaults:** the wipe tower and skirt/brim are hidden by default (GUI and CLI); supports are shown.
- **File associations** (§12.2: opener for `.gcode`, `.gcode.3mf`, `.lens`) need an app bundle or installer, so they
  are part of the missing S8 packaging. Drag and drop and `layerlens FILE` work.
- **Backlit mode** transmits along the view ray through the first solid run only. It has been run on the hollow cube
  (where it saturates to white) but not checked on a real lithophane.
- **Lens models** (added on request): None / 23 / 27 / 35 mm. A model sets a full-frame-equivalent focal length
  (image diagonal = 43.27 mm sensor diagonal). Zoom then dollies the camera, so framing stays comparable while
  perspective follows the lens. Barrel distortion uses a one-term Brown model (k1 = −0.10 / −0.07 / −0.035 on the
  radius normalised to the half diagonal). The lens choice is a dropdown, as asked. This departs from §14.4
  ("no combo boxes; ≤ 4 options are cells") and is styled with hard edges and HUD type.
- **Depth of field and focus** are simple controls (no longer under Advanced): on/off, STRENGTH (aperture radius
  0–15 mm), focus AUTO / PICKED with a "PICK IN VIEW" button (next click in the view), and FOCUS SHIFT, which moves
  the focal plane along the view (± the print's largest extent). CLI: `--lens`, `--aperture`, `--focus-shift`,
  `--no-dof`. `.lens` files: `[setting] lens`, `focus_shift`.
- **Air pockets in the translucency march** (sparse infill behind a wall or top skin) return 93% of the surrounding
  plastic's colour (`AIR_POCKET` in `volume.wgsl`), not a dark cavity. A darker value painted the infill pattern
  onto the outer walls and tops of white prints; real enclosed pockets are lit by light scattered through the plastic.
- **Translucency diffusion:** each sample's inward march starts at a random point within 0.6 mm in the surface plane,
  with a random step phase (`DIFFUSE_RADIUS` in `volume.wgsl`). This models sideways light diffusion: filament under
  a thin colour shell shows as a soft glow instead of voxel-shaped patches. Path lengths are unchanged (A3 improved).
- **Pinhole closing:** after rasterising a layer, an empty voxel whose 4 direct neighbours (and at least 6 of 8) are
  occupied is filled. These are the centres of tiny perimeter loops at contour summits that squished plastic closes
  in a real print; left open they render as black specks.
- **Scenes are data** (added on request): each scene is a folder in `scenes/` (`scene.toml` + `scene.wgsl` +
  textures). The three built-ins were migrated from hard-coded Rust/WGSL and render pixel-identically to before.
  `render::Setting` is now a scene definition plus options; the `SettingKind` enum is gone; `.lens` files keep
  `kind = "<scene id>"`. Built-ins are embedded by `crates/render/build.rs`. Further folders load at runtime
  (`./scenes`, the config folder, `LAYERLENS_SCENES`, `--scenes`) and hot-reload. Shader errors are captured
  (wgpu error scope), never a panic. `layerlens scenes` validates. See `scenes/README.md`.
- **Workbench scene** (added on request, modelled after photos of the user's desk): cutting mat, an iFixit-style
  bit kit and its lid (open side up), all procedural (SDFs sphere-traced inside bounding boxes) plus one PNG (the mat's digits, made once with
  ab_glyph from Inter SemiBold). It needed metals, so `Surf` gained a `metal` field: F0 = albedo, and the indirect
  bounce samples a GGX lobe with probability `metal` (reach 120 mm instead of 30). Every other path consumes the
  same random numbers as before, so existing scenes render as before (four reference renders: identical except
  a handful of pixels in one, max ΔE 0.37, likely because the BRDF compiles slightly differently with the new branch). Dielectric scene surfaces still reflect only
  the key light, not the environment.
- **Scene sky stays parametric** (`[light]` numbers, not WGSL): exposure normalisation needs its closed-form cosine
  integral; the A3 colour check depends on it.
- **The area light (R2) is placed by the user's azimuth and elevation at the scene's `distance`**, not at a fixed
  `position` as IMPROVEMENT.md suggests, so Shift-drag still moves the light.
  - Radiance is normalised by numerically integrating the rectangle (16 × 16) at the print's centre. A surface
    there facing the light gets `key`, as with the distant light, and the flat-top exposure normalisation uses the
    integrated irradiance there.
  - Shadow rays still reach only 160 mm. Scene walls farther away don't block a light that, in the real room,
    stands in front of them.
- **Non-metal reflections (R1)** pick the GGX lobe with probability 0.1 + 0.5·F(n·v) rather than F alone. This
  keeps the reflections from being too noisy at normal incidence, where F is only 4 %. The lobe is weighted by
  F·G/ps, and its cavity term is halved like the key light's. The key light stays next-event only: `sky()` holds no
  softbox, so a reflection ray never counts the key twice. The option defaults to on, and `.lens` files written
  before R1 get it too.
- **Workbench clutter (R7):** cable trunking instead of a skirting board. The desk stands against the wall, so a
  real skirting board would sit at floor level, hidden below the desk top. White trunking along the wall at desk
  height gives the same horizontal line and suits a workbench. The mat's warp and lifted edges (R8) change only
  the shading normal: raising the geometry would lift the mat away from the print, which rests on z = 0.
- **Print imperfections (R5) are mostly shading, not voxels.** The 32-bit voxel attribute has no free bits
  (filament, feature, flags, direction, line offset and edge distance use all 32), so nothing new is stored per
  voxel.
  - Support scars and overhang bloom are found while shading, from data the volume already has. Scars come from a
    support voxel one or two layers below a `BOTTOM` voxel, or above a `TOP` one. The lookup uses `voxel_raw()`,
    which ignores hidden features, because scars matter most when the user hides the supports. Bloom is a
    `BOTTOM` voxel above the first layer.
  - Z-banding is applied in the shader rather than the voxeliser, as an XY shift of each layer's wall surface
    (`e(p − o) ≈ e(p) − ∇e·o` on the stored edge distance) plus the matching tilt of the wall normal. Changing the
    strength then needs no new volume.
  - Strings are the one part the voxeliser computes: the parser now keeps travels longer than 1 mm
    (`Layer::travels`, outside the bounds), and `voxel::find_wires` keeps those that cross at least 1 mm of open
    air: no plastic straight above or below the gap's middle, which rules out sparse infill. Travels must be under
    20 mm. They are drawn as analytic capsules (a sagging wire of four pieces, radius 0.015–0.04 mm), not voxels:
    at r = 0.2 mm a voxel string would be at least five times too thick. The wires ride in the material buffer
    after the 32 filament entries, so no binding changes. Up to 256 are kept, sorted likeliest first, and each
    shows when its hash is below 0.35 × strength × weight. Travels with a retraction get weight 0.12 (oozing);
    those without get 1. Strings are tested on camera rays only, not on shadow or bounce rays.
  - Dust, fingerprints and layer colour are keyed to world position or the layer, never to the sample, so the
    denoiser sees stable texture.
  - A3 runs with imperfections at 0. A8 runs with them on, the default, and passes.
- **Look framing (P6) moves the camera, not the pixels.**
  - Roll rotates the camera's right and up vectors about the view axis.
  - Composition turns the camera from the same eye point until the orbit target projects onto the chosen
    rule-of-thirds pixel.
  - The aspect sets the traced size, keeping the long side.
  - No image is rotated or cropped afterwards, so perspective and depth of field stay a real camera's.
  - The look's strength scales roll, composition and every amount. Aspect and JPEG are on or off for any strength
    above 0, so the "strength → 0 equals Clean" test leaves those two out.
  - JPEG (P5) is an encode-and-decode round trip inside develop: the artefacts are baked into the saved PNG.
    Writing `.jpg` files directly isn't supported.
- **Looks (post-processing profiles) develop on the CPU, not in the GPU develop pass** (IMPROVEMENT.md says
  "develop pass"). Stills are traced in 1024² tiles with only a 32 px apron, so a glare blur or noise smoothing run
  per tile would show seams at the tile borders. Instead, `develop` also writes the linear colour (after the
  vignette, before the shoulder) into the free filter buffer (flag `F_LINEAR_OUT`, stills only). The tiles are
  assembled into one linear image and developed by `look::develop` on the whole frame. A look that changes nothing
  (Clean, or strength 0) skips this and saves the GPU output bit for bit, so A3, A7 and A8 are unaffected. The CPU
  curve at strength → 0 matches the GPU to within 1 level (GPU test `looks_develop_linear_stills`). Noise comes
  from a hash of (seed, pixel), so it doesn't depend on thread order. Looks apply to saved stills only; the live
  viewport stays Clean.
- **The crates are an engine, LayerLens is an app on top of it.** The facade crate `layerlens` is gone: `.lens` files and
  file loading moved into the app, `HeaderFilaments` into `layerlens-gcode`. Scenes, looks and the font the renderer
  embeds live in `crates/render`, so the crate has every file it needs. The bed and workbench scenes belong to the app,
  which adds them with `Catalog::add`; without them, tall prints fall back to the studio.
