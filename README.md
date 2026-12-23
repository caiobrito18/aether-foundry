# Aether-Foundry: MVP vertical slice

A top-down magitech survival-automation slice built in Rust with **Bevy 0.20** and **avian2d 0.8**.
Every handheld tool-weapon *and* every automated machine owns the same `ChassisGrid`, compiles into
the same `CompiledTool`, and fires through the same `FireTool` pipeline.

```
cargo run                         # play
cargo test --lib                  # pure-rules test suite (60 tests, includes the whole 15-minute loop)
AETHER_SMOKE=out cargo run        # scripted end-to-end run of the loop in the real game:
                                  # screenshots + out/results.txt, exit code 0 only if every check passes
```

## The 15-minute loop

| # | Beat | How |
|---|---|---|
| 1 | Bare-handed bootstrap | Punch loose branches (2 force vs 1 hardness, 2 Wood each). The starter kit (Regulated frame + Core + Thermal Valve + Arc Welder) costs 10 Wood. Branches regrow, so you can never soft-lock. |
| 2 | Yield vs overkill | `Core -> Thermal Valve -> Welder` = 85 force (50 thermal): pure timber. Add a Chem Overclocker (`Core -> Chem -> Valve`, 135 > 100 ceiling) and the tree vaporizes into 10% charcoal, while the regulated frame vents into a lockout. |
| 3 | Field rewiring | Weak shots deflect off Iron (floor 65) and golem armor (60). A bare core is 50. Open the workbench with the world still running and wire `Core -> Kinetic Amp -> Thermal Valve -> Welder` (125). Mine 15 Iron, then craft the 4x4 Volatile frame. |
| 4 | Deliberate detonation | Split-and-converge bomb (`rigs::convergence_bomb`): one merged 410-force shot one-shots a 400 HP golem. 180 net chassis damage then detonates the frame in hand. You survive (~36 dmg) and loot all 9 modules back. |
| 5 | Automation and raid | Deploy an Automated Extractor over a vein and wire `Core -> Kinetic Amp -> Regulator -> Welder` (90 force, 4.5 pressure). It fires down every 3 s through `FireTool` and fills its hopper with pure iron. Its Aether Resonance draws a 2-golem raid onto it. |

Reference wirings for every beat are in `src/core/rigs.rs`. Each beat has a unit test in
`src/core/loop_tests.rs` and a live check in the scripted run.

## Controls

| Input | Action |
|---|---|
| WASD / mouse | Move / aim |
| LMB | Fire the frame in hand (or punch, bare-handed) |
| Tab or E | Workbench: edits the frame in hand, or the extractor you stand at. **The world does not pause.** |
| Workbench | Pick from the palette. L-click a cell to place or clear, R-click to rotate (R-click an empty cell turns the placement facing), or pick the ROTATE tool and click. Hover anything for a tooltip. Mouse wheel / drag scrolls on small screens. |
| Q | Next carried frame / bare hands |
| F | Collect an extractor's hopper |
| F1 | Toggle isometric 2.5D view / classic top-down view |
| F2 | Cycle the tech style (steampunk / magipunk / cyberpunk / chempunk) - preview until tech paths land |
| Esc / Back / II button | Close the workbench, otherwise pause. The pause menu freezes the world and holds the settings. |

### Touch (phones, tablets, touchscreens)

Touch controls turn on automatically on Android/iOS and on desktop once a touchscreen is used (Settings > Touch
controls: Auto / On / Off; with **On** on a desktop the mouse emulates a finger, for testing).

| Control | Action |
|---|---|
| Left stick (floating: appears where the thumb lands) | Move (analog) |
| Right stick | Aim; push past the red ring to fire. Aim assist (Settings) snaps to the nearest enemy/node near the stick direction. |
| BUILD / SWAP / GRAB / VIEW | Workbench / next frame / collect hopper / camera view (same as Tab / Q / F / F1) |
| II | Pause menu |
| Workbench | Tap a module, tap a cell. The ROTATE tool replaces right-click. Press and hold to read a tooltip. Drag to scroll. |

### Pause menu and accessibility

- **Everything is reachable without a mouse:** Up/Down, W/S or Tab to move, Enter/Space to choose, Left/Right to change a setting, Esc to resume.
- **Readable focus:** the focused button gets a high-contrast ring, and buttons are large targets.
- **Screen readers:** buttons carry AccessKit labels.
- **Settings:**
  - touch controls
  - stick layout (left-handed swap)
  - aim assist
  - interface size (85-150% on top of automatic screen fit)
  - screen shake on/off (reduce motion)

Settings last for the session.

Standing in the camp beacon's ring heals you. Being knocked out sends you back to camp with gear intact.

## 2.5D isometric view

