# Photo realism: improvements

Renders still read as CG rather than as photos. The main causes, seen on a fox render in the workbench scene:

- The lighting is too even.
- The image is too clean: no noise, sharp everywhere, true black.
- Shiny non-metal surfaces (the mat, the plastic) don't reflect their surroundings.
- The prints and the framing are too perfect.

This file lists the fixes:

- **R** items change rendering (the path tracer and the scenes).
- **P** items change post-processing (the develop pass that turns the render into the final image).

Effort: S = hours, M = a day or two, L = more.

## Rendering

### R1: Environment reflections for non-metals (M) ✅ done

Today, non-metal scene surfaces (`Surf.metal = 0`) and the print reflect only the key light's highlight, not their surroundings.

- **Change:** in `path()` (`trace.wgsl`), also choose a GGX reflection lobe for non-metals. Weight it by Fresnel (F0 = 0.04), using the same lobe sampling that metals already use.
- **Result:**
  - the black mat gets a grey sheen at shallow angles;
  - the print reflects in the mat;
  - glints appear on the PLA;
  - the edge highlights on the plastic tray become right.
- **Compatibility:** this changes how existing scenes look. Gate it with a renderer option, on by default for new renders. Re-measure the A3 colour check, because sheen shifts the measured colour.

### R2: A real area light with distance falloff (M) ✅ done

The key light is a softbox infinitely far away, so every point gets the same light.

- **Change:** model it as a rectangle or disc at a real position and size, such as a window 1.5 m away or a softbox 60 cm away. Light then falls off with distance, and the angle it arrives at changes across the scene.
- **Result:** a brightness gradient across the mat and the wall, and shadows that sharpen near contact and soften further away.
- **Scene side:** a scene sets this in `scene.toml` under `[light]`: `position`, `size`, `kind = "window" | "softbox"`. It replaces `angular_radius`.

### R3: HDR environment map (L)

Replace the three-colour parametric sky with an equirectangular HDR image. Two sources:

- a 360° phone capture of the real room;
- a free HDRI.

This gives correct reflections (with R1) and ambient light of the right colour.

The skybox is a **dedicated asset in the scene folder**: for example `scenes/workbench/sky.exr` (or `.hdr`), declared in `scene.toml`:

```toml
[sky]
file = "sky.exr"     # equirectangular, linear HDR
rotation = 0.0       # radians about z, to line the room's window up with the key light
intensity = 1.0
```

- **Per-scene loading:** it loads, hot-reloads and validates like the scene's other files (`layerlens scenes` reports a missing or unreadable sky).
- **Embedding:** built-in scenes embed it through `build.rs`.
- **Fallback:** a scene without `[sky]` keeps the parametric `[light]` sky.
- **Separate from textures:** it doesn't take one of the four texture slots, because it needs its own pre-integration and its own sampling. Exposure normalisation currently uses a closed-form integral of the sky (DECISIONS.md), so it needs a GPU pre-pass that integrates the map. Add importance sampling so bright windows don't produce fireflies.

### R4: Longer indirect light (S)

Today indirect rays look only 30 mm far and stop after 3 bounces.

- **Change:** raise the reach to about 300 mm and allow 4–5 bounces for still images, with the cheap path kept for the live preview.
- **Result:** orange colour bleeding onto the mat and the white parts, and fuller shadows.
- **Cost:** slower stills; measure the time against A9.

### R5: Print imperfections (M) ✅ done

Prints currently come out like CAD models. Add, each with a strength setting and deterministic per voxel:

- **In the voxeliser:**
  - slight Z-banding (a layer offset varying 0.02–0.05 mm with height);
  - thin strings between islands when there is travel without retraction;
  - support scars: rougher, lighter spots where supports touched the model.
- **In shading:**
  - tiny colour shifts between layers;
  - dust on surfaces that face up;
  - fingerprints (patches of different roughness) on large, smooth faces;
  - a whitish bloom on stressed overhangs.

### R6: A physical camera (S)

- **Depth of field:** compute it from sensor size, focal length and f-number instead of a free aperture in mm. Ship presets:
  - phone main camera: 1/1.3″ sensor, 24 mm equivalent, f/1.8, so almost everything is in focus;
  - DSLR: full frame, 50 mm, f/2.8, with a shallow focus range.
