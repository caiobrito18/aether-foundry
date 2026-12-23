//! Squared-grid internal manifold and its compiler.
//!
//! [`evaluate_grid`] runs only when a [`ChassisGrid`] changes and bakes a flat
//! [`CompiledTool`]. Firing (handheld or machine) replays the baked shots and
//! never traverses the grid.
//!
//! ## Routing rules
//! * Step-synchronous: every packet advances one cell per step.
//! * **Convergence:** packets entering the same `(x, y, travel direction)` on the
//!   same step merge: forces sum, pressures sum.
//! * **Bleed:** a packet that enters an empty cell, a `PowerCore`, leaves the
//!   grid, or exceeds `max_hops = width * height * 2` dumps all of its pressure
//!   into `bleed_pressure`.
//! * Deterministic: arrivals resolve in (row, column, direction) order.

use std::collections::BTreeMap;

use bevy::ecs::component::Component;

use super::delivery::DeliverySpec;
use super::force::ForceVector;
use super::frame::FrameKind;

/// Grid directions. Grid space is x to the right, y downward (row-major, like the UI).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CardinalDir {
    North,
    East,
    South,
    West,
}

impl CardinalDir {
    pub const ALL: [CardinalDir; 4] = [
        CardinalDir::North,
        CardinalDir::East,
        CardinalDir::South,
        CardinalDir::West,
    ];

    pub fn delta(self) -> (i32, i32) {
        match self {
            CardinalDir::North => (0, -1),
            CardinalDir::East => (1, 0),
            CardinalDir::South => (0, 1),
            CardinalDir::West => (-1, 0),
        }
    }

    pub fn cw(self) -> Self {
        match self {
            CardinalDir::North => CardinalDir::East,
            CardinalDir::East => CardinalDir::South,
            CardinalDir::South => CardinalDir::West,
            CardinalDir::West => CardinalDir::North,
        }
    }

    pub fn ccw(self) -> Self {
        self.cw().cw().cw()
    }

    pub fn arrow(self) -> &'static str {
        match self {
            CardinalDir::North => "^",
            CardinalDir::East => ">",
            CardinalDir::South => "v",
            CardinalDir::West => "<",
        }
    }
}

/// How a muzzle turns a packet into a physical output.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MuzzleKind {
    /// Short-range continuous beam (hitscan).
    ArcWelder,
    /// Swept (CCD) projectile.
    KineticLauncher,
}

/// The eight module types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ModuleKind {
    PowerCore,
    Conduit,
    TSplitter,
    ThermalValve,
    KineticAmp,
    ChemOverclocker,
    RegulatorValve,
    /// Adds an area blast on impact.
    BlastCharge,
    /// Hit jumps to the nearest other target.
    ChainCoil,
    /// Shots bounce off terrain and deflecting targets.
    RicochetPlate,
    /// Shot bursts into child projectiles on impact.
    FragmentHead,
    MuzzleEmitter(MuzzleKind),
}

impl ModuleKind {
    pub const ALL: [ModuleKind; 13] = [
        ModuleKind::PowerCore,
        ModuleKind::Conduit,
        ModuleKind::TSplitter,
        ModuleKind::ThermalValve,
        ModuleKind::KineticAmp,
        ModuleKind::ChemOverclocker,
        ModuleKind::RegulatorValve,
        ModuleKind::BlastCharge,
        ModuleKind::ChainCoil,
        ModuleKind::RicochetPlate,
        ModuleKind::FragmentHead,
        ModuleKind::MuzzleEmitter(MuzzleKind::ArcWelder),
        ModuleKind::MuzzleEmitter(MuzzleKind::KineticLauncher),
    ];

