//! Frame archetypes and what happens when a trigger is pulled.
//!
//! The model is per trigger pull: each pull loads `net_chassis_damage` (shot
//! pressure + bleed beyond the frame's dissipation) onto the frame.
//! * **Regulated:** the shot fires, then any `net > 0` vents into a 2.5 s
//!   Thermal Lockout with zero self-damage.
//! * **Unthrottled Volatile:** `net` comes straight off frame HP. Below 50% HP
//!   the output gains +35%. If `net >= hp`, the shot still fires at full
//!   (amplified) power and the frame detonates.

use bevy::ecs::component::Component;

use super::force::ForceVector;
use super::grid::CompiledTool;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FrameKind {
    /// 3x3, 120 HP, 35 dissipation. Safe: locks out instead of self-damaging.
    Regulated,
    /// 4x4, 60 HP, 10 dissipation. Self-damages, amplifies when hurt, can detonate.
    Volatile,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameSpec {
    pub name: &'static str,
    pub width: i32,
    pub height: i32,
    pub max_hp: f32,
    /// Pressure absorbed per trigger pull before it becomes chassis damage.
    pub dissipation: f32,
}

impl FrameKind {
    pub const fn spec(self) -> FrameSpec {
        match self {
            FrameKind::Regulated => FrameSpec {
                name: "Regulated 3x3 Frame",
                width: 3,
                height: 3,
                max_hp: 120.0,
                dissipation: 35.0,
            },
            FrameKind::Volatile => FrameSpec {
                name: "Unthrottled 4x4 Volatile Frame",
                width: 4,
                height: 4,
                max_hp: 60.0,
                dissipation: 10.0,
            },
        }
    }
}

pub const LOCKOUT_SECS: f32 = 2.5;
pub const VOLATILE_BOOST_BELOW: f32 = 0.5;
pub const VOLATILE_BOOST: f32 = 1.35;

/// What to do after a pull, beyond spawning the shots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AfterFire {
    /// Nothing: pressure fully dissipated.
    Clean,
    /// Regulated: vent steam, lock the trigger for [`LOCKOUT_SECS`].
    Lockout,
    /// Volatile: the frame took this much damage and survived.
    SelfDamage(f32),
    /// Volatile: `net_chassis_damage >= hp`. Destroy frame, blast, scatter modules.
    Detonate { blast: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FireDecision {
    /// Trigger is locked out.
    Locked { remaining: f32 },
    /// Frame already destroyed.
    Destroyed,
    /// The grid produces nothing at all (no shots, no bleed).
    NoOutput,
    /// Spawn every compiled shot with its force multiplied by `force_mult`.
    Fire { force_mult: f32, after: AfterFire },
}

/// Live state of one frame (handheld or machine).
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct FrameState {
    pub kind: FrameKind,
    pub hp: f32,
    pub lockout: f32,
    pub destroyed: bool,
}

impl FrameState {
    pub fn new(kind: FrameKind) -> Self {
        Self {
            kind,
            hp: kind.spec().max_hp,
            lockout: 0.0,
            destroyed: false,
        }
    }

    pub fn tick(&mut self, dt: f32) {
        self.lockout = (self.lockout - dt).max(0.0);
    }

    /// Output multiplier right now (+35% for a volatile frame below 50% HP).
    pub fn force_mult(&self) -> f32 {
        match self.kind {
            FrameKind::Volatile if self.hp < self.kind.spec().max_hp * VOLATILE_BOOST_BELOW => {
                VOLATILE_BOOST
            }
            _ => 1.0,
        }
    }

    /// Pull the trigger: decide and apply the frame-side consequences.
    pub fn pull_trigger(&mut self, tool: &CompiledTool) -> FireDecision {
        if self.destroyed {
            return FireDecision::Destroyed;
        }
        if self.lockout > 0.0 {
            return FireDecision::Locked {
                remaining: self.lockout,
            };
        }
        if tool.shots.is_empty() && tool.bleed_pressure <= 0.0 {
            return FireDecision::NoOutput;
        }
        // Amplification is read *before* this pull's damage lands.
        let force_mult = self.force_mult();
        let net = tool.net_chassis_damage;
        let after = match self.kind {
            FrameKind::Regulated if net > 0.0 => {
                self.lockout = LOCKOUT_SECS;
                AfterFire::Lockout
            }
            FrameKind::Regulated => AfterFire::Clean,
            FrameKind::Volatile if net >= self.hp => {
                self.hp = 0.0;
                self.destroyed = true;
                AfterFire::Detonate { blast: net }
            }
            FrameKind::Volatile if net > 0.0 => {
                self.hp -= net;
                AfterFire::SelfDamage(net)
            }
            FrameKind::Volatile => AfterFire::Clean,
        };
        FireDecision::Fire { force_mult, after }
    }
}

/// Catastrophic detonation blast (in metres / force units).
pub mod blast {
    use super::*;

    pub const RADIUS_M: f32 = 7.0;
    pub const KNOCKBACK: f32 = 18.0;
    /// The wielder takes this fraction of the blast as HP damage (at point blank),
    /// capped, so a deliberate detonation is survivable at full health.
    pub const WIELDER_FRACTION: f32 = 0.2;
    pub const WIELDER_CAP: f32 = 45.0;

    /// Force felt at `distance` metres: pure concussive, linear falloff.
    pub fn force_at(blast: f32, distance: f32) -> ForceVector {
        let falloff = (1.0 - distance / RADIUS_M).clamp(0.0, 1.0);
        ForceVector::new(0.0, 0.0, 0.0, blast * falloff)
    }

    pub fn wielder_damage(blast: f32) -> f32 {
        (blast * WIELDER_FRACTION).min(WIELDER_CAP)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::grid::{CardinalDir::*, ChassisGrid, ModuleKind, MuzzleKind, evaluate_grid};

    fn tool(net: f32) -> CompiledTool {
        CompiledTool {
            shots: vec![crate::core::grid::CompiledShot {
                muzzle: MuzzleKind::ArcWelder,
                force: ForceVector::new(10.0, 0.0, 0.0, 0.0),
                pressure: 1.0,
                cell: (0, 0),
                delivery: Default::default(),
            }],
            net_chassis_damage: net,
            ..Default::default()
        }
    }

    #[test]
    fn regulated_clean_when_pressure_dissipates() {
        let mut f = FrameState::new(FrameKind::Regulated);
        assert_eq!(
            f.pull_trigger(&tool(0.0)),
            FireDecision::Fire {
                force_mult: 1.0,
                after: AfterFire::Clean
            }
        );
        assert_eq!(f.lockout, 0.0);
    }

    #[test]
    fn regulated_fires_then_locks_out_without_self_damage() {
        let mut f = FrameState::new(FrameKind::Regulated);
        assert_eq!(
            f.pull_trigger(&tool(0.1)),
            FireDecision::Fire {
                force_mult: 1.0,
                after: AfterFire::Lockout
            }
        );
        assert_eq!(f.hp, 120.0);
        assert_eq!(
            f.pull_trigger(&tool(0.0)),
            FireDecision::Locked {
                remaining: LOCKOUT_SECS
            }
        );
        f.tick(LOCKOUT_SECS);
        assert!(matches!(
            f.pull_trigger(&tool(0.0)),
            FireDecision::Fire { .. }
        ));
    }

    #[test]
    fn volatile_self_damages_and_amplifies_below_half() {
        let mut f = FrameState::new(FrameKind::Volatile);
        assert_eq!(
            f.pull_trigger(&tool(31.0)),
            FireDecision::Fire {
                force_mult: 1.0,
                after: AfterFire::SelfDamage(31.0)
            }
        );
        assert_eq!(f.hp, 29.0);
        // 29 < 30 (50% of 60): next pull is amplified.
        assert_eq!(
            f.pull_trigger(&tool(5.0)),
            FireDecision::Fire {
                force_mult: 1.35,
                after: AfterFire::SelfDamage(5.0)
            }
        );
    }

    #[test]
    fn volatile_detonates_when_net_meets_hp_but_still_fires_amplified() {
        let mut f = FrameState::new(FrameKind::Volatile);
        f.hp = 20.0; // below half -> amplified
        assert_eq!(
            f.pull_trigger(&tool(20.0)),
            FireDecision::Fire {
                force_mult: 1.35,
                after: AfterFire::Detonate { blast: 20.0 }
            }
        );
        assert!(f.destroyed);
        assert_eq!(f.pull_trigger(&tool(0.0)), FireDecision::Destroyed);
    }

    #[test]
    fn empty_grid_has_no_output() {
        let mut f = FrameState::new(FrameKind::Volatile);
        assert_eq!(
            f.pull_trigger(&evaluate_grid(&ChassisGrid::new(FrameKind::Volatile))),
            FireDecision::NoOutput
        );
    }

    #[test]
    fn bleed_only_grid_still_loads_the_frame() {
        // A lone core bleeds 10 pressure: under volatile dissipation (10) -> clean,
        // but a bleeding core in a regulated frame is also clean (10 < 35).
        let g = ChassisGrid::new(FrameKind::Volatile).with(0, 0, ModuleKind::PowerCore, East);
        let t = evaluate_grid(&g);
        let mut f = FrameState::new(FrameKind::Volatile);
        assert!(matches!(
            f.pull_trigger(&t),
            FireDecision::Fire {
                after: AfterFire::Clean,
                ..
            }
        ));
    }

    #[test]
    fn blast_falloff_and_wielder_cap() {
        assert_eq!(blast::force_at(100.0, 0.0).total(), 100.0);
        assert_eq!(blast::force_at(100.0, blast::RADIUS_M).total(), 0.0);
        assert_eq!(blast::wielder_damage(1000.0), blast::WIELDER_CAP);
    }
}