- **Aperture shape:** out-of-focus highlights take the shape of the aperture: round for a phone, a 7-blade polygon for a DSLR.
- **Corner softness:** make the image slightly softer towards the corners by scaling the lens's spot size with distance from the centre.

### R7: Scene clutter and wall detail (S, per scene) ✅ done

Large, empty, evenly lit surfaces look synthetic. In the workbench:

- a skirting board, a wall socket and a slight gradient across the wall;
- a cable running across the back of the mat;
- a blurred object in the foreground at a frame edge;
- a little crumpled paper or a pen.

Write this up as a guideline in `scenes/README.md`.

### R8: Mat and desk wear in more places (S) ✅ done

Add the following to the workbench:

- the mat slightly warped (a few tenths of a millimetre), so reflections wobble;
- edges a little lifted;
- fingerprints and smudges on its sheen (once R1 is in);
- dust on the desk.

## Post-processing

All of these run in the develop pass on the linear image, before or around the tone curve. Each needs a strength parameter, and the pass must stay deterministic for a given seed, as A7 requires.

### P1: Sensor noise (S) ✅ done

- **Model:** shot noise grows with signal (a Poisson-like spread), read noise is fixed, and colour noise is strongest in the shadows. Express both through an ISO setting.
- **Phone smoothing:** then optionally smooth it the way a phone does: an edge-aware blur that leaves some fine texture. Without this step it looks like film grain instead.
- **Seed:** the noise uses the render seed, so stills are reproducible.

### P2: Glare, halation and veiling flare (S) ✅ done

- **Glow around highlights:** a faint wide glow around bright points (a sum of a few Gaussian blurs at about 1–3% energy).
- **Halation:** a reddish edge on high-contrast borders, for the film profile.
- **Veiling flare:** lifts the blacks by about 0.5–1.5%, so the black mat photographs as very dark grey, as in the real photos.

### P3: Camera tone and colour handling (S) ✅ done

- **Tone curve:** a camera-like curve with a slightly lifted toe and a soft highlight shoulder, replacing the current curve for the profiles.
- **White balance:** shifted from neutral (±300 K, small green/magenta tint) to match the light.
- **Saturation:** high-saturation colours compressed (strong orange and blue), as camera colour processing does. Hue stays the same, so filament colours remain recognisable. Check this against A3: the profiles may change the look, but the "Clean" profile must keep matching it.

### P4: Lens defects (S) ✅ done

- **Colour fringing (lateral chromatic aberration):** red and blue scaled slightly differently from the centre, growing towards the corners.
- **Optical vignetting:** a cos⁴ falloff on top of the existing artistic vignette.
- **Corner softness:** a slight blur towards the corners, if R6 isn't done.
- **Distortion:** keep the existing barrel distortion (`lens.model`).

### P5: Phone-style processing (S) ✅ done

- **Sharpening:** a little too much, so edges get faint halos.
- **Local tone mapping:** lifted shadows and held highlights, which gives the "HDR" phone look.
- **JPEG compression:** optional, quality 85–92, for saved files only.

### P6: Framing imperfections (S) ✅ done

- **Roll:** camera tilted 0.5–2°, set as a camera parameter rather than by rotating the image afterwards.
- **Composition:** off-centre, on rule-of-thirds points, instead of the print exactly in the middle.
- **Aspect:** 4:3 (phone) and 3:2 (DSLR) presets.
- **Shake (optional):** a tiny blur trail from a hand-held camera.

### P7: Exposure realism (S)

- Expose slightly differently from ideal, by a profile-dependent ±0.3 EV.
- Let small speculars clip to white instead of preserving every highlight.

## Selectable post-processing profiles

Post-processing comes as **named profiles**, chosen in the UI (a dropdown next to SAVE IMAGE), on the CLI (`--look phone`) and stored in `.lens` files. Each profile is a coherent set of P1–P7 parameters, **tuned against real reference photos** of the same kind of camera, so each one is convincing on its own rather than a random mix of effects. One "Strength" slider (0–100%) scales the whole profile. Profiles are data: TOML files in a `looks/` folder that hot-reload, the same way scenes do. Users can add their own, and later scenes may suggest one.