    pub fn name(self) -> &'static str {
        match self {
            ModuleKind::PowerCore => "Power Core",
            ModuleKind::Conduit => "Conduit",
            ModuleKind::TSplitter => "T-Splitter",
            ModuleKind::ThermalValve => "Thermal Valve",
            ModuleKind::KineticAmp => "Kinetic Amp",
            ModuleKind::ChemOverclocker => "Chem Overclocker",
            ModuleKind::RegulatorValve => "Regulator Valve",
            ModuleKind::BlastCharge => "Blast Charge",
            ModuleKind::ChainCoil => "Chain Coil",
            ModuleKind::RicochetPlate => "Ricochet Plate",
            ModuleKind::FragmentHead => "Fragment Head",
            ModuleKind::MuzzleEmitter(MuzzleKind::ArcWelder) => "Arc Welder",
            ModuleKind::MuzzleEmitter(MuzzleKind::KineticLauncher) => "Kinetic Launcher",
        }
    }

    /// Short label for grid cells.
    pub fn glyph(self) -> &'static str {
        match self {
            ModuleKind::PowerCore => "CORE",
            ModuleKind::Conduit => "COND",
            ModuleKind::TSplitter => "SPLT",
            ModuleKind::ThermalValve => "THRM",
            ModuleKind::KineticAmp => "KAMP",
            ModuleKind::ChemOverclocker => "CHEM",
            ModuleKind::RegulatorValve => "REGV",
            ModuleKind::BlastCharge => "BLST",
            ModuleKind::ChainCoil => "CHAN",
            ModuleKind::RicochetPlate => "RICO",
            ModuleKind::FragmentHead => "FRAG",
            ModuleKind::MuzzleEmitter(MuzzleKind::ArcWelder) => "WELD",
            ModuleKind::MuzzleEmitter(MuzzleKind::KineticLauncher) => "LNCH",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Module {
    pub kind: ModuleKind,
    pub facing: CardinalDir,
}

impl Module {
    pub const fn new(kind: ModuleKind, facing: CardinalDir) -> Self {
        Self { kind, facing }
    }
}

// ---- Module constants (spec) ------------------------------------------------

pub const CORE_FORCE: ForceVector = ForceVector::new(15.0, 20.0, 10.0, 5.0);
pub const CORE_PRESSURE: f32 = 10.0;
pub const CONDUIT_PRESSURE: f32 = 2.0;
pub const SPLIT_FORCE: f32 = 0.65;
pub const SPLIT_PRESSURE_MULT: f32 = 0.6;
pub const SPLIT_PRESSURE_ADD: f32 = 8.0;
pub const THERMAL_VALVE_ADD: f32 = 35.0;
pub const KINETIC_AMP_ADD: f32 = 40.0;
pub const OVERCLOCK_FORCE: f32 = 2.0;
pub const OVERCLOCK_PRESSURE: f32 = 2.5;
pub const REGULATOR_CLAMP: f32 = 75.0;
pub const REGULATOR_RELIEF: f32 = 15.0;
pub const REGULATOR_MIN_PRESSURE: f32 = 2.0;

// Delivery modules: each adds behaviour plus a flat pressure tax, so stacking
// chain + split + blast on a regulated frame trips a lockout unless regulated.
pub const BLAST_RADIUS_ADD_M: f32 = 2.5;
pub const BLAST_FALLOFF: f32 = 0.5;
pub const BLAST_PRESSURE: f32 = 6.0;
pub const CHAIN_RANGE_M: f32 = 8.0;
pub const CHAIN_PRESSURE: f32 = 5.0;
pub const RICOCHET_ADD: u8 = 2;
pub const RICOCHET_PRESSURE: f32 = 3.0;
pub const FRAGMENT_ADD: u8 = 3;
pub const FRAGMENT_SPREAD_RAD: f32 = 0.9;
pub const FRAGMENT_PRESSURE: f32 = 7.0;

/// A frame's internal grid. Its dimensions come from the frame archetype.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct ChassisGrid {
    pub frame: FrameKind,
    pub width: i32,
    pub height: i32,
    cells: Vec<Option<Module>>,
}

impl ChassisGrid {
    pub fn new(frame: FrameKind) -> Self {
        let spec = frame.spec();
        Self {
            frame,
            width: spec.width,
            height: spec.height,
            cells: vec![None; (spec.width * spec.height) as usize],
        }
    }

