# Aether-Foundry Art Spec (2.5D Isometric)

## Style & Lighting
- **Theme:** Magitech industrial frontier — worn brass, slate iron, timber, high-contrast aether glow.
- **Light direction:** Top-left (-X, +Y in screen space). Every upright billboard gets a highlight rim top-left and shadow mass bottom-right.
- **Outlines:** Subtle dark stroke (`1.5–2.0 px` visual width), never pure `#000000`; use `#12161c`.
- **Shading layers (3-tone max):** Base albedo -> shadow plane (18–25% darker, slightly cooler) -> top/edge highlight (15–20% lighter, warmer).

## Color Palette
- **Ground & Terrain:** Meadow `#2b362e`, Packed dirt `#473e33`, Slate rock `#343b42`, Deep shadow `#12161c` (alpha `0.45`).
- **Wood & Timber:** Bark `#5c4331`, Canopy base `#35593f`, Canopy crown `#4d7a55`, Charcoal/Slag `#242426`.
- **Iron & Hulls:** Raw iron `#636d78`, Oxidized/Dark hull `#2c353d`, Brass trim `#c49a45`, Regulated casing `#4e6b78`.
- **Volatile & Hazards:** Frame hull `#5e2929`, Warning stripe `#e68a2e`, Critical glow `#ff402b`.
- **Aether & Beams:** Core cyan `#42f5e6`, Thermal orange `#ff9233`, Kinetic white-blue `#d6efff`, Deflect spark `#ffe169`.

## 2.5D Isometric Proportions & Pivots
- **Simulation invariant:** Physics/colliders stay flat 2D circles. Visuals live under `VisualRoot` and counter-transform to stand upright.
- **Pivot rule:** Entity origin `(0, 0)` MUST sit at the ground-contact center of its shadow ellipse, never the vertical midpoint of the sprite.
- **Ground shadow:** Flat ellipse on the 2D plane (`y_scale = 0.5`), width `1.0–1.1x` collider diameter, `#12161c` at `0.45` alpha.
- **Height ratios (visual height / collider diameter):**
  - Loose branches / pickups / Swarm Mites: `0.5x – 0.8x`
  - Player / Automated Extractor: `1.6x – 1.8x` (body-height beam lift: `0.75x` height)
  - Scrap-Golem / Shielded Warden: `2.0x – 2.3x`
  - Trees: Trunk `1.2x`, Canopy `2.2x` (fades to `0.35` alpha when player depth is behind trunk).
- **Depth sorting:** Sort strictly by screen-space ground-contact Y; never sort by visual top edge.

## HDR Bloom Rules (Bevy Tonemapping)
- **Threshold rule:** Keep all terrain, hulls, wood, and UI strictly below `1.0` linear luminance so nothing muddies the scene.
- **Emissive tiers (multiply RGB):**
  - `1.2x – 1.5x`: Subtle idle indicators (beacon ring, charged extractor core, Regulated vents).
  - `1.8x – 2.4x`: Active beams, projectile cores, Volatile `<50% HP` cracks, Chain lightning arcs.
  - `3.0x – 4.0x`: Impact flashes, deflect sparks, detonation shockwave peak (decay within `0.15 s`).

## Asset Guardrails for Agents
- **No `src/core` edits:** Visual changes belong only in `src/fx/`, `src/view.rs`, or `tools/` scripts.
- **Keep silhouettes distinct:** Players must read enemy type at 50% zoom by outline alone (e.g., Golem = broad hunched shoulders, Mite = low spiky triangle, Warden = flat wide shield face).
- **Check contact sheet first:** Render changed entities onto a `512x512` `#2b362e` background before modifying placement or hitboxes.

## Multi-Punk Tech Styles (player-built things)
- **Scope:** The world, wildlife and enemies stay in the frontier palette above. Everything the *player* wears or builds (outfit, handheld tool, extractors, camp beacon, heal ring, HUD accents) takes its look from the active tech style (`TechStyle` in `src/fx/paint.rs`).
- **Styles:** Steampunk (copper/leather, brass trim, thermal-orange glow, gauges and stacks), Magipunk (regulated slate, brass trim, cyan aether cores, crystal shards; the baseline), Cyberpunk (black chrome, neon magenta/cyan LEDs, antennae, visors), Chempunk (olive hazmat rubber, hazard-yellow trim, toxic-green vials, gas masks).
- **Rules:** Each style is one `TechPalette` (casing, dark, trim, cloth, glow, glow2) plus a few signature silhouette bits (hat/helmet, backpack rig, machine topper). Glows still obey the emissive tiers. Progression sets the `TechStyle` resource; F2 cycles it for preview.

## Painting Kit & Verification
- **Painter (`src/fx/paint.rs`):** All shapes are unit-box meshes (`size` = full px size, `at` = centre). `SOLID` parts get the 3-tone cel shading and the `#12161c` silhouette stroke; `INKED` = stroke only; `FLAT` = neither (glows, small details). Materials are cached per colour; canopies use unique materials so they can fade.
- **Animation (`src/fx/anim.rs`, `src/fx/life.rs`):** Never tilt or scale a `VisualRoot` (the iso counter-squash would shear it); whole-body motion goes on the pose group `root()` returns. Limbs are groups pivoting at hip/shoulder (`Limb`) driven by the owner's `Stride`; attack limbs use `LimbRole::Strike` (raise on wind-up, slam on recover). Deaths leave a toppling ghost; felled trees fall.
- **No mirroring:** Facing is shown by sliding head/eye/backpack groups (`Facing` in `src/fx/anim.rs`), never by flipping, so the top-left light never inverts.
- **Contact sheets:** `AETHER_CONTACT=<dir> cargo run` saves `contact_world.png`, `contact_units.png`, `contact_tech.png` (512x512 on `#2b362e`) `contact_poses.png` (walk/wind-up poses) plus full-window `scene_camp/mid/outer.png`, then exits.
