//! Squared-grid chassis & packet routing (GDD §4).
//!
//! A chassis is a W×H grid of tiles. Editing the grid recompiles it into a
//! [`CompiledGrid`]: one flat [`FiringProfile`] per trigger. Firing never
//! traverses the grid — it just replays the precomputed emissions.
//!
//! ## Routing semantics
//! * Simulation is **step-synchronous**: every packet advances one cell per step.
//! * Packets entering the same cell *with the same direction* on the same step
//!   **converge**: forces sum, pressures compound (see [`CONVERGENCE_COMPOUND`]).
//! * Packets that hit an empty cell, the chassis wall, a core, or exceed
//!   `max_hops = W×H×2` dump their remaining pressure as **bleed damage**.
//! * Processing order is fully deterministic (sorted by row, column, direction).

use std::collections::BTreeMap;

use crate::force::{Channel, ForceVector};

/// Grid direction. Grid space is x→right, y→down (row-major, like the UI).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Dir {
    N,
    E,
    S,
    W,
}

impl Dir {
    pub const ALL: [Dir; 4] = [Dir::N, Dir::E, Dir::S, Dir::W];

    pub fn delta(self) -> (i32, i32) {
        match self {
            Dir::N => (0, -1),
            Dir::E => (1, 0),
            Dir::S => (0, 1),
            Dir::W => (-1, 0),
        }
    }

    pub fn cw(self) -> Dir {
        match self {
            Dir::N => Dir::E,
            Dir::E => Dir::S,
            Dir::S => Dir::W,
            Dir::W => Dir::N,
        }
    }

    pub fn ccw(self) -> Dir {
        self.cw().cw().cw()
    }

    pub fn arrow(self) -> char {
        match self {
            Dir::N => '^',
            Dir::E => '>',
            Dir::S => 'v',
            Dir::W => '<',
        }
    }
}

/// Which trigger was pulled. Only matters at [`TileKind::DualTrigger`] tiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Trigger {
    /// Path A — regulated harvesting.
    Primary,
    /// Path B — unthrottled combat overdrive.
    Secondary,
}

/// Power core variants (sources).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CoreKind {
    Scrap,
    Aether,
    Chem,
}

impl CoreKind {
    pub fn base_packet(self) -> (ForceVector, f32) {
        match self {
            CoreKind::Scrap => (ForceVector::new(14.0, 0.0, 0.0, 0.0), 6.0),
            CoreKind::Aether => (ForceVector::new(22.0, 10.0, 0.0, 0.0), 10.0),
            CoreKind::Chem => (ForceVector::new(0.0, 34.0, 0.0, 4.0), 16.0),
        }
    }
}

/// Active pass-through modifiers: mutate the packet *and* forward it along
/// their own facing (no "turn tax" cells).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Modifier {
    /// +Thermal.
    ThermalValve,
    /// ×1.6 Kinetic, +10 Kinetic.
    KineticAmp,
    /// +Severing.
    SeveringEdge,
    /// +Concussive.
    ConcussiveCoil,
    /// ×2 all force, ×2.5 pressure. Melts boulders, redlines frames.
    ChemOverclocker,
    /// ×0.4 pressure and clamps total force to [`REGULATOR_FORCE_CAP`] —
    /// keeps harvesting shots inside a node's yield window.
    RegulatorValve,
    /// ×1.5 range and +25° spread (with a splitter: a scattergun).
    RangeLens,
    /// Pure pass-through elbow: redirects with no change.
    Conduit,
}

pub const REGULATOR_FORCE_CAP: f32 = 120.0;