    pub fn in_bounds(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && x < self.width && y < self.height
    }

    pub fn get(&self, x: i32, y: i32) -> Option<Module> {
        if self.in_bounds(x, y) {
            self.cells[(y * self.width + x) as usize]
        } else {
            None
        }
    }

    /// Place (or clear with `None`) a module; returns what was there.
    pub fn set(&mut self, x: i32, y: i32, module: Option<Module>) -> Option<Module> {
        assert!(
            self.in_bounds(x, y),
            "({x},{y}) outside {}x{}",
            self.width,
            self.height
        );
        let i = (y * self.width + x) as usize;
        std::mem::replace(&mut self.cells[i], module)
    }

    /// Builder-style placement for presets and tests.
    pub fn with(mut self, x: i32, y: i32, kind: ModuleKind, facing: CardinalDir) -> Self {
        self.set(x, y, Some(Module::new(kind, facing)));
        self
    }

    pub fn rotate_cw(&mut self, x: i32, y: i32) {
        if self.in_bounds(x, y)
            && let Some(m) = &mut self.cells[(y * self.width + x) as usize]
        {
            m.facing = m.facing.cw();
        }
    }

    pub fn max_hops(&self) -> u32 {
        (self.width * self.height * 2) as u32
    }

    /// Occupied cells in row-major order.
    pub fn modules(&self) -> impl Iterator<Item = ((i32, i32), Module)> + '_ {
        self.cells
            .iter()
            .enumerate()
            .filter_map(|(i, m)| m.map(|m| (((i as i32) % self.width, (i as i32) / self.width), m)))
    }

    pub fn is_empty(&self) -> bool {
        self.cells.iter().all(Option::is_none)
    }
}

/// One physical output baked from a muzzle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompiledShot {
    pub muzzle: MuzzleKind,
    pub force: ForceVector,
    pub pressure: f32,
    pub cell: (i32, i32),
    /// Spatial behaviour baked at compile time (AoE, chain, ricochet, split).
    pub delivery: DeliverySpec,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BleedCause {
    EmptyCell,
    PowerCore,
    OutOfBounds,
    HopLimit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BleedEvent {
    pub cell: (i32, i32),
    pub cause: BleedCause,
    pub pressure: f32,
}

/// One cell-to-cell hop, kept for the live packet-trace telemetry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceHop {
    pub step: u32,
    pub from: (i32, i32),
    pub to: (i32, i32),
    pub force: f32,
    pub pressure: f32,
}

/// Flat, pre-baked result of pulling the trigger on a grid.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct CompiledTool {
    pub shots: Vec<CompiledShot>,
    /// `max(0, shot pressure + bleed_pressure - frame dissipation)` per trigger pull.
    pub net_chassis_damage: f32,
    pub bleed_pressure: f32,
    // Diagnostics for the workbench (not needed to fire):
    pub bleeds: Vec<BleedEvent>,
    pub convergences: Vec<(i32, i32)>,
    pub trace: Vec<TraceHop>,
}

impl CompiledTool {
    pub fn shot_pressure(&self) -> f32 {
        self.shots.iter().map(|s| s.pressure).sum::<f32>() + 0.0 // +0.0 avoids "-0"
    }

    pub fn total_force(&self) -> ForceVector {
        self.shots
            .iter()
            .fold(ForceVector::ZERO, |acc, s| acc + s.force)
    }

    /// The strongest single shot: what one target feels from one hit.
    pub fn peak_shot(&self) -> Option<&CompiledShot> {
        self.shots
            .iter()
            .max_by(|a, b| a.force.total().total_cmp(&b.force.total()))
    }
}

#[derive(Clone, Copy, Debug)]
struct Packet {
    pos: (i32, i32),
    dir: CardinalDir,
    force: ForceVector,
    pressure: f32,
    hops: u32,
    delivery: DeliverySpec,
}

