//! Unified force & material physics (GDD §3).
//!
//! Every emitter outputs a [`ForceVector`]; every hittable thing — trees, ore,
//! walls, enemies — carries a [`MaterialResistance`]. There are no separate
//! "tool power" and "weapon damage" stats.

use std::ops::{Add, AddAssign, Mul};

/// The physical force channels a packet can carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Channel {
    Kinetic,
    Thermal,
    Severing,
    Concussive,
}

impl Channel {
    pub const ALL: [Channel; 4] = [
        Channel::Kinetic,
        Channel::Thermal,
        Channel::Severing,
        Channel::Concussive,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Channel::Kinetic => "KIN",
            Channel::Thermal => "THM",
            Channel::Severing => "SEV",
            Channel::Concussive => "CON",
        }
    }
}

/// Force carried by a packet, split per channel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ForceVector {
    pub kinetic: f32,
    pub thermal: f32,
    pub severing: f32,
    pub concussive: f32,
}

impl ForceVector {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0, 0.0);

    pub const fn new(kinetic: f32, thermal: f32, severing: f32, concussive: f32) -> Self {
        Self { kinetic, thermal, severing, concussive }
    }

    pub fn get(&self, c: Channel) -> f32 {
        match c {
            Channel::Kinetic => self.kinetic,
            Channel::Thermal => self.thermal,
            Channel::Severing => self.severing,
            Channel::Concussive => self.concussive,
        }
    }

    pub fn get_mut(&mut self, c: Channel) -> &mut f32 {
        match c {
            Channel::Kinetic => &mut self.kinetic,
            Channel::Thermal => &mut self.thermal,
            Channel::Severing => &mut self.severing,
            Channel::Concussive => &mut self.concussive,
        }
    }

    pub fn total(&self) -> f32 {
        self.kinetic + self.thermal + self.severing + self.concussive
    }

    /// Channel with the largest magnitude (ties resolved in `Channel::ALL` order).
    pub fn dominant(&self) -> Channel {
        let mut best = Channel::Kinetic;
        for c in Channel::ALL {
            if self.get(c) > self.get(best) {
                best = c;
            }
        }
        best
    }
}

impl Add for ForceVector {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self::new(
            self.kinetic + o.kinetic,
            self.thermal + o.thermal,
            self.severing + o.severing,
            self.concussive + o.concussive,
        )
    }
}

impl AddAssign for ForceVector {
    fn add_assign(&mut self, o: Self) {
        *self = *self + o;
    }
}

impl Mul<f32> for ForceVector {
    type Output = Self;
    fn mul(self, k: f32) -> Self {
        Self::new(self.kinetic * k, self.thermal * k, self.severing * k, self.concussive * k)
    }
}

/// How a target responds to force.
///
/// `affinity` scales each incoming channel into *effective force* (1.0 = full,
/// 0.0 = immune). The thresholds implement the overkill-yield rule.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialResistance {
    pub affinity: ForceVector,
    /// Hardness floor F_min: single hits below this deflect entirely.
    pub hardness_floor: f32,
    /// Vaporization ceiling F_max: hits above this destroy yield. `None` for
    /// things with nothing to harvest (enemies, walls).
    pub vaporization_ceiling: Option<f32>,
}

/// Result of one hit against a material.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HitOutcome {
    /// F < F_min: no damage, no yield.
    Deflected,
    /// F_min ≤ F ≤ F_max: full damage, 100% pure yield.
    Pure { damage: f32 },
    /// F > F_max: node breaks rapidly but yields only slag (fraction in 0.10–0.25).
    Overkill { damage: f32, slag_fraction: f32 },
}

impl HitOutcome {
    pub fn damage(&self) -> f32 {
        match *self {
            HitOutcome::Deflected => 0.0,
            HitOutcome::Pure { damage } | HitOutcome::Overkill { damage, .. } => damage,
        }
    }

    /// Fraction of the node's base yield that is returned as *pure* resource.
    pub fn pure_yield_fraction(&self) -> f32 {
        match self {
            HitOutcome::Pure { .. } => 1.0,
            _ => 0.0,
        }
    }
}

/// Overkill hits break nodes this much faster.
pub const OVERKILL_DAMAGE_MULT: f32 = 2.0;
pub const SLAG_MAX: f32 = 0.25;
pub const SLAG_MIN: f32 = 0.10;

impl MaterialResistance {
    pub const fn new(affinity: ForceVector, floor: f32, ceiling: Option<f32>) -> Self {
        Self { affinity, hardness_floor: floor, vaporization_ceiling: ceiling }
    }

    /// Effective single-hit force after per-channel affinity.
    pub fn effective_force(&self, f: &ForceVector) -> f32 {
        Channel::ALL.iter().map(|&c| f.get(c) * self.affinity.get(c)).sum()
    }