impl Modifier {
    pub fn apply(self, p: &mut PacketState) {
        match self {
            Modifier::ThermalValve => {
                p.force.thermal += 25.0;
                p.pressure += 4.0;
            }
            Modifier::KineticAmp => {
                p.force.kinetic = p.force.kinetic * 1.6 + 10.0;
                p.pressure += 3.0;
            }
            Modifier::SeveringEdge => {
                p.force.severing += 22.0;
                p.pressure += 2.0;
            }
            Modifier::ConcussiveCoil => {
                p.force.concussive += 28.0;
                p.pressure += 5.0;
            }
            Modifier::ChemOverclocker => {
                p.force = p.force * 2.0;
                p.pressure = p.pressure * 2.5 + 5.0;
            }
            Modifier::RegulatorValve => {
                p.pressure *= 0.4;
                let total = p.force.total();
                if total > REGULATOR_FORCE_CAP {
                    p.force = p.force * (REGULATOR_FORCE_CAP / total);
                }
            }
            Modifier::RangeLens => {
                p.range *= 1.5;
                p.spread_deg += 25.0;
                p.pressure += 1.0;
            }
            Modifier::Conduit => {}
        }
    }
}

/// What a muzzle turns arriving packets into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EmitterKind {
    /// Fast straight projectile.
    Bolt,
    /// Spinning saw disc that ricochets off walls.
    Disc,
    /// Short-range torch cone (welder / flamethrower).
    Torch,
    /// Very short heavy impulse with knockback (pneumatic ram).
    Ram,
}

/// Tile behaviour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TileKind {
    Core(CoreKind),
    Modifier(Modifier),
    /// Splits into the two directions perpendicular to entry, 65% force each.
    Splitter,
    /// Primary → facing; Secondary → facing rotated clockwise.
    DualTrigger,
    Emitter(EmitterKind),
}

/// The physical parts a player owns. A tile is just a part with a facing,
/// so the same part works in a rifle and in a smelter (GDD §5).
pub type Part = TileKind;

impl TileKind {
    pub fn name(&self) -> &'static str {
        match self {
            TileKind::Core(CoreKind::Scrap) => "Scrap Core",
            TileKind::Core(CoreKind::Aether) => "Aether Core",
            TileKind::Core(CoreKind::Chem) => "Chem Core",
            TileKind::Modifier(Modifier::ThermalValve) => "Thermal Valve",
            TileKind::Modifier(Modifier::KineticAmp) => "Kinetic Amp",
            TileKind::Modifier(Modifier::SeveringEdge) => "Severing Edge",
            TileKind::Modifier(Modifier::ConcussiveCoil) => "Concussive Coil",
            TileKind::Modifier(Modifier::ChemOverclocker) => "Chem Overclocker",
            TileKind::Modifier(Modifier::RegulatorValve) => "Regulator Valve",
            TileKind::Modifier(Modifier::RangeLens) => "Range Lens",
            TileKind::Modifier(Modifier::Conduit) => "Conduit",
            TileKind::Splitter => "T-Splitter",
            TileKind::DualTrigger => "Dual-Trigger Switch",
            TileKind::Emitter(EmitterKind::Bolt) => "Bolt Muzzle",
            TileKind::Emitter(EmitterKind::Disc) => "Saw Muzzle",
            TileKind::Emitter(EmitterKind::Torch) => "Torch Nozzle",
            TileKind::Emitter(EmitterKind::Ram) => "Ram Head",
        }
    }

    /// Two-letter glyph for compact grid rendering.
    pub fn glyph(&self) -> &'static str {
        match self {
            TileKind::Core(CoreKind::Scrap) => "Cs",
            TileKind::Core(CoreKind::Aether) => "Ca",
            TileKind::Core(CoreKind::Chem) => "Cc",
            TileKind::Modifier(Modifier::ThermalValve) => "Th",
            TileKind::Modifier(Modifier::KineticAmp) => "Ki",
            TileKind::Modifier(Modifier::SeveringEdge) => "Sv",
            TileKind::Modifier(Modifier::ConcussiveCoil) => "Co",
            TileKind::Modifier(Modifier::ChemOverclocker) => "OC",
            TileKind::Modifier(Modifier::RegulatorValve) => "Rg",
            TileKind::Modifier(Modifier::RangeLens) => "Ln",
            TileKind::Modifier(Modifier::Conduit) => "--",
            TileKind::Splitter => "T",
            TileKind::DualTrigger => "DT",
            TileKind::Emitter(EmitterKind::Bolt) => "MB",
            TileKind::Emitter(EmitterKind::Disc) => "MS",
            TileKind::Emitter(EmitterKind::Torch) => "MT",
            TileKind::Emitter(EmitterKind::Ram) => "MR",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Tile {
    pub kind: TileKind,
    pub facing: Dir,
    /// Replicator-printed clone (GDD §5 Blueprint Synthesis). Routes exactly
    /// like the original, but never survives a detonation.
    pub synthetic: bool,
}

impl Tile {
    pub fn new(kind: TileKind, facing: Dir) -> Self {
        Self { kind, facing, synthetic: false }
    }

    pub fn synthetic(kind: TileKind, facing: Dir) -> Self {
        Self { kind, facing, synthetic: true }
    }
}

/// Mutable state of a packet in flight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PacketState {
    pub force: ForceVector,
    pub pressure: f32,
    pub range: f32,
    pub spread_deg: f32,
}