/// Compile a grid into its flat firing profile.
pub fn evaluate_grid(grid: &ChassisGrid) -> CompiledTool {
    let mut out = CompiledTool::default();
    let max_hops = grid.max_hops();

    let mut live: Vec<Packet> = grid
        .modules()
        .filter(|(_, m)| m.kind == ModuleKind::PowerCore)
        .map(|(pos, m)| Packet {
            pos,
            dir: m.facing,
            force: CORE_FORCE,
            pressure: CORE_PRESSURE,
            hops: 0,
            delivery: DeliverySpec::default(),
        })
        .collect();

    let mut step = 0;
    while !live.is_empty() {
        step += 1;

        // Advance; merge same-step arrivals into the same (cell, direction).
        let mut arrivals: BTreeMap<(i32, i32, CardinalDir), Packet> = BTreeMap::new();
        for p in live.drain(..) {
            let (dx, dy) = p.dir.delta();
            let to = (p.pos.0 + dx, p.pos.1 + dy);
            out.trace.push(TraceHop {
                step,
                from: p.pos,
                to,
                force: p.force.total(),
                pressure: p.pressure,
            });
            let moved = Packet {
                pos: to,
                hops: p.hops + 1,
                ..p
            };
            arrivals
                .entry((to.1, to.0, p.dir))
                .and_modify(|acc| {
                    acc.force += moved.force;
                    acc.pressure += moved.pressure;
                    acc.hops = acc.hops.max(moved.hops);
                    acc.delivery = acc.delivery.merge(moved.delivery);
                    if !out.convergences.contains(&to) {
                        out.convergences.push(to);
                    }
                })
                .or_insert(moved);
        }

        for (_, mut p) in arrivals {
            let bleed = |out: &mut CompiledTool, p: &Packet, cause| {
                out.bleed_pressure += p.pressure;
                out.bleeds.push(BleedEvent {
                    cell: p.pos,
                    cause,
                    pressure: p.pressure,
                });
            };
            if p.hops > max_hops {
                bleed(&mut out, &p, BleedCause::HopLimit);
                continue;
            }
            if !grid.in_bounds(p.pos.0, p.pos.1) {
                bleed(&mut out, &p, BleedCause::OutOfBounds);
                continue;
            }
            let Some(module) = grid.get(p.pos.0, p.pos.1) else {
                bleed(&mut out, &p, BleedCause::EmptyCell);
                continue;
            };
            match module.kind {
                ModuleKind::PowerCore => bleed(&mut out, &p, BleedCause::PowerCore),
                ModuleKind::Conduit => {
                    p.pressure += CONDUIT_PRESSURE;
                    p.dir = module.facing;
                    live.push(p);
                }
                ModuleKind::TSplitter => {
                    let force = p.force * SPLIT_FORCE;
                    let pressure = p.pressure * SPLIT_PRESSURE_MULT + SPLIT_PRESSURE_ADD;
                    for dir in [p.dir.ccw(), p.dir.cw()] {
                        live.push(Packet {
                            dir,
                            force,
                            pressure,
                            ..p
                        });
                    }
                }
                ModuleKind::ThermalValve => {
                    p.force.thermal += THERMAL_VALVE_ADD;
                    p.pressure = p.pressure * 1.3 + 5.0;
                    p.dir = module.facing;
                    live.push(p);
                }
                ModuleKind::KineticAmp => {
                    p.force.kinetic += KINETIC_AMP_ADD;
                    p.pressure = p.pressure * 1.35 + 6.0;
                    p.dir = module.facing;
                    live.push(p);
                }
                ModuleKind::ChemOverclocker => {
                    p.force = p.force * OVERCLOCK_FORCE;
                    p.pressure *= OVERCLOCK_PRESSURE;
                    p.dir = module.facing;
                    live.push(p);
                }
                ModuleKind::RegulatorValve => {
                    p.force = p.force.clamp_each(REGULATOR_CLAMP);
                    p.pressure = (p.pressure - REGULATOR_RELIEF).max(REGULATOR_MIN_PRESSURE);
                    p.dir = module.facing;
                    live.push(p);
                }
                ModuleKind::BlastCharge => {
                    p.delivery.blast_radius += BLAST_RADIUS_ADD_M;
                    p.delivery.aoe_falloff = BLAST_FALLOFF;
                    p.delivery = p.delivery.clamped();
                    p.pressure += BLAST_PRESSURE;
                    p.dir = module.facing;
                    live.push(p);
                }
                ModuleKind::ChainCoil => {
                    p.delivery.chains = p.delivery.chains.saturating_add(1);
                    p.delivery.chain_range = p.delivery.chain_range.max(CHAIN_RANGE_M);
                    p.delivery = p.delivery.clamped();
                    p.pressure += CHAIN_PRESSURE;
                    p.dir = module.facing;
                    live.push(p);
                }
                ModuleKind::RicochetPlate => {
                    p.delivery.ricochets = p.delivery.ricochets.saturating_add(RICOCHET_ADD);
                    p.delivery = p.delivery.clamped();
                    p.pressure += RICOCHET_PRESSURE;
                    p.dir = module.facing;
                    live.push(p);
                }
                ModuleKind::FragmentHead => {
                    p.delivery.split_on_impact =
                        p.delivery.split_on_impact.saturating_add(FRAGMENT_ADD);
                    p.delivery.split_angle_rad =
                        p.delivery.split_angle_rad.max(FRAGMENT_SPREAD_RAD);
                    p.delivery = p.delivery.clamped();
                    p.pressure += FRAGMENT_PRESSURE;
                    p.dir = module.facing;
                    live.push(p);
                }
                ModuleKind::MuzzleEmitter(muzzle) => out.shots.push(CompiledShot {
                    muzzle,
                    force: p.force,
                    pressure: p.pressure,
                    cell: p.pos,
                    delivery: p.delivery,
                }),
            }
        }
    }

    let dissipation = grid.frame.spec().dissipation;
    out.net_chassis_damage = (out.shot_pressure() + out.bleed_pressure - dissipation).max(0.0);
    out
}

