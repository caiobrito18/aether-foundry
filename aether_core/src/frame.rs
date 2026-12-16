//! Chassis frames: pressure, failure modes, telemetry (GDD §4, §5, §6).

use crate::grid::{ChassisGrid, CompiledGrid, FiringProfile, Tile, Trigger, presets};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameArchetype {
    /// Pressure cap + dissipation. Over-pressure → thermal lockout, no self-damage.
    Regulated,
    /// No cap. Damage scales up as HP drops. Over-pressure → catastrophic detonation.
    Unthrottled,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameSpec {
    pub name: &'static str,
    pub archetype: FrameArchetype,
    pub width: i32,
    pub height: i32,
    pub max_hp: f32,
    /// Regulated only: a shot that would push pressure past this is refused
    /// and the frame locks out.
    pub pressure_cap: f32,
    /// Pressure vented per second.
    pub dissipation: f32,
    /// Fraction of bleed pressure that actually reaches the hull.
    pub bleed_mult: f32,
    /// Harmonic Frequency Keys: projectiles phase through player-built walls.
    pub harmonic_keys: bool,
}

pub const LOCKOUT_SECS: f32 = 2.5;

pub mod frames {
    use super::*;

    /// Anti-softlock frame (GDD §6).
    pub const CRUDE_PIPE: FrameSpec = FrameSpec {
        name: "Crude Scrap Pipe",
        archetype: FrameArchetype::Unthrottled,
        width: 3,
        height: 1,
        max_hp: 10.0,
        pressure_cap: f32::INFINITY,
        dissipation: 5.0,
        bleed_mult: 1.0,
        harmonic_keys: false,
    };
    pub const REGULATED_3X3: FrameSpec = FrameSpec {
        name: "Regulated Industrial Frame",
        archetype: FrameArchetype::Regulated,
        width: 3,
        height: 3,
        max_hp: 80.0,
        pressure_cap: 60.0,
        dissipation: 16.0,
        bleed_mult: 0.5,
        harmonic_keys: true,
    };
    pub const VOLATILE_3X3: FrameSpec = FrameSpec {
        name: "Unthrottled Volatile Frame",
        archetype: FrameArchetype::Unthrottled,
        width: 3,
        height: 3,
        max_hp: 40.0,
        pressure_cap: f32::INFINITY,
        dissipation: 6.0,
        bleed_mult: 1.0,
        harmonic_keys: false,
    };
    /// Stationary machine housing: sturdy, regulated, no harmonic keys.
    pub const MACHINE_3X3: FrameSpec = FrameSpec {
        name: "Industrial Machine Frame",
        archetype: FrameArchetype::Regulated,
        width: 3,
        height: 3,
        max_hp: 150.0,
        pressure_cap: 90.0,
        dissipation: 12.0,
        bleed_mult: 0.5,
        harmonic_keys: false,
    };
    pub const VOLATILE_5X5: FrameSpec = FrameSpec {
        name: "Volatile Manifold 5x5",
        archetype: FrameArchetype::Unthrottled,
        width: 5,
        height: 5,
        max_hp: 70.0,
        pressure_cap: f32::INFINITY,
        dissipation: 8.0,
        bleed_mult: 1.0,
        harmonic_keys: false,
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FireResult {
    /// The shot fired; multiply its force by `damage_mult`.
    Fired { damage_mult: f32 },
    /// Regulated frame refused the shot and vented; trigger locked for 2.5 s.
    LockedOut,
    /// Trigger still locked from a previous lockout.
    StillLocked,
    /// Unthrottled frame: the shot fires at full power AND the frame explodes.
    /// `blast` is the pressure released in the explosion.
    Detonated { damage_mult: f32, blast: f32 },
    /// Hull cracked from bleed (regulated frames break safely, parts intact).
    Cracked,
    /// Nothing to fire, or frame already destroyed.
    Dead,
}

/// A frame + its wiring + live state.
#[derive(Clone, Debug)]
pub struct Chassis {
    pub spec: FrameSpec,
    grid: ChassisGrid,
    compiled: CompiledGrid,
    pub hp: f32,
    pub pressure: f32,
    pub lockout: f32,
    pub destroyed: bool,
}

impl Chassis {
    pub fn new(spec: FrameSpec, grid: ChassisGrid) -> Self {
        assert_eq!((grid.width, grid.height), (spec.width, spec.height), "grid/frame size mismatch");
        let compiled = grid.compile();
        Self { spec, grid, compiled, hp: spec.max_hp, pressure: 0.0, lockout: 0.0, destroyed: false }
    }

    pub fn empty(spec: FrameSpec) -> Self {
        Self::new(spec, ChassisGrid::new(spec.width, spec.height))
    }

    pub fn crude_pipe() -> Self {
        Self::new(frames::CRUDE_PIPE, presets::crude_scrap_pipe())
    }

    pub fn grid(&self) -> &ChassisGrid {
        &self.grid
    }

    pub fn compiled(&self) -> &CompiledGrid {
        &self.compiled
    }

    /// Edit the grid; recompiles immediately (compile-on-edit).
    pub fn edit<R>(&mut self, f: impl FnOnce(&mut ChassisGrid) -> R) -> R {
        let r = f(&mut self.grid);
        self.compiled = self.grid.compile();
        r
    }

    pub fn tick(&mut self, dt: f32) {
        self.pressure = (self.pressure - self.spec.dissipation * dt).max(0.0);
        self.lockout = (self.lockout - dt).max(0.0);
    }

    /// Unthrottled frames hit harder the more damaged they are: ×1 at full HP
    /// up to ×2.5 near zero.
    pub fn damage_mult(&self) -> f32 {
        match self.spec.archetype {
            FrameArchetype::Regulated => 1.0,
            FrameArchetype::Unthrottled => {
                1.0 + 1.5 * (1.0 - (self.hp / self.spec.max_hp).clamp(0.0, 1.0))
            }
        }
    }

    pub fn fire(&mut self, trigger: Trigger) -> FireResult {
        if self.destroyed {
            return FireResult::Dead;
        }
        if self.lockout > 0.0 {
            return FireResult::StillLocked;
        }
        let profile = self.compiled.profile(trigger);
        let load = profile.emitted_pressure();
        let bleed = profile.bleed() * self.spec.bleed_mult;
        if load <= 0.0 && bleed <= 0.0 {
            return FireResult::Dead;
        }

        match self.spec.archetype {
            FrameArchetype::Regulated => {
                if self.pressure + load > self.spec.pressure_cap {
                    self.pressure = 0.0;
                    self.lockout = LOCKOUT_SECS;
                    return FireResult::LockedOut;
                }
                self.pressure += load;
                self.hp -= bleed;
                if self.hp <= 0.0 {
                    self.hp = 0.0;
                    self.destroyed = true;
                    return FireResult::Cracked;
                }
                FireResult::Fired { damage_mult: 1.0 }
            }
            FrameArchetype::Unthrottled => {
                self.pressure += load;
                self.hp -= bleed;
                // Structural tolerance is whatever hull is left.
                if self.pressure >= self.hp.max(0.0) {
                    let damage_mult = self.damage_mult();
                    let blast = self.pressure;
                    self.hp = 0.0;
                    self.destroyed = true;
                    return FireResult::Detonated { damage_mult, blast };
                }
                FireResult::Fired { damage_mult: self.damage_mult() }
            }
        }
    }

    /// Telemetry: how many back-to-back shots (no cooling between them) until
    /// the frame fails. `Some(1)` means the next shot fails. `None` = never
    /// (or > 999).
    pub fn shots_until_failure(&self, trigger: Trigger) -> Option<u32> {
        let mut sim = self.clone();
        for n in 1..=999 {
            match sim.fire(trigger) {
                FireResult::Fired { .. } => {}
                FireResult::Dead => return None,
                _ => return Some(n),
            }
        }
        None
    }

    /// All tiles currently wired into this chassis.
    pub fn parts(&self) -> Vec<Tile> {
        self.grid.tiles().map(|(_, t)| t).collect()
    }

    /// Deterministic salvage after a detonation: each genuine part independently
    /// survives with `survival` probability (seeded xorshift). Synthetic clones
    /// are always destroyed.
    pub fn salvage(&self, seed: u64, survival: f32) -> Vec<Tile> {
        let mut rng = XorShift::new(seed);
        self.grid
            .tiles()
            .filter(|_| rng.next_f32() < survival)
            .filter(|(_, t)| !t.synthetic)
            .map(|(_, t)| t)
            .collect()
    }

    /// Place a tile (or clear with `None`), returning whatever it displaced.
    pub fn place(&mut self, x: i32, y: i32, tile: Option<Tile>) -> Option<Tile> {
        self.edit(|g| g.set(x, y, tile))
    }

    /// Weld the hull back to full and clear pressure/lockout (Diagnostic Bench).
    pub fn repair(&mut self) {
        self.hp = self.spec.max_hp;
        self.pressure = 0.0;
        self.lockout = 0.0;
    }

    pub fn profile(&self, trigger: Trigger) -> &FiringProfile {
        self.compiled.profile(trigger)
    }
}

/// Tiny deterministic RNG (no external deps in the core crate).
#[derive(Clone, Debug)]
pub struct XorShift(u64);

impl XorShift {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Aether Burnout / Concussion Trauma from surviving detonations (GDD §5).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Trauma {
    pub stacks: u32,
}

impl Trauma {
    pub const MAX_STACKS: u32 = 6;

    pub fn add(&mut self) {
        self.stacks = (self.stacks + 1).min(Self::MAX_STACKS);
    }
    pub fn move_speed_mult(&self) -> f32 {
        1.0 - 0.12 * self.stacks as f32
    }
    /// Random aim deviation, in degrees.
    pub fn aim_jitter_deg(&self) -> f32 {
        4.0 * self.stacks as f32
    }
    pub fn treat(&mut self) {
        self.stacks = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::*;

    fn overclocked_volatile() -> Chassis {
        let mut c = Chassis::empty(frames::VOLATILE_3X3);
        c.edit(|g| {
            g.set(0, 1, Some(Tile::new(TileKind::Core(CoreKind::Chem), Dir::E)));
            g.set(1, 1, Some(Tile::new(TileKind::Modifier(Modifier::ChemOverclocker), Dir::E)));
            g.set(2, 1, Some(Tile::new(TileKind::Emitter(EmitterKind::Bolt), Dir::E)));
        });
        c
    }

    #[test]
    fn crude_pipe_is_a_working_weapon() {
        let mut c = Chassis::crude_pipe();
        assert!(matches!(c.fire(Trigger::Primary), FireResult::Fired { .. }));
        // 9 pressure per shot against 10 HP: second back-to-back shot detonates.
        assert!(matches!(c.fire(Trigger::Primary), FireResult::Detonated { .. }));
        assert!(c.destroyed);
    }

    #[test]
    fn dissipation_lets_the_pipe_keep_firing() {
        let mut c = Chassis::crude_pipe();
        for _ in 0..20 {
            assert!(matches!(c.fire(Trigger::Primary), FireResult::Fired { .. }));
            c.tick(2.0);
        }
    }

    #[test]
    fn regulated_frame_locks_out_without_damage() {
        let mut c = Chassis::new(frames::REGULATED_3X3, presets::starter_dual());
        let mut fired = 0;
        let r = loop {
            match c.fire(Trigger::Secondary) {
                FireResult::Fired { .. } => fired += 1,
                other => break other,
            }
        };
        assert_eq!(r, FireResult::LockedOut);
        assert!(fired > 0);
        assert_eq!(c.hp, frames::REGULATED_3X3.max_hp, "no self-damage");
        assert_eq!(c.pressure, 0.0, "vented");
        assert_eq!(c.fire(Trigger::Secondary), FireResult::StillLocked);
        c.tick(LOCKOUT_SECS);
        assert!(matches!(c.fire(Trigger::Secondary), FireResult::Fired { .. }));
    }

    #[test]
    fn single_shot_mega_weapon_detonates_on_first_pull() {
        let mut c = overclocked_volatile();
        assert_eq!(c.shots_until_failure(Trigger::Primary), Some(1));
        match c.fire(Trigger::Primary) {
            FireResult::Detonated { blast, .. } => assert!(blast >= 40.0),
            other => panic!("{other:?}"),
        }
        assert_eq!(c.fire(Trigger::Primary), FireResult::Dead);
    }

    #[test]
    fn shots_until_failure_matches_actual_firing() {
        let c = Chassis::crude_pipe();
        let predicted = c.shots_until_failure(Trigger::Primary).unwrap();
        let mut live = c.clone();
        let mut n = 0;
        loop {
            n += 1;
            if !matches!(live.fire(Trigger::Primary), FireResult::Fired { .. }) {
                break;
            }
        }
        assert_eq!(n, predicted);
    }

    #[test]
    fn damage_scales_inversely_with_hp() {
        let mut c = Chassis::empty(frames::VOLATILE_3X3);
        assert_eq!(c.damage_mult(), 1.0);
        c.hp = c.spec.max_hp * 0.5;
        assert!((c.damage_mult() - 1.75).abs() < 1e-6);
    }

    #[test]
    fn bleed_damages_hull() {
        let mut c = Chassis::empty(frames::VOLATILE_3X3);
        c.edit(|g| {
            g.set(0, 0, Some(Tile::new(TileKind::Core(CoreKind::Scrap), Dir::E)));
        });
        assert!(matches!(c.fire(Trigger::Primary), FireResult::Fired { .. }));
        assert_eq!(c.hp, 40.0 - 6.0);
    }

    #[test]
    fn salvage_is_deterministic_and_partial() {
        let c = overclocked_volatile();
        assert_eq!(c.salvage(42, 0.6), c.salvage(42, 0.6));
        assert_eq!(c.salvage(1, 1.0).len(), 3);
        assert_eq!(c.salvage(1, 0.0).len(), 0);
    }

    #[test]
    fn synthetic_clones_never_survive_salvage() {
        let mut c = overclocked_volatile();
        c.place(1, 1, Some(Tile::synthetic(TileKind::Modifier(Modifier::ChemOverclocker), Dir::E)));
        let survivors = c.salvage(7, 1.0);
        assert_eq!(survivors.len(), 2);
        assert!(survivors.iter().all(|t| !t.synthetic));
    }

    #[test]
    fn repair_restores_hull() {
        let mut c = Chassis::crude_pipe();
        c.hp = 1.0;
        c.pressure = 5.0;
        c.repair();
        assert_eq!((c.hp, c.pressure), (10.0, 0.0));
    }

    #[test]
    fn trauma_stacks_and_caps() {
        let mut t = Trauma::default();
        for _ in 0..10 {
            t.add();
        }
        assert_eq!(t.stacks, Trauma::MAX_STACKS);
        assert!(t.move_speed_mult() > 0.0);
        t.treat();
        assert_eq!(t.move_speed_mult(), 1.0);
    }
}