/// Convergent packets: pressure = (p₁ + p₂) × this.
pub const CONVERGENCE_COMPOUND: f32 = 1.25;
/// Force each splitter branch keeps.
pub const SPLIT_FACTOR: f32 = 0.65;

/// One physical output produced per trigger pull.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Emission {
    pub cell: (i32, i32),
    pub kind: EmitterKind,
    pub force: ForceVector,
    /// Pressure this emission loads onto the frame.
    pub pressure: f32,
    pub range: f32,
    pub spread_deg: f32,
}

/// Why a packet died without reaching a muzzle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BleedCause {
    EmptyCell,
    ChassisWall,
    BlockedByCore,
    HopLimit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BleedEvent {
    pub cell: (i32, i32),
    pub cause: BleedCause,
    pub pressure: f32,
}

/// One cell-to-cell hop, recorded for the live packet-trace telemetry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceHop {
    pub step: u32,
    pub from: (i32, i32),
    pub to: (i32, i32),
    pub force: f32,
    pub pressure: f32,
}

/// Flat, precomputed result of pulling one trigger.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FiringProfile {
    pub emissions: Vec<Emission>,
    pub bleeds: Vec<BleedEvent>,
    pub convergences: Vec<(i32, i32)>,
    pub trace: Vec<TraceHop>,
}

impl FiringProfile {
    /// Pressure loaded onto the frame by successful emissions.
    pub fn emitted_pressure(&self) -> f32 {
        self.emissions.iter().map(|e| e.pressure).sum::<f32>() + 0.0 // avoid -0.0
    }

    /// Pressure dumped straight into the chassis as bleed damage.
    pub fn bleed(&self) -> f32 {
        self.bleeds.iter().map(|b| b.pressure).sum::<f32>() + 0.0 // avoid -0.0
    }

    pub fn total_force(&self) -> ForceVector {
        self.emissions.iter().fold(ForceVector::ZERO, |a, e| a + e.force)
    }

    /// Strongest single emission, per channel summed — what a node "feels" from one hit.
    pub fn peak_hit(&self) -> ForceVector {
        self.emissions
            .iter()
            .map(|e| e.force)
            .max_by(|a, b| a.total().total_cmp(&b.total()))
            .unwrap_or(ForceVector::ZERO)
    }