#[cfg(test)]
mod tests {
    use super::CardinalDir::*;
    use super::*;
    use crate::core::frame::FrameKind;

    const WELD: ModuleKind = ModuleKind::MuzzleEmitter(MuzzleKind::ArcWelder);
    const LNCH: ModuleKind = ModuleKind::MuzzleEmitter(MuzzleKind::KineticLauncher);

    fn reg() -> ChassisGrid {
        ChassisGrid::new(FrameKind::Regulated)
    }

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn straight_line_core_valve_muzzle() {
        let g = reg()
            .with(0, 1, ModuleKind::PowerCore, East)
            .with(1, 1, ModuleKind::ThermalValve, East)
            .with(2, 1, WELD, East);
        let t = evaluate_grid(&g);
        assert_eq!(t.shots.len(), 1);
        assert_eq!(t.shots[0].force, ForceVector::new(50.0, 20.0, 10.0, 5.0));
        assert!(approx(t.shots[0].pressure, 18.0));
        assert_eq!(t.bleed_pressure, 0.0);
        assert_eq!(t.net_chassis_damage, 0.0, "18 pressure < 35 dissipation");
    }

    /// Spec test 1: ThermalValve before vs after a TSplitter.
    #[test]
    fn order_of_operations_valve_before_vs_after_splitter() {
        // Before: Core -> Valve -> Split -> two welders (N and S of the splitter).
        let before = ChassisGrid::new(FrameKind::Volatile)
            .with(0, 1, ModuleKind::PowerCore, East)
            .with(1, 1, ModuleKind::ThermalValve, East)
            .with(2, 1, ModuleKind::TSplitter, East)
            .with(2, 0, WELD, North)
            .with(2, 2, WELD, South);
        // After: Core -> Split -> a Valve on each branch -> welders.
        let after = ChassisGrid::new(FrameKind::Volatile)
            .with(0, 1, ModuleKind::PowerCore, East)
            .with(1, 1, ModuleKind::TSplitter, East)
            .with(1, 0, ModuleKind::ThermalValve, East)
            .with(2, 0, WELD, East)
            .with(1, 2, ModuleKind::ThermalValve, East)
            .with(2, 2, WELD, East);
        let b = evaluate_grid(&before);
        let a = evaluate_grid(&after);
        assert_eq!((b.shots.len(), a.shots.len()), (2, 2));
        // Before: thermal (15+35)*0.65 = 32.5, pressure 18*0.6+8 = 18.8 per branch.
        assert!(approx(b.shots[0].force.thermal, 32.5));
        assert!(approx(b.shots[0].pressure, 18.8));
        // After: thermal 15*0.65+35 = 44.75, pressure (10*0.6+8)*1.3+5 = 23.2 per branch.
        assert!(approx(a.shots[0].force.thermal, 44.75));
        assert!(approx(a.shots[0].pressure, 23.2));
        assert!(a.total_force().thermal > b.total_force().thermal);
        assert!(
            a.shot_pressure() > b.shot_pressure(),
            "two valves cost more pressure"
        );
    }