The game starts in an isometric view; F1 toggles classic top-down (animated). The simulation never changes:
physics, AI, beams and rules stay on a flat 2D plane. Only presentation differs:

- **Camera:** rotated 45 degrees and squashed vertically by half, which turns the ground into an isometric diamond. Mouse aim converts screen to world through the camera, so it stays exact.
- **Billboards:** each entity's visuals (`VisualRoot`) are counter-transformed every frame so they stand upright. Art is drawn with height (trunks under canopies, shaded rock mounds, legged golems). Shadows and ground decals stay on the plane.
- **Depth:** billboards are sorted by screen height, so lower on screen draws in front. Tree canopies fade when the player walks behind them.
- **Controls:** WASD is screen-relative in both views. Hits, beams and projectile glows are lifted to body height.

## Rules (as implemented)

- **Total effective force** = `thermal + kinetic + severing + concussive`.
  - Below `hardness_floor + armor`: **deflect**. No damage, no yield, spark feedback.
  - Up to `vaporization_ceiling` (inclusive): full damage, **100% pure yield** on destruction.
  - Above the ceiling: full damage, but any overkill hit taints the node to **10% slag/charcoal** (rounded up).
- **Modules** follow the spec table exactly (`src/core/grid.rs`).
  - Packets entering the same `(x, y, travel direction)` on the same step merge: forces and pressures sum.
  - Packets that hit an empty cell, a core or a wall, or exceed `w*h*2` hops, bleed all their pressure.
  - A splitter forks relative to the packet's *travel* direction (its own facing is ignored).
- **`net_chassis_damage`** = `max(0, shot pressure + bleed - frame dissipation)` per trigger pull. Dissipation is 35 (Regulated) or 10 (Volatile).
- **Regulated (3x3, 120 HP):** if net > 0 the shot fires, then a 2.5 s Thermal Lockout follows, with zero self-damage.
  - The spec says lockout "blocks firing". I read that as blocking *subsequent* pulls. If it also blocked the triggering shot, a regulated frame could never demonstrate overkill without a regulator.
- **Volatile (4x4, 60 HP):** net damage comes off frame HP on every pull, and output is +35% below 50% HP. If net ≥ HP, the shot fires at full amplified power and the frame detonates:
  - 7 m radial blast and knockback;
  - the wielder takes 20% of the blast, capped at 45;
  - every installed module scatters as a pickup.

**Note on the spec's numbers.** With "total effective force" as the sum of channels, the step-2 welder
(85) already clears Iron's 65 floor. What deflects in step 3 are genuinely weak shots, like a bare core (50).
The scripted run checks exactly that.

## Beyond the clearing

Expanding the world keeps both core invariants intact: **zero grid traversal during firing**, and **`src/core` stays pure**.

**Delivery modules.** Four new pass-through modules (all in `src/core`) bake a flat `DeliverySpec` onto each compiled shot. Firing and hit resolution only *read* it:

| Module | Behaviour | Pressure tax | Cost |
|---|---|---|---|
| Blast Charge | +2.5 m area blast on impact (falloff to 50%) | +6 | 3 Iron, 1 Charcoal |
| Chain Coil | Jumps to the nearest unhit target within 8 m (80% force per jump) | +5 | 2 Iron, 2 Crystal |
| Ricochet Plate | +2 bounces off terrain and off targets that deflect | +3 | 3 Iron |
| Fragment Head | Bursts into 3 child rounds (50% force) on impact | +7 | 2 Iron, 2 Crystal |

- **Merging and caps.** Convergent packets sum their counts and take the max radius. Caps are 6 bounces, 4 chains, 6 fragments and an 8 m blast.
- **Recursion guard.** Fragments carry `generation + 1`, never chain, and split one fewer, up to `MAX_GENERATION = 2`. One Fragment Head therefore yields at most 9 rounds.
- **Lockout cost.** Stacking chain + split + blast on a regulated frame triggers a lockout unless you add a Regulator.
- **One hit resolver.** `resolve_hits` is a bounded work queue. Splash and chain hits re-enter the same queue, so they obey hardness floors and vaporization ceilings like direct hits: sloppy explosive mining slags a whole cluster. Splash never re-triggers chain, split or blast, chains carry an already-hit list, and every distance is measured on the flat physics plane. Only the rendered arcs and blasts are lifted to body height.

**Procedural world.** The world is 64 m chunks out to ±1024 m.
- **Origin:** chunks within 160 m are the hand-placed clearing and are never generated, so the bootstrap and the scripted run never change.
- **Mid ring:** timber groves, iron veins, golem patrols and mite packs.
- **Outer ring** (beyond 520 m): Aether Crystal (floor 160, which needs about 175 force), Shield Wardens, mites and sappers.