| Profile | Meant to look like | Main settings |
|---|---|---|
| **Clean** | The current render | All P-effects off. The reference for colour accuracy (A3). This stays the default for technical checks. |
| **Phone** | A recent smartphone main camera, indoors | 4:3 frame; deep depth of field (R6 phone preset); ISO 400–800 noise followed by strong phone smoothing; local tone mapping; extra sharpening; mild saturation compression; slightly warm white balance; JPEG 90. Tuned against your iPhone desk photos. |
| **DSLR** | A full-frame camera, 50 mm f/2.8, RAW developed gently | 3:2 frame; shallow depth of field with polygon-shaped highlights; ISO 200 fine luminance grain with no smoothing; neutral filmic curve; faint glow; slight colour fringing and vignette; no extra sharpening. |
| **Product studio** | A commercial product shot | Clean, low noise (ISO 100); soft highlight roll-off; gentle glow; precise white balance; very slight vignette; meant for a bright background (studio scene). |
| **Film** | 35 mm colour negative (Portra-like) | Visible film grain (grain size independent of resolution); halation; lifted blacks; softer contrast; warm highlights with slightly cyan shadows; stronger vignette. |
| **Snapshot** | A quick hand-held photo | Phone base plus a stronger roll (1–2°), off-centre framing, a little camera shake, +0.3 EV over-exposure, and ISO 1600 noise. |

How to tune them:
1. For each profile, collect three to five real photos taken with that kind of camera, ideally of 3D prints on a desk.
2. Fit the noise from flat grey areas (spread against brightness), the tone curve from a grey card or an exposure bracket, and the fringing and vignette from frame corners.
3. Compare renders against the photos side by side, using `image_diff` on matched crops plus a judgement by eye.
4. Keep the fitted numbers in the profile file and comment where they came from.

## Order of work

1. ✅ **Done: P1, P2, P3, then the profile system with "Clean" and "Phone" (S–M).**
   - The biggest gain in realism for the least work; nothing in the renderer changes.
   - Building the profile system right away keeps every later effect slotted into it.
   - **What was built:**
     - `looks/clean.toml` and `looks/phone.toml`, embedded at build time; extra folders load from `./looks`, the
       config folder, `LAYERLENS_LOOKS` and `--looks DIR`, and hot-reload in the app.
     - The CPU develop stage in `crates/render/src/look.rs`, with the reason recorded in DECISIONS.md.
     - CLI flags `--look`, `--look-strength`, `--seed`, and a `layerlens looks` listing.
     - A LOOK dropdown and a STRENGTH slider next to SAVE IMAGE.
     - `[output] look` and `look_strength` in `.lens` files.
   - **Still open:**
     - The Phone numbers are provisional and set by eye; they are not yet fitted to reference photos.
     - Phone's 4:3 frame, deep depth of field, sharpening, local tone mapping and JPEG arrive with P5, P6 and R6.
     - Looks apply to saved images only; the live viewport stays Clean.