    /// Spec test 2: packets entering the same (x, y, facing) on the same step merge.
    #[test]
    fn simultaneous_convergence_sums_forces_and_pressures() {
        //   CORE(0,0)v  .
        //   CHEM(0,1)>  SPLT(1,1)  -> N:(1,0) KAMP> (2,0) COND v
        //                          -> S:(1,2) THRM> (2,2) COND ^
        //   both enter (2,1) CHEM> on the same step from opposite sides,
        //   get redirected East, and arrive together at (3,1) -> merge.
        let g = ChassisGrid::new(FrameKind::Volatile)
            .with(0, 0, ModuleKind::PowerCore, South)
            .with(0, 1, ModuleKind::ChemOverclocker, East)
            .with(1, 1, ModuleKind::TSplitter, East)
            .with(1, 0, ModuleKind::KineticAmp, East)
            .with(2, 0, ModuleKind::Conduit, South)
            .with(1, 2, ModuleKind::ThermalValve, East)
            .with(2, 2, ModuleKind::Conduit, North)
            .with(2, 1, ModuleKind::ChemOverclocker, East)
            .with(3, 1, LNCH, East);
        let t = evaluate_grid(&g);
        assert_eq!(t.convergences, vec![(3, 1)]);
        assert_eq!(t.shots.len(), 1, "merged into one shot");
        let s = t.shots[0];
        // Branch N: (19.5, 26+40, 13, 6.5)*2 = (39, 132, 26, 13)
        // Branch S: (19.5+35, 26, 13, 6.5)*2 = (109, 52, 26, 13)
        assert_eq!(s.force, ForceVector::new(148.0, 184.0, 52.0, 26.0));
        // Pressures: N ((23*1.35+6)+2)*2.5 = 97.625 ; S ((23*1.3+5)+2)*2.5 = 92.25 ; sum.
        assert!(approx(s.pressure, 97.625 + 92.25));
        assert!(approx(t.net_chassis_damage, 97.625 + 92.25 - 10.0));
    }

    #[test]
    fn opposite_directions_do_not_merge() {
        // Two cores fire into the same cell from opposite sides: different travel
        // directions, so they stay separate packets.
        let g = reg()
            .with(0, 0, ModuleKind::PowerCore, East)
            .with(1, 0, WELD, East)
            .with(2, 0, ModuleKind::PowerCore, West);
        let t = evaluate_grid(&g);
        assert!(t.convergences.is_empty());
        assert_eq!(t.shots.len(), 2);
    }

    /// Spec test 3: infinite loops terminate at max_hops and bleed everything left.
    #[test]
    fn infinite_loop_terminates_at_max_hops_and_bleeds() {
        let g = reg()
            .with(0, 0, ModuleKind::PowerCore, East)
            .with(1, 0, ModuleKind::Conduit, East)
            .with(2, 0, ModuleKind::Conduit, West);
        let t = evaluate_grid(&g);
        assert!(t.shots.is_empty());
        assert_eq!(t.bleeds.len(), 1);
        assert_eq!(t.bleeds[0].cause, BleedCause::HopLimit);
        // Hops 1..=18 each pass a conduit (+2); hop 19 exceeds max_hops (18).
        assert_eq!(g.max_hops(), 18);
        assert!(approx(t.bleed_pressure, CORE_PRESSURE + 2.0 * 18.0));
        assert!(approx(t.net_chassis_damage, 46.0 - 35.0));
    }