Plans are a pure function of `(seed, chunk)`. A 5×5 window streams around the player in `FixedUpdate`, two chunks per tick. Every deployed extractor's chunk stays loaded, and roaming enemies are culled by where they currently stand.

**Enemies.**

| Enemy | Armor | Behaviour | Forces |
|---|---|---|---|
| Scrap-Golem | 60 | slow melee, raids machines | amplified single-target / volatile burst |
| Swarm Mite | 12, 18 HP | fast flanking packs | AoE, chain, fragments |
| Shield Warden | 140 front / 20 rear | turns slowly to face you | ricochet or flanking |
| Volatile Sapper | 8 | rushes machines; its death is a blast that chain-reacts | precision shots, spacing |
| Resonance Stalker | 30 | kites at 14–22 m and shoots | long beams, chains; raid #3+ only |

Raids escalate. The first is exactly two golems (the MVP loop relies on that), the second adds mites, and later ones add sappers and a stalker.

## Architecture

```
src/core/      pure rules: no bevy_render / bevy_ui / avian2d (enforced by a test)
  force.rs       ForceVector, MaterialResistance, HitOutcome
  grid.rs        ChassisGrid, 12 module types, evaluate_grid -> CompiledTool (+ DeliverySpec per shot)
  delivery.rs    AoE / chain / ricochet / split payloads: merge, caps, recursion guard, targeting math
  frame.rs       FrameState: lockout, self-damage, volatile boost, detonation
  telemetry.rs   status badges: DEFLECT, OPTIMAL YIELD, OVERKILL SLAG, LOCKOUT RISK, DETONATION CRITICAL
  economy.rs     resources, recipes, nodes, golem and automation constants
  bestiary.rs    five enemy archetypes, Warden front/rear armor, escalating raid waves
  worldgen.rs    64 m chunks, biome rings, deterministic chunk plans, streaming window, origin layout
  rigs.rs, loop_tests.rs
src/world/     origin clearing, chunk streaming, player, enemies + resonance raids, pack + pickups
src/combat/    compile_tools (Changed<ChassisGrid>), FireTool pipeline, beams, CCD projectiles,
               the single Hit resolution path, detonation, extractor timers
src/ui/        non-pausing Display::Grid workbench + telemetry strip, click-through HUD,
               tooltips (info.rs), touch sticks/buttons (touch.rs), pause menu + settings (pause.rs)
src/lib.rs     the whole game as a library: `run()` is shared by desktop (src/main.rs) and mobile
mobile/        #[bevy_main] cdylib/staticlib for Android (cargo-apk) and iOS (XcodeGen shell in mobile/ios)
src/fx.rs      procedural vector art, bloom, particles, shockwaves, camera shake
src/view.rs    isometric 2.5D projection: camera basis, billboards, depth sort, canopy fade
src/smoke.rs   scripted verification run (drives the real UI with its own picking pointer)
```