    /// Apply the overkill-yield formula (GDD §3).
    ///
    /// Slag fraction slides linearly from 25% just above F_max down to 10% at
    /// 2×F_max and beyond.
    pub fn evaluate(&self, f: &ForceVector) -> HitOutcome {
        let eff = self.effective_force(f);
        if eff < self.hardness_floor || eff <= 0.0 {
            return HitOutcome::Deflected;
        }
        match self.vaporization_ceiling {
            Some(max) if eff > max => {
                let over = ((eff - max) / max).clamp(0.0, 1.0);
                let slag = SLAG_MAX - (SLAG_MAX - SLAG_MIN) * over;
                HitOutcome::Overkill { damage: eff * OVERKILL_DAMAGE_MULT, slag_fraction: slag }
            }
            _ => HitOutcome::Pure { damage: eff },
        }
    }

    /// Harvest efficiency in 0..=1 for telemetry ("target harvest efficiency").
    pub fn harvest_efficiency(&self, f: &ForceVector) -> f32 {
        match self.evaluate(f) {
            HitOutcome::Deflected => 0.0,
            HitOutcome::Pure { .. } => 1.0,
            HitOutcome::Overkill { slag_fraction, .. } => slag_fraction,
        }
    }
}

/// Reference materials used by the world and by telemetry.
pub mod materials {
    use super::*;

    /// Timber: severing cuts cleanly, thermal chars it. Low floor, low ceiling.
    pub const TIMBER: MaterialResistance =
        MaterialResistance::new(ForceVector::new(0.5, 0.6, 1.4, 0.4), 6.0, Some(60.0));
    /// Surface stone / boulder.
    pub const STONE: MaterialResistance =
        MaterialResistance::new(ForceVector::new(1.0, 0.5, 0.2, 1.0), 20.0, Some(140.0));
    /// Iron ore: needs ≥ 65 Kinetic/Thermal (GDD example). Severing barely scratches it.
    pub const IRON_ORE: MaterialResistance =
        MaterialResistance::new(ForceVector::new(1.0, 1.0, 0.15, 0.6), 65.0, Some(180.0));
    /// Brittle crystal: shatters under concussive force, vaporizes easily.
    pub const CRYSTAL: MaterialResistance =
        MaterialResistance::new(ForceVector::new(0.4, 0.3, 0.2, 1.6), 25.0, Some(90.0));
    /// Scrap seams: thermal melts them out.
    pub const SCRAP_SEAM: MaterialResistance =
        MaterialResistance::new(ForceVector::new(0.4, 1.2, 0.3, 0.3), 15.0, Some(110.0));
    /// Unarmored flesh/drone shell. Nothing to harvest, no floor.
    pub const DRONE_SHELL: MaterialResistance =
        MaterialResistance::new(ForceVector::new(1.0, 0.9, 1.3, 0.7), 0.0, None);
    /// Armored exoskeleton: ignores weak hits, thermal strips it.
    pub const EXOSKELETON: MaterialResistance =
        MaterialResistance::new(ForceVector::new(0.8, 1.2, 0.3, 0.6), 18.0, None);
    /// Player-built base wall.
    pub const BASE_WALL: MaterialResistance =
        MaterialResistance::new(ForceVector::new(0.6, 0.4, 0.2, 1.0), 10.0, None);
}

#[cfg(test)]
mod tests {
    use super::materials::*;
    use super::*;

    #[test]
    fn bare_hands_deflect_off_iron() {
        let hands = ForceVector::new(2.0, 0.0, 0.0, 0.0);
        assert_eq!(IRON_ORE.evaluate(&hands), HitOutcome::Deflected);
    }

    #[test]
    fn iron_floor_is_65_kinetic_or_thermal() {
        assert_eq!(
            IRON_ORE.evaluate(&ForceVector::new(64.9, 0.0, 0.0, 0.0)),
            HitOutcome::Deflected
        );
        assert!(matches!(
            IRON_ORE.evaluate(&ForceVector::new(65.0, 0.0, 0.0, 0.0)),
            HitOutcome::Pure { .. }
        ));
        assert!(matches!(
            IRON_ORE.evaluate(&ForceVector::new(0.0, 65.0, 0.0, 0.0)),
            HitOutcome::Pure { .. }
        ));
    }

    #[test]
    fn overkill_yields_slag_between_10_and_25_percent() {
        let just_over = IRON_ORE.evaluate(&ForceVector::new(181.0, 0.0, 0.0, 0.0));
        let way_over = IRON_ORE.evaluate(&ForceVector::new(1000.0, 0.0, 0.0, 0.0));
        match (just_over, way_over) {
            (
                HitOutcome::Overkill { slag_fraction: a, damage: da },
                HitOutcome::Overkill { slag_fraction: b, .. },
            ) => {
                assert!(a <= 0.25 && a > 0.24, "{a}");
                assert!((b - 0.10).abs() < 1e-6, "{b}");
                assert!(da > 181.0, "overkill breaks faster");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn enemies_have_no_ceiling() {
        let huge = ForceVector::new(9999.0, 0.0, 0.0, 0.0);
        assert!(matches!(DRONE_SHELL.evaluate(&huge), HitOutcome::Pure { .. }));
    }

    #[test]
    fn severing_fells_timber_in_window() {
        let saw = ForceVector::new(0.0, 0.0, 30.0, 0.0);
        assert_eq!(TIMBER.harvest_efficiency(&saw), 1.0);
    }

    #[test]
    fn dominant_channel() {
        assert_eq!(ForceVector::new(1.0, 5.0, 2.0, 0.0).dominant(), Channel::Thermal);
    }
}