    #[test]
    fn bleed_on_empty_core_and_out_of_bounds() {
        let empty = evaluate_grid(&reg().with(0, 0, ModuleKind::PowerCore, East));
        assert_eq!(empty.bleeds[0].cause, BleedCause::EmptyCell);
        assert_eq!(empty.bleed_pressure, 10.0);

        let oob = evaluate_grid(&reg().with(0, 0, ModuleKind::PowerCore, North));
        assert_eq!(oob.bleeds[0].cause, BleedCause::OutOfBounds);

        let core = evaluate_grid(&reg().with(0, 0, ModuleKind::PowerCore, East).with(
            1,
            0,
            ModuleKind::PowerCore,
            West,
        ));
        assert_eq!(core.bleeds.len(), 2);
        assert!(core.bleeds.iter().all(|b| b.cause == BleedCause::PowerCore));
        assert_eq!(core.bleed_pressure, 20.0);
    }

    /// Spec test 4: RegulatorValve clamps, ChemOverclocker amplifies.
    #[test]
    fn regulator_clamps_vs_overclocker_amplifies() {
        // Core -> Chem -> Chem -> Muzzle: (60, 80, 40, 20), pressure 62.5
        let hot = reg()
            .with(0, 0, ModuleKind::PowerCore, East)
            .with(1, 0, ModuleKind::ChemOverclocker, East)
            .with(2, 0, ModuleKind::ChemOverclocker, South)
            .with(2, 1, WELD, South);
        let h = evaluate_grid(&hot);
        assert_eq!(h.shots[0].force, ForceVector::new(60.0, 80.0, 40.0, 20.0));
        assert!(approx(h.shots[0].pressure, 62.5));

        // Same, with a Regulator before the muzzle: kinetic clamped to 75, -15 pressure.
        let tamed = hot
            .clone()
            .with(2, 1, ModuleKind::RegulatorValve, South)
            .with(2, 2, WELD, South);
        let r = evaluate_grid(&tamed);
        assert_eq!(r.shots[0].force, ForceVector::new(60.0, 75.0, 40.0, 20.0));
        assert!(approx(r.shots[0].pressure, 47.5));

        // Regulator pressure floor is 2.
        let floor = reg()
            .with(0, 0, ModuleKind::PowerCore, East)
            .with(1, 0, ModuleKind::RegulatorValve, East)
            .with(2, 0, WELD, East);
        assert_eq!(
            evaluate_grid(&floor).shots[0].pressure,
            REGULATOR_MIN_PRESSURE
        );
    }

    #[test]
    fn splitter_branches_perpendicular_to_travel() {
        // Travelling East into the splitter: CCW = North, CW = South.
        let g = reg()
            .with(0, 1, ModuleKind::PowerCore, East)
            .with(1, 1, ModuleKind::TSplitter, West) // splitter facing is irrelevant
            .with(1, 0, WELD, North)
            .with(1, 2, LNCH, South);
        let t = evaluate_grid(&g);
        assert_eq!(t.shots.len(), 2);
        assert_eq!(t.shots[0].cell, (1, 0), "row-major: north branch first");
        assert_eq!(t.shots[0].muzzle, MuzzleKind::ArcWelder);
        assert_eq!(t.shots[1].muzzle, MuzzleKind::KineticLauncher);
        assert_eq!(t.shots[0].force, CORE_FORCE * SPLIT_FORCE);
        assert!(approx(t.shots[0].pressure, 14.0));
    }