- **Schedules:** physics (avian), golem AI, extractor timers, regrowth, healing and pickups run in `FixedUpdate`. Input, compile, firing, hit resolution, UI and visuals run in `Update` (Input -> Compile -> Fire -> Resolve -> Present).
- **Grids are never traversed while firing.** `compile_tools` is the only caller of `evaluate_grid`, and the scripted run asserts zero compiles during sustained fire.
- **The workbench blocks world clicks.** Hovering it blocks world firing (`PointerOverUi`, from the picking `HoverMap`), and the scripted run asserts that a held click on the panel fires nothing in the world.
- **Bevy features:** a minimal 2D set, plus `bevy_ui_render` (bevy_ui alone lays out but doesn't draw) and `tonemapping_luts` + `zstd_rust` (needed by the default 2D tonemapper used with bloom).

## Building for Windows

```
build-windows.cmd                      # double-click, or run from cmd
.\scripts\build-windows.ps1            # same, from PowerShell
.\scripts\build-windows.ps1 -SkipTests -NoZip
```

This produces `dist\AetherFoundry-<version>-windows-x64.zip`: one self-contained exe plus this README. It needs no
installer and no VC++ redistributable, because the CRT is statically linked (`.cargo/config.toml`).

- **Profile:** the `dist` profile uses fat LTO and strips symbols.
- **No console window** in release builds.
- **Icon and version info** are embedded by `build.rs` via `winresource`, which needs `rc.exe` from the Windows SDK. Regenerate the icon with `python tools/make_icon.py`.
- **CI:** `.github/workflows/windows-build.yml` builds the same zip on `windows-latest`, either manually or on `v*` tags.

**Antivirus false positives:** endpoint security (Bitdefender on the dev machine) may block freshly built unsigned
executables. The script detects this and explains what to do. Exclude `target\` in the antivirus, or build via CI.
Code-sign before shipping widely.

## Building for Android and iOS

The game is a library (`src/lib.rs`); `mobile/` is a thin `#[bevy_main]` crate that Android loads as a cdylib
(NativeActivity, so no Java/Gradle project) and iOS links as a staticlib.

**Android** (Windows, macOS or Linux):

```
.\scripts\build-android.ps1                 # debug APK   (Windows)
.\scripts\build-android.ps1 -Release        # optimized APK
.\scripts\build-android.ps1 -Install -Run   # + adb install and launch on a USB-debugging device
scripts/build-android.sh --release --run    # macOS / Linux
```

- **Needs:**
  - the Android SDK and NDK (Android Studio > SDK Manager > "NDK (Side by side)")
  - a JDK 17+, used for `keytool` (the script finds it)
  - rustup; the script adds the `aarch64-linux-android` target and installs `cargo-apk` if missing.
- **Output:** `target/<debug|release>/apk/AetherFoundry.apk` (arm64, landscape, fullscreen, min Android 8.0 / API 26).
- **Release signing:** set `AETHER_KEYSTORE` and `AETHER_KEYSTORE_PASSWORD`. Without them, the debug keystore is used (fine for sideloading, not for the Play Store). The Play Store wants an AAB from a Gradle project, which is the next step when publishing.
- **Logs:** `adb logcat -s RustStdoutStderr bevy`.

**iOS** (macOS with Xcode only):

```
brew install xcodegen
scripts/build-ios.sh --sim                              # Apple-silicon simulator, unsigned
DEVELOPMENT_TEAM=ABCDE12345 scripts/build-ios.sh        # device build, signed with your team
```

The script builds the Rust static library, generates `mobile/ios/AetherFoundry.xcodeproj` from `project.yml`, and runs
`xcodebuild`. `main.m` just calls the Rust entry point.

**Preview the phone layout on desktop:** `AETHER_WINDOW=872x392 cargo run`, then set touch controls to On in the
pause menu. `AETHER_CONTACT=<dir>` also renders `scene_touch.png` and `scene_pause.png`.

## Timeline

| Date | Milestone | Where |
|---|---|---|
| 2026-12-10 | **First prototype from the GDD.** Engine-agnostic rules crate (forces/materials, grid compiler, Regulated/Unthrottled frames, trauma); playable Bevy + avian2d slice with drones, crawlers, biomes, a keyboard-driven live grid editor, crafting and resonance raids. | `00edd71` (`master`) |
| 2026-12-10 | **Stages 3–4 machines.** Auto-Drill, Refinery, Storage Depot, Diagnostic Bench, Auto-Assembler, Replicator; fuel, conveyor links, synthetic clones, raids targeting the loudest machine. | `00edd71` |
| 2026-12-10 | **Graphics pass.** Procedural vector art, HDR bloom, shadows, biome-tinted ground, particles, shockwaves, camera shake, HUD bars. | `00edd71` |
| 2026-12-10 | **Windows build.** `dist` profile (fat LTO, stripped), static CRT, no console, embedded icon/version info, `build-windows` script with antivirus diagnostics, GitHub Actions workflow. | `00edd71` |
| 2026-12-16 | **Snapshot** of the original prototype before the rebuild. | `00edd71` |
| 2026-12-16 | **MVP rebuild to spec, Phases 0–1.** Minimal 2D Bevy feature set; pure `src/core` (spec module table, compile-on-edit, frame failure modes, telemetry badges, economy) with 38 tests including one per loop beat and a purity check. | `101ec36` |
| 2026-12-16 | **MVP rebuild, Phases 2–4.** Hand-placed 512 m clearing, Scrap-Golems, the shared `FireTool` pipeline for handhelds and the Automated Extractor, single hit-resolution path, catastrophic detonation with module pickups, non-pausing `Display::Grid` workbench, click-through HUD; `AETHER_SMOKE` scripted run of the whole loop (23 checks) driving the real UI. | `101ec36` |
| 2026-12-17 | **Published** to GitHub: `master` (snapshot) and `mvp-spec-rebuild`. | — |
| 2026-12-17 | **Isometric 2.5D view.** 45° squashed camera, upright billboard art with height, screen-depth sorting, canopy fade, screen-relative WASD, F1 toggle to top-down; scripted run extended to 24 checks. | `iso-view` |

| 2026-12-23 | **Beyond the clearing.** Delivery modules (AoE, chain, ricochet, split) compiled into `DeliverySpec`, with one queue-based hit resolver; deterministic chunked worldgen with mid and outer rings; Aether Crystal; four new enemies (mites, Warden, sapper, stalker) with escalating raids; scripted run extended to 35 checks and hardened against a minimized window. | `delivery-worldgen-enemies` |

The original, broader prototype (refinery, replicator, six machine types, different rules) remains available at
commit `00edd71` on `master`.