2. ✅ **Done: R1, reflections on non-metals (M).** The largest physical gap (mat sheen, reflections). It also makes R8 worthwhile.
   - **What was built:**
     - In `path()`, dielectrics pick a GGX reflection lobe (F0 = 0.04, the metals' sampler) with probability
       0.1 + 0.5·F(n·v); the diffuse branch then carries (1 − F). Reflection rays reach 120 mm, like metals'.
     - The option `reflections` (flag `F_GLOSS`) is on by default. It appears as REFLECTIONS in Light & Lens,
       `--no-reflections` on the CLI, and `[setting] reflections` in `.lens` files.
   - **A3 re-measured:** the CPU reference (`cpu::shade_flat_top_with`) now includes the sky sheen.
     - With reflections, the worst plateau is ΔE 0.90.
     - Without reflections, it is ΔE 1.00, as before.
     - The test checks both.
   - **Still open:** the workbench mat is satin (roughness about 0.5–0.6), so the print shows in it only as a soft
     brightening near its base, not a crisp mirror image. Making the mat glossier or warped is R8's job.
3. ✅ **Done: P4, P5, P6 (S).** Finish the lens and phone character; add the DSLR and Snapshot profiles.
   - **What was built:** new look sections `[lens]`, `[processing]` and `[frame]`, developed on the CPU like
     P1–P3.
     - **P4, lens defects:** colour fringing (red magnified, blue shrunk), cos⁴ vignetting at the camera's real
       focal length, and corner softness that fades in with radius². The existing barrel distortion is unchanged.
     - **P5, phone-style processing:** an unsharp mask on brightness in display values, local tone mapping against
       a wide blur of log brightness, and a JPEG encode-and-decode round trip that leaves its artefacts in the
       saved image.
     - **P6, framing:** roll and rule-of-thirds composition turn the real camera (`CameraFrame::rolled` and
       `aimed`) before tracing; the seed picks the roll direction and the thirds point. The 4:3 and 3:2 aspects
       keep the requested long side. Shake is a short, slightly curved blur trail.
   - **Profiles:**
     - Phone now has its 4:3 frame, sharpening, local tone mapping, JPEG 90 and a 0.5° roll.
     - New: `looks/dslr.toml` and `looks/snapshot.toml`. Snapshot's +0.3 EV uses a new `tone.exposure_ev`, which
       already covers the first half of P7.
     - All numbers are provisional and set by eye.
   - **Still open:**
     - Depth of field per profile, with round or 7-blade highlights, comes with R6.
     - The P7 item "let small speculars clip" comes with step 8.
4. ✅ **Done: R2, area light with falloff (M).** Natural gradients and shadow softness. Update the four scenes' manifests.
   - **What was built:**
     - The key light is a rectangle (`area_light.rs`), sampled uniformly in `key_sample()` (`trace.wgsl`): radiance
       times the light's cosine, divided by d².
     - Its brightness is normalised by integrating over the rectangle, so a surface at the print's centre facing
       the light still receives exactly `key` and exposure stays exact there. Elsewhere it falls off with distance.
     - A scene without `distance` keeps the old infinitely distant light.
   - **Manifest:** `[light] kind = "softbox" | "window"`, `distance` (mm) and `size = [w, h]` (mm). The position
     comes from the user's azimuth and elevation (Shift-drag) at that distance, not from a fixed `position`; see
     DECISIONS.md. An unknown `kind` is reported by `layerlens scenes`.
   - **Scenes:**

     | Scene | Light | Distance | Size |
     |---|---|---|---|
     | Studio | softbox | 90 cm | 50 × 50 cm |
     | Book | window | 1.2 m | 0.8 × 1 m |
     | Bed | panel (softbox) | 45 cm | 30 × 30 cm |
     | Workbench | window | 1.5 m | 1 × 1 m |

     The template and `scenes/README.md` are updated.
   - **A3 re-measured:** the CPU reference (`cpu::key_at`, `shade_flat_top_lit`) includes the falloff at each
     plateau. Worst ΔE is 0.91 with reflections on and 0.99 with them off.
   - **Still open:** on the workbench the gradient is gentle. The key light is about 20 % stronger at the back of
     the mat than at the front, and the unchanged sky light dilutes that.
5. **R4: longer indirect light for stills (S).** Colour bleeding; measure the cost against A9.
6. **R6: physical camera (S).** Profile-matched depth of field and out-of-focus highlight shapes; ties into the DSLR and Phone profiles.
7. ✅ **Done: R7 and R8, scene clutter and wear (S each).** Mostly scene-file work; can run alongside the rest.
   - **Done out of order:** built after step 9, at the user's request. Steps 5, 6 and 8 are still open.
   - **What was built (workbench only, in `scenes/workbench/scene.wgsl`):**
     - **R7, clutter:**
       - **Wall:** a slight gradient across it (darker up high and to the left), white cable trunking along it at
         desk height, and a Schuko double socket with earth clips above that. The desk stands against the wall, so
         a real skirting board would be hidden below the desk top; the trunking gives the same horizontal line.
       - **No cable:** a white cable across the back of the mat was built, then removed at the user's request
         because it looked bad.
       - **Foreground:** a roll of masking tape at the front-left edge of the frame, softened by the depth of
         field.
       - **Small thing:** a yellow pencil (hex body, foil lettering, ferrule, eraser, sharpened cone) at the front
         right.
     - **R8, wear:**
       - **Mat:** slightly warped (0.35 mm) with its edges lifted 1.2 mm, both in the shading normal only, so the
         print still rests on z = 0 and the reflections wobble.
       - **Mat sheen:** fingerprints and long wipes as glossier, hazy patches with ridges.
       - **Desk:** a faint dust haze, crumbs and hairs.
       - **Props:** a dusty top on the trunking and on the tape roll.
     - **Settings:** `[params]` `[5]` sets warp, lifted edges, smudges and desk dust; `[6].x = 0` removes the
       clutter.
     - **Guideline:** "Clutter and wear" in `scenes/README.md`.
   - **Cost:** the workbench's quick preview drops from 53.8 to 47.2 fps (−12 %), and 64 spp at 1080p takes 9.6 s
     instead of 8.9 s.
   - **Still open:**
     - The hero framing doesn't show the wall, so the socket, trunking and wall gradient show only from lower
       cameras, as in `improvement_07_wall.png`.
     - No crumpled paper (a pencil instead).
     - The other three scenes have no clutter yet.
8. **P7, plus the Product studio and Film profiles (S).**
9. ✅ **Done: R5, print imperfections (M).** Valuable, but it touches the voxeliser and the shading, so it needs care with the A-tests.
   - **Done out of order:** built before steps 5–8, at the user's request. Those steps are still open.
   - **What was built:**
     - **Strength:** one IMPERFECTIONS control, 0–100 %. It is a slider in Light & Lens, `--imperfections PERCENT` on
       the CLI and `[setting] imperfections` in `.lens` files. Scenes set its default and weight each effect in a
       new `[imperfections]` section (1 = typical, 0 = off, up to 3). At 0 the print renders as it did before R5. The
       by-feature and by-time views always show a perfect print.
     - **Z-banding:** each layer's walls shift 0.02–0.05 mm in XY, as a lead-screw wobble (one turn per 4 mm) plus
       per-layer jitter. The wall normals tilt to match.
     - **Strings:** the parser keeps travels (`Layer::travels`), and the voxeliser keeps those crossing at least
       1 mm of open air (`Volume::wires`, at most 256). They are drawn as sagging wires 0.03–0.08 mm thick. Travels
       without retraction string far more often than retracted ones. The fox has 16 unretracted and 240 retracted
       candidates, which gives a handful of strings, mostly between the tree-support branches.
     - **Support scars:** rougher, lighter, flecked spots where supports touched the model, below or above it.
       They also show when the supports are hidden.
     - **Shading:**
       - Small per-layer colour shifts in brightness and hue.
       - Dust on faces that point up: a light film, more of it in grooves, and specks.
       - Fingerprints: oval patches with ridges on about half of a 30 mm grid of sites. They make matte plastic
         glossier and glossy plastic hazier.
       - A whitish stress bloom on overhangs.
     - Everything is keyed to world position, the layer or the voxel, never to the sample, so it is deterministic.
       Why it lives mostly in shading, not in the voxels: see DECISIONS.md.
   - **Tests:**
     - A3 runs with imperfections at 0 and is unchanged: worst ΔE 0.91 with reflections on, 0.99 with them off.
     - A7 and A8 pass with imperfections on.
     - New tests: the parser records travels and their retraction, `find_wires` keeps only travels over air, and
       a GPU test checks that the image is deterministic and that strength 0 differs from strength 100.
   - **Cost:** the 2048×1536 workbench still takes about 123 s instead of 107 s (+15 %).
   - **Still open:**
     - All amounts are provisional and set by eye.
     - Fingerprints change only the gloss, so they show only in reflections.
     - Dust specks are about 0.06 mm, too small to resolve in a full-frame shot.
     - Strings are not on shadow or bounce rays.
     - No scene sets its own weights yet; Product studio (step 8) is the obvious one to give less dust.
10. **R3: HDR environment maps (L).** The largest change. Do it last, once R1 shows how much the reflections are worth.

After each step, re-render the reference set (cube/studio, Benchy/bed, four-colour/book, fox/workbench), compare against the real desk photos, and keep the A-tests (A3, A7, A8) passing in the "Clean" profile.