    #[test]
    fn delivery_modules_bake_onto_the_shot_and_tax_pressure() {
        let g = ChassisGrid::new(FrameKind::Volatile)
            .with(0, 0, ModuleKind::PowerCore, East)
            .with(1, 0, ModuleKind::BlastCharge, East)
            .with(2, 0, ModuleKind::ChainCoil, East)
            .with(3, 0, ModuleKind::RicochetPlate, South)
            .with(3, 1, ModuleKind::FragmentHead, South)
            .with(3, 2, LNCH, South);
        let t = evaluate_grid(&g);
        let d = t.shots[0].delivery;
        assert_eq!(d.blast_radius, BLAST_RADIUS_ADD_M);
        assert_eq!(
            (d.chains, d.ricochets, d.split_on_impact, d.generation),
            (1, RICOCHET_ADD, FRAGMENT_ADD, 0)
        );
        assert_eq!(d.chain_range, CHAIN_RANGE_M);
        assert!(approx(
            t.shots[0].pressure,
            CORE_PRESSURE + BLAST_PRESSURE + CHAIN_PRESSURE + RICOCHET_PRESSURE + FRAGMENT_PRESSURE
        ));
        // Force is untouched by delivery modules.
        assert_eq!(t.shots[0].force, CORE_FORCE);
    }

    #[test]
    fn chain_split_blast_bomb_locks_out_a_regulated_frame_unless_regulated() {
        let bomb = reg()
            .with(0, 0, ModuleKind::PowerCore, East)
            .with(1, 0, ModuleKind::ChainCoil, East)
            .with(2, 0, ModuleKind::FragmentHead, South)
            .with(2, 1, ModuleKind::BlastCharge, West)
            .with(1, 1, ModuleKind::KineticAmp, West)
            .with(0, 1, WELD, West);
        let t = evaluate_grid(&bomb);
        assert!(
            t.net_chassis_damage > 0.0,
            "unregulated bomb must risk lockout: {}",
            t.net_chassis_damage
        );
        let tamed = bomb
            .clone()
            .with(0, 1, ModuleKind::RegulatorValve, South)
            .with(0, 2, WELD, South);
        let r = evaluate_grid(&tamed);
        assert_eq!(r.net_chassis_damage, 0.0);
        assert!(
            !r.shots[0].delivery.is_plain(),
            "regulator keeps delivery behaviour"
        );
    }

    #[test]
    fn splitter_copies_delivery_and_convergence_merges_it() {
        // Two cores, each through a ChainCoil, converge into one shot: chains sum.
        let g = reg()
            .with(0, 0, ModuleKind::PowerCore, East)
            .with(1, 0, ModuleKind::ChainCoil, South)
            .with(2, 0, ModuleKind::PowerCore, West)
            .with(1, 1, LNCH, South);
        let t = evaluate_grid(&g);
        // Both packets enter (1,0) from opposite sides, get the coil, then merge in (1,1).
        assert_eq!(t.convergences, vec![(1, 1)]);
        assert_eq!(t.shots[0].delivery.chains, 2);
        let split = reg()
            .with(0, 1, ModuleKind::PowerCore, East)
            .with(1, 1, ModuleKind::BlastCharge, East)
            .with(2, 1, ModuleKind::TSplitter, East)
            .with(2, 0, LNCH, North)
            .with(2, 2, LNCH, South);
        let ts = evaluate_grid(&split);
        assert!(
            ts.shots
                .iter()
                .all(|s| s.delivery.blast_radius == BLAST_RADIUS_ADD_M)
        );
    }

    #[test]
    fn compile_is_deterministic() {
        let g = ChassisGrid::new(FrameKind::Volatile)
            .with(0, 0, ModuleKind::PowerCore, South)
            .with(0, 1, ModuleKind::TSplitter, South)
            .with(1, 1, WELD, East);
        assert_eq!(evaluate_grid(&g), evaluate_grid(&g));
    }

    #[test]
    fn empty_grid_compiles_to_nothing() {
        let t = evaluate_grid(&reg());
        assert!(t.shots.is_empty());
        assert_eq!((t.bleed_pressure, t.net_chassis_damage), (0.0, 0.0));
    }
}
