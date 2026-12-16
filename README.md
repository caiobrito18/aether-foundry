# Aether-Foundry (working title)

Top-down magitech survival-automation ARPG. Every weapon, tool, and machine is
built from the same modular grid of tiles, and those tiles route energy packets
into physical force. Rust, Bevy 0.20, avian2d 0.8.

```
cargo run                      # play
cargo test --workspace         # rule tests (core only, no GPU needed)
AETHER_SMOKE=out cargo run     # scripted run (combat, editor, detonation, mini-factory): screenshots into ./out, then exits
```

## Building for Windows

```
build-windows.cmd                      # double-click, or run from cmd
.\scripts\build-windows.ps1            # same, from PowerShell
.\scripts\build-windows.ps1 -SkipTests -NoZip
```

This produces `dist\AetherFoundry-<version>-windows-x64\AetherFoundry.exe` and a matching `.zip`. The zip is
ready to hand out: a single self-contained exe plus this README. It needs no installer and no
Visual C++ redistributable, because the CRT is statically linked (`.cargo/config.toml`). It runs on 64-bit
Windows 10/11 with a Vulkan- or DX12-capable GPU.

- **`dist` profile** (`Cargo.toml`): fat LTO, one codegen unit, stripped symbols. The first build is slow, and later ones reuse the dependency cache.
- **No console window** in release/dist builds (`windows_subsystem`). Debug builds keep the console for logs.
- **Icon and version info** are embedded by `build.rs` via `winresource`, which needs `rc.exe` from the Windows SDK; it comes with the "Desktop development with C++" workload. The same icon is set on the game window at runtime (`src/platform.rs`). Regenerate it with `python tools/make_icon.py`.
- **CI:** `.github/workflows/windows-build.yml` runs the same script on `windows-latest`, either manually or on `v*` tags, which also publish a GitHub Release.

Prerequisites: the Rust MSVC toolchain from rustup, plus Visual Studio Build Tools with the C++ workload.

**Antivirus false positives:** endpoint-security tools (Bitdefender, seen on the dev machine) may block or lock
freshly built, unsigned executables, both the optimized game exe and Bevy-linked test binaries. The script detects
both cases. A blocked test binary prints a warning, and the core rule tests still run. A blocked game exe stops the
script with instructions. Fix it by excluding the project's `target\` folder in the antivirus (on a managed PC, ask
IT), or build through the GitHub Actions workflow. Before shipping widely, code-sign the exe (e.g. Azure Trusted
Signing or an OV/EV certificate) and submit false positives to vendors.

## Controls

| Key | Action |
|---|---|
| WASD | Move |
| Mouse | Aim |
| LMB / RMB | Primary / Secondary trigger (Path A / Path B at a Dual-Trigger Switch) |
| Q / E | Cycle carried frames |
| Tab | Open the chassis grid editor (the frame in hand, or the machine you stand at). **The world keeps running.** |
| Arrows · `[` `]` · Space · R · X · T | Editor: move cursor · pick part · place · rotate · remove · toggle trace trigger |
| C | Craft a Crude Scrap Pipe anywhere (2 Wood + 2 Stone) |
| Up/Down · Enter | At the workbench: pick a recipe · craft |
| Stand on the green pad | Med-bay: heal and clear trauma |
| B · 1-6 · LMB | Build mode · pick machine · place at cursor (RMB/Esc exits) |
| F (at a machine) | Service: withdraw outputs/racked frames/clones, deposit inputs and fuel; at the bench, repair the frame in hand |
| G (at a machine) | Assembler: copy the frame in hand as its blueprint · Replicator: cycle which discovered part to clone |
| L (at a machine) | Conveyor link: L at the source, then L at the destination (L twice on one machine clears its links) |

## Layout

```
aether_core/        engine-agnostic, deterministic rules (no Bevy) + unit tests
  force.rs          ForceVector channels, MaterialResistance, overkill yield   (GDD §3)
  grid.rs           tiles, ChassisGrid, compile-on-edit packet simulation     (GDD §4)
  frame.rs          Regulated/Unthrottled frames, lockout, detonation,
                    Shots-Until-Failure, salvage, trauma                      (GDD §4–6)
src/                Bevy + avian2d game layer
  combat.rs         firing, projectiles, one hit path for every target, blasts
  editor.rs         live grid editor + color-coded trace telemetry
  world.rs          map, biomes, resource nodes, base, camera
  enemy.rs          drones/crawlers, ambient spawns, resonance raids
  machines.rs       stationary machines, fuel, conveyor links, assembler, replicator, build mode
  gfx.rs            procedural vector art, bloom, shadows, particles, shockwaves, camera shake
  items.rs          inventory (incl. synthetic parts), pickups, recipes, blueprint costs
  player.rs, hud.rs, smoke.rs
```