    pub fn channel_total(&self, c: Channel) -> f32 {
        self.total_force().get(c)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompiledGrid {
    pub primary: FiringProfile,
    pub secondary: FiringProfile,
    pub has_dual_trigger: bool,
}

impl CompiledGrid {
    pub fn profile(&self, t: Trigger) -> &FiringProfile {
        match t {
            Trigger::Primary => &self.primary,
            Trigger::Secondary => &self.secondary,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChassisGrid {
    pub width: i32,
    pub height: i32,
    cells: Vec<Option<Tile>>,
}

impl ChassisGrid {
    pub fn new(width: i32, height: i32) -> Self {
        assert!(width > 0 && height > 0);
        Self { width, height, cells: vec![None; (width * height) as usize] }
    }

    pub fn in_bounds(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && x < self.width && y < self.height
    }

    fn idx(&self, x: i32, y: i32) -> usize {
        (y * self.width + x) as usize
    }

    pub fn get(&self, x: i32, y: i32) -> Option<Tile> {
        if self.in_bounds(x, y) { self.cells[self.idx(x, y)] } else { None }
    }

    /// Place (or clear with `None`) a tile; returns what was there.
    pub fn set(&mut self, x: i32, y: i32, tile: Option<Tile>) -> Option<Tile> {
        assert!(self.in_bounds(x, y), "({x},{y}) outside {}x{}", self.width, self.height);
        let i = self.idx(x, y);
        std::mem::replace(&mut self.cells[i], tile)
    }

    pub fn rotate_cw(&mut self, x: i32, y: i32) {
        if self.in_bounds(x, y) {
            let i = self.idx(x, y);
            if let Some(t) = &mut self.cells[i] {
                t.facing = t.facing.cw();
            }
        }
    }

    pub fn max_hops(&self) -> u32 {
        (self.width * self.height * 2) as u32
    }

    /// Iterate occupied cells in row-major order.
    pub fn tiles(&self) -> impl Iterator<Item = ((i32, i32), Tile)> + '_ {
        self.cells.iter().enumerate().filter_map(move |(i, t)| {
            t.map(|t| (((i as i32) % self.width, (i as i32) / self.width), t))
        })
    }

    pub fn compile(&self) -> CompiledGrid {
        CompiledGrid {
            primary: self.simulate(Trigger::Primary),
            secondary: self.simulate(Trigger::Secondary),
            has_dual_trigger: self.tiles().any(|(_, t)| t.kind == TileKind::DualTrigger),
        }
    }

    /// Step-synchronous deterministic packet simulation for one trigger.
    pub fn simulate(&self, trigger: Trigger) -> FiringProfile {
        #[derive(Clone, Copy)]
        struct Live {
            pos: (i32, i32),
            dir: Dir,
            state: PacketState,
            hops: u32,
        }

        let mut out = FiringProfile::default();
        let max_hops = self.max_hops();

        // Cores emit along their facing, in row-major order.
        let mut live: Vec<Live> = self
            .tiles()
            .filter_map(|(pos, t)| match t.kind {
                TileKind::Core(core) => {
                    let (force, pressure) = core.base_packet();
                    Some(Live {
                        pos,
                        dir: t.facing,
                        state: PacketState { force, pressure, range: 1.0, spread_deg: 0.0 },
                        hops: 0,
                    })
                }
                _ => None,
            })
            .collect();

        let mut step = 0u32;
        while !live.is_empty() {
            step += 1;

            // 1. Advance every packet; merge same (cell, direction) arrivals.
            //    BTreeMap key order = (row, col, dir) → deterministic processing.
            let mut arrivals: BTreeMap<(i32, i32, Dir), Live> = BTreeMap::new();
            for p in live.drain(..) {
                let (dx, dy) = p.dir.delta();
                let to = (p.pos.0 + dx, p.pos.1 + dy);
                out.trace.push(TraceHop {
                    step,
                    from: p.pos,
                    to,
                    force: p.state.force.total(),
                    pressure: p.state.pressure,
                });
                let moved = Live { pos: to, hops: p.hops + 1, ..p };
                arrivals
                    .entry((to.1, to.0, p.dir))
                    .and_modify(|acc| {
                        acc.state.force += moved.state.force;
                        acc.state.pressure =
                            (acc.state.pressure + moved.state.pressure) * CONVERGENCE_COMPOUND;
                        acc.state.range = acc.state.range.max(moved.state.range);
                        acc.state.spread_deg = acc.state.spread_deg.max(moved.state.spread_deg);
                        acc.hops = acc.hops.max(moved.hops);
                        if !out.convergences.contains(&to) {
                            out.convergences.push(to);
                        }
                    })
                    .or_insert(moved);
            }

            // 2. Resolve each arrival against the tile it entered.
            for (_, mut p) in arrivals {
                let bleed = |out: &mut FiringProfile, cause, p: &Live| {
                    out.bleeds.push(BleedEvent { cell: p.pos, cause, pressure: p.state.pressure });
                };

                if p.hops > max_hops {
                    bleed(&mut out, BleedCause::HopLimit, &p);
                    continue;
                }
                if !self.in_bounds(p.pos.0, p.pos.1) {
                    bleed(&mut out, BleedCause::ChassisWall, &p);
                    continue;
                }
                let Some(tile) = self.get(p.pos.0, p.pos.1) else {
                    bleed(&mut out, BleedCause::EmptyCell, &p);
                    continue;
                };

                match tile.kind {
                    TileKind::Core(_) => bleed(&mut out, BleedCause::BlockedByCore, &p),
                    TileKind::Modifier(m) => {
                        m.apply(&mut p.state);
                        p.dir = tile.facing;
                        live.push(p);
                    }
                    TileKind::Splitter => {
                        let mut branch = p.state;
                        branch.force = branch.force * SPLIT_FACTOR;
                        branch.pressure *= SPLIT_FACTOR;
                        for dir in [p.dir.ccw(), p.dir.cw()] {
                            live.push(Live { dir, state: branch, ..p });
                        }
                    }
                    TileKind::DualTrigger => {
                        p.dir = match trigger {
                            Trigger::Primary => tile.facing,
                            Trigger::Secondary => tile.facing.cw(),
                        };
                        live.push(p);
                    }
                    TileKind::Emitter(kind) => out.emissions.push(Emission {
                        cell: p.pos,
                        kind,
                        force: p.state.force,
                        pressure: p.state.pressure,
                        range: p.state.range,
                        spread_deg: p.state.spread_deg,
                    }),
                }
            }
        }
        out
    }
}

/// Ready-made chassis layouts.
pub mod presets {
    use super::*;

    /// Zero-cost anti-softlock weapon (GDD §6): 1×3, core → amp → bolt.
    pub fn crude_scrap_pipe() -> ChassisGrid {
        let mut g = ChassisGrid::new(3, 1);
        g.set(0, 0, Some(Tile::new(TileKind::Core(CoreKind::Scrap), Dir::E)));
        g.set(1, 0, Some(Tile::new(TileKind::Modifier(Modifier::KineticAmp), Dir::E)));
        g.set(2, 0, Some(Tile::new(TileKind::Emitter(EmitterKind::Bolt), Dir::E)));
        g
    }

    /// 3×3 starter: dual trigger — primary goes through a regulator (harvest),
    /// secondary dumps raw kinetic through an amp into a saw muzzle (combat).
    ///
    /// ```text
    ///   .    Rg>   MB       Primary:   Ca → DT(^) → Rg → MB
    ///   Ca>  DT^   Ki v     Secondary: Ca → DT → cw(^)=> → Ki → MS
    ///   .    .     MS
    /// ```
    pub fn starter_dual() -> ChassisGrid {
        let mut g = ChassisGrid::new(3, 3);
        g.set(0, 1, Some(Tile::new(TileKind::Core(CoreKind::Aether), Dir::E)));
        g.set(1, 1, Some(Tile::new(TileKind::DualTrigger, Dir::N)));
        g.set(1, 0, Some(Tile::new(TileKind::Modifier(Modifier::RegulatorValve), Dir::E)));
        g.set(2, 0, Some(Tile::new(TileKind::Emitter(EmitterKind::Bolt), Dir::E)));
        g.set(2, 1, Some(Tile::new(TileKind::Modifier(Modifier::KineticAmp), Dir::S)));
        g.set(2, 2, Some(Tile::new(TileKind::Emitter(EmitterKind::Disc), Dir::S)));
        g
    }
}

/// Default wiring shipped inside stationary machines. Machines use the exact
/// same tiles as handhelds (GDD §5), so these are ordinary grids.
pub mod machine_presets {
    use super::*;

    fn line(parts: [TileKind; 3]) -> ChassisGrid {
        let mut g = ChassisGrid::new(3, 3);
        for (x, kind) in parts.into_iter().enumerate() {
            g.set(x as i32, 1, Some(Tile::new(kind, Dir::E)));
        }
        g
    }

    /// Extractor: kinetic ram head. Fells timber/stone/scrap; needs rewiring for iron.
    pub fn drill() -> ChassisGrid {
        line([
            TileKind::Core(CoreKind::Scrap),
            TileKind::Modifier(Modifier::KineticAmp),
            TileKind::Emitter(EmitterKind::Ram),
        ])
    }

    /// Refinery: thermal torch. Throughput and recipes depend on Thermal output.
    pub fn refinery() -> ChassisGrid {
        line([
            TileKind::Core(CoreKind::Scrap),
            TileKind::Modifier(Modifier::ThermalValve),
            TileKind::Emitter(EmitterKind::Torch),
        ])
    }

    /// Plain power line for assemblers/replicators: any output = powered.
    pub fn power_line() -> ChassisGrid {
        line([
            TileKind::Core(CoreKind::Scrap),
            TileKind::Modifier(Modifier::Conduit),
            TileKind::Emitter(EmitterKind::Bolt),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(kind: TileKind, facing: Dir) -> Option<Tile> {
        Some(Tile::new(kind, facing))
    }

    const CORE: TileKind = TileKind::Core(CoreKind::Scrap);
    const BOLT: TileKind = TileKind::Emitter(EmitterKind::Bolt);

    #[test]
    fn straight_line_reaches_muzzle() {
        let p = presets::crude_scrap_pipe().compile();
        assert_eq!(p.primary.emissions.len(), 1);
        let e = p.primary.emissions[0];
        assert_eq!(e.force.kinetic, 14.0 * 1.6 + 10.0);
        assert_eq!(e.pressure, 6.0 + 3.0);
        assert!(p.primary.bleeds.is_empty());
        assert_eq!(p.primary, p.secondary, "no switch → triggers identical");
    }

    #[test]
    fn open_trace_bleeds_full_pressure() {
        let mut g = ChassisGrid::new(3, 1);
        g.set(0, 0, t(CORE, Dir::E)); // → empty (1,0)
        let p = g.simulate(Trigger::Primary);
        assert!(p.emissions.is_empty());
        assert_eq!(p.bleeds, vec![BleedEvent { cell: (1, 0), cause: BleedCause::EmptyCell, pressure: 6.0 }]);
        // Empty sums must be +0.0, not -0.0 (telemetry would print "-0.0").
        assert!(p.emitted_pressure().is_sign_positive());
    }

    #[test]
    fn chassis_wall_bleeds() {
        let mut g = ChassisGrid::new(1, 1);
        g.set(0, 0, t(CORE, Dir::N));
        let p = g.simulate(Trigger::Primary);
        assert_eq!(p.bleeds[0].cause, BleedCause::ChassisWall);
        assert_eq!(p.bleed(), 6.0);
    }

    #[test]
    fn infinite_loop_hits_hop_cap() {
        // Two conduits facing each other: ping-pong forever.
        let mut g = ChassisGrid::new(3, 1);
        g.set(0, 0, t(CORE, Dir::E));
        g.set(1, 0, t(TileKind::Modifier(Modifier::Conduit), Dir::E));
        g.set(2, 0, t(TileKind::Modifier(Modifier::Conduit), Dir::W));
        let p = g.simulate(Trigger::Primary);
        assert_eq!(p.bleeds.len(), 1);
        assert_eq!(p.bleeds[0].cause, BleedCause::HopLimit);
        assert_eq!(p.trace.len() as u32, g.max_hops() + 1);
    }

    #[test]
    fn dual_trigger_routes_paths() {
        let c = presets::starter_dual().compile();
        assert!(c.has_dual_trigger);
        assert_eq!(c.primary.emissions.len(), 1);
        assert_eq!(c.primary.emissions[0].kind, EmitterKind::Bolt);
        assert_eq!(c.secondary.emissions.len(), 1);
        assert_eq!(c.secondary.emissions[0].kind, EmitterKind::Disc);
        assert!(c.secondary.emissions[0].force.kinetic > c.primary.emissions[0].force.kinetic);
    }

    #[test]
    fn splitter_makes_two_perpendicular_branches_at_65_percent() {
        //  . MB .
        //  Cs T .     core E → splitter → N (ccw of E) and S (cw of E)
        //  . MB .
        let mut g = ChassisGrid::new(3, 3);
        g.set(0, 1, t(CORE, Dir::E));
        g.set(1, 1, t(TileKind::Splitter, Dir::N));
        g.set(1, 0, t(BOLT, Dir::N));
        g.set(1, 2, t(BOLT, Dir::S));
        let p = g.simulate(Trigger::Primary);
        assert_eq!(p.emissions.len(), 2);
        for e in &p.emissions {
            assert!((e.force.kinetic - 14.0 * 0.65).abs() < 1e-5);
            assert!((e.pressure - 6.0 * 0.65).abs() < 1e-5);
        }
        // Deterministic order: row 0 first.
        assert_eq!(p.emissions[0].cell, (1, 0));
    }

    /// Order of operations matters: amplifying before the split differs from
    /// amplifying each branch after it.
    #[test]
    fn order_of_operations_changes_output() {
        // amp → split
        let mut a = ChassisGrid::new(4, 3);
        a.set(0, 1, t(CORE, Dir::E));
        a.set(1, 1, t(TileKind::Modifier(Modifier::KineticAmp), Dir::E));
        a.set(2, 1, t(TileKind::Splitter, Dir::N));
        a.set(2, 0, t(BOLT, Dir::N));
        a.set(2, 2, t(BOLT, Dir::S));
        // split → amp on each branch
        let mut b = ChassisGrid::new(4, 3);
        b.set(0, 1, t(CORE, Dir::E));
        b.set(1, 1, t(TileKind::Splitter, Dir::N));
        b.set(1, 0, t(TileKind::Modifier(Modifier::KineticAmp), Dir::E));
        b.set(1, 2, t(TileKind::Modifier(Modifier::KineticAmp), Dir::E));
        b.set(2, 0, t(BOLT, Dir::E));
        b.set(2, 2, t(BOLT, Dir::E));
        let pa = a.simulate(Trigger::Primary);
        let pb = b.simulate(Trigger::Primary);
        let fa = pa.total_force().kinetic;
        let fb = pb.total_force().kinetic;
        // A: (14*1.6+10)*0.65*2 = 42.12 ; B: (14*0.65*1.6+10)*2 = 49.12
        assert!((fa - 42.12).abs() < 1e-3, "{fa}");
        assert!((fb - 49.12).abs() < 1e-3, "{fb}");
        assert!(pb.emitted_pressure() > pa.emitted_pressure(), "two amps cost more stress");
    }

    #[test]
    fn simultaneous_convergence_sums_force_and_compounds_pressure() {
        // Two cores fire into the same conduit from opposite sides on step 1.
        // Different entry directions → resolved separately, but the conduit turns
        // both South, so on step 2 both enter (1,1) heading S → they converge.
        //   Cs>  Cd(v)  <Cs
        //    .   MB     .
        let mut g = ChassisGrid::new(3, 2);
        g.set(0, 0, t(CORE, Dir::E));
        g.set(1, 0, t(TileKind::Modifier(Modifier::Conduit), Dir::S));
        g.set(2, 0, t(CORE, Dir::W));
        g.set(1, 1, t(BOLT, Dir::S));
        let p = g.simulate(Trigger::Primary);
        assert_eq!(p.convergences, vec![(1, 1)]);
        assert_eq!(p.emissions.len(), 1);
        let e = p.emissions[0];
        assert_eq!(e.force.kinetic, 28.0, "forces sum");
        assert_eq!(e.pressure, (6.0 + 6.0) * CONVERGENCE_COMPOUND, "pressure compounds");
    }

    #[test]
    fn opposite_directions_do_not_converge() {
        //   Cs> Cd(v)        branch paths meet in (1,1) from N and S
        //    .  MB
        //   Cs> Cd(^)
        let mut g = ChassisGrid::new(2, 3);
        g.set(0, 0, t(CORE, Dir::E));
        g.set(1, 0, t(TileKind::Modifier(Modifier::Conduit), Dir::S));
        g.set(0, 2, t(CORE, Dir::E));
        g.set(1, 2, t(TileKind::Modifier(Modifier::Conduit), Dir::N));
        g.set(1, 1, t(BOLT, Dir::E));
        let p = g.simulate(Trigger::Primary);
        assert!(p.convergences.is_empty());
        assert_eq!(p.emissions.len(), 2);
    }

    #[test]
    fn regulator_caps_force_and_drops_pressure() {
        let mut g = ChassisGrid::new(5, 1);
        g.set(0, 0, t(TileKind::Core(CoreKind::Chem), Dir::E));
        g.set(1, 0, t(TileKind::Modifier(Modifier::ChemOverclocker), Dir::E));
        g.set(2, 0, t(TileKind::Modifier(Modifier::ChemOverclocker), Dir::E));
        g.set(3, 0, t(TileKind::Modifier(Modifier::RegulatorValve), Dir::E));
        g.set(4, 0, t(BOLT, Dir::E));
        let e = g.simulate(Trigger::Primary).emissions[0];
        assert!((e.force.total() - REGULATOR_FORCE_CAP).abs() < 1e-3);
        let raw = ((16.0 * 2.5 + 5.0) * 2.5 + 5.0) * 0.4;
        assert!((e.pressure - raw).abs() < 1e-4);
    }

    #[test]
    fn machine_presets_produce_output() {
        let drill = machine_presets::drill().simulate(Trigger::Primary);
        assert_eq!(drill.emissions.len(), 1);
        assert_eq!(drill.emissions[0].kind, EmitterKind::Ram);
        let refinery = machine_presets::refinery().simulate(Trigger::Primary);
        assert_eq!(refinery.total_force().thermal, 25.0);
        assert_eq!(machine_presets::power_line().simulate(Trigger::Primary).emissions.len(), 1);
    }

    #[test]
    fn synthetic_tiles_route_identically() {
        let mut a = presets::crude_scrap_pipe();
        let b = a.clone();
        a.set(1, 0, Some(Tile::synthetic(TileKind::Modifier(Modifier::KineticAmp), Dir::E)));
        assert_eq!(a.simulate(Trigger::Primary), b.simulate(Trigger::Primary));
    }

    #[test]
    fn simulation_is_deterministic() {
        let g = presets::starter_dual();
        assert_eq!(g.compile(), g.compile());
    }

    #[test]
    fn core_blocks_incoming_packets() {
        let mut g = ChassisGrid::new(2, 1);
        g.set(0, 0, t(CORE, Dir::E));
        g.set(1, 0, t(CORE, Dir::W));
        let p = g.simulate(Trigger::Primary);
        assert_eq!(p.bleeds.len(), 2);
        assert!(p.bleeds.iter().all(|b| b.cause == BleedCause::BlockedByCore));
    }
}