## Rules as implemented

Where the GDD left a rule open, this is the choice the code makes:

- **Effective force** = Σ channel × material affinity. Below F_min the hit deflects. Between F_min and F_max you get full yield. Above F_max the hit does ×2 damage, and the slag share slides from 25% just over F_max down to 10% at 2×F_max. A node's drops are weighted by how much damage each kind of hit dealt.
- **Routing:** every packet moves one cell per step. Results are deterministic, sorted by (row, col, dir). Packets that enter the same cell in the same direction on the same step **converge**: forces add, and pressure becomes `(p1+p2)×1.25`.
- **Splitter:** sends the packet out both sides perpendicular to its entry direction, with 65% of the force *and* 65% of the pressure on each branch. Splitting therefore raises total stress to 1.3×.
- **Dual-Trigger:** Primary exits along the tile's facing. Secondary exits facing+90° clockwise.
- **Bleed:** a packet that hits an empty cell, the chassis wall, or a core, or that exceeds `W×H×2` hops, puts its pressure straight into hull damage.
- **Regulated frames:** a shot that would push pressure past the cap is refused. The frame then vents and locks for 2.5 s. Bleed reaching the hull is halved. Harmonic keys let your shots pass through your own base walls.
- **Unthrottled frames:** have no cap. A frame fails when pressure ≥ its remaining HP. Damage scales from ×1 at full HP up to ×2.5 near zero. On detonation the shot still fires at full power, then a blast hits nearby targets. You take self-damage and +1 trauma, and each part survives with 60% chance, landing on the ground as a pickup.
- **Resonance:** rises with emitted pressure, from both weapons and machines. At 100 a raid converges on your loudest machine, or on you if you have no factory.

## Machines (GDD stages 3-4)

A machine is a world entity that owns an ordinary `Chassis`. Instead of a trigger pull, it fires its
Primary path on a cycle timer, under the same rules as handhelds. A drill's emissions hit nodes
through the hardness/vaporization window, pressure can lock a machine out, and a machine rewired
into a volatile frame can detonate inside your base. Tab at a machine edits its grid with the
same parts and telemetry as a handheld.

| Machine | Does |
|---|---|
| Auto-Drill | Fires at the nearest node within range; the drops go into its buffer. The stock ram head deflects off iron until you rewire it. |
| Refinery | Slag x3 -> Iron (Thermal >= 45), Scrap x3 -> Iron (>= 70), Wood x2 -> Charcoal (>= 15). Extra Thermal output buys extra batches per cycle. |
| Storage Depot | Receives anything linked into it. F withdraws everything. |
| Diagnostic Bench | Welds the frame in hand back to full (3 Scrap). |
| Auto-Assembler | Builds fully wired copies of a blueprint frame from raw materials (frame recipe + every part recipe) and racks up to 3. |
| Replicator | Prints synthetic clones of any part you have discovered (6 Iron + 4 Scrap each). Clones route identically but **never survive a detonation**, which makes reckless R&D cheap. |

- **Fuel:** each cycle burns `0.35 x (pressure + bleed)` fuel. Wood is worth 20 and Charcoal 60. Overclocked machines burn more, and an idle machine burns nothing.
- **Conveyors:** links are index-based. Each link pushes one unit of output every 0.4 s, within 500 px. The destination takes it as a processing input first, otherwise as fuel. A drill -> refinery -> drill loop that feeds charcoal back works.
- **Factory resonance:** every machine cycle adds resonance and builds up the machine's own heat. When a raid triggers, it converges on the hottest machine. Raiders attack that machine unless you get within 220 px of them.

## Graphics

Graphics are code-only, with no asset files. Gameplay spawns logic entities. `gfx.rs` notices them
(`Added<T>`) and attaches layered vector visuals as children:
- trees with canopy layers, faceted rocks, ore flecks, glowing crystals;
- rotor drones and armored crawlers;
- animated machines with status lamps;
- a player barrel that heats up with pressure.

HDR colors plus bloom make shots, cores and crystals glow. Effects are requested through the `Fx`
message: hit sparks, deflect chips, muzzle flashes, lockout steam, explosion shockwaves and debris,
projectile trails, hit pulses and camera shake.

## Not yet built

Physical belt conveyors (links are abstract), power networks beyond per-machine fuel, and outposts
far from base needing defensive structures. There are also no sound or art assets yet.
