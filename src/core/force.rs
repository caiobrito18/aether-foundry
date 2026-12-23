//! Unified force & material resolution.
//!
//! Every emitter (handheld, machine, bare fist, blast) produces a
//! [`ForceVector`]. Every hittable thing (branch, tree, ore vein, golem, frame)
//! carries a [`MaterialResistance`]. One function, [`MaterialResistance::apply_hit`],
//! resolves all of them. There are no separate "tool power" or "weapon damage" stats.

use std::ops::{Add, AddAssign, Mul};

use bevy::ecs::component::Component;

/// Force channels a packet carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    Thermal,
    Kinetic,
    Severing,
    Concussive,
}

impl Channel {
    pub const ALL: [Channel; 4] = [
        Channel::Thermal,
        Channel::Kinetic,
        Channel::Severing,
        Channel::Concussive,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Channel::Thermal => "THM",
            Channel::Kinetic => "KIN",
            Channel::Severing => "SEV",
            Channel::Concussive => "CON",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ForceVector {
    pub thermal: f32,
    pub kinetic: f32,
    pub severing: f32,
    pub concussive: f32,
}

impl ForceVector {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0, 0.0);

    pub const fn new(thermal: f32, kinetic: f32, severing: f32, concussive: f32) -> Self {
        Self {
            thermal,
            kinetic,
            severing,
            concussive,
        }
    }

    pub fn get(&self, c: Channel) -> f32 {
        match c {
            Channel::Thermal => self.thermal,
            Channel::Kinetic => self.kinetic,
            Channel::Severing => self.severing,
            Channel::Concussive => self.concussive,
        }
    }

    /// Total effective force: the scalar every threshold is checked against.
    pub fn total(&self) -> f32 {
        self.thermal + self.kinetic + self.severing + self.concussive
    }

    /// Clamp every channel to at most `max`.
    pub fn clamp_each(self, max: f32) -> Self {
        Self::new(
            self.thermal.min(max),
            self.kinetic.min(max),
            self.severing.min(max),
            self.concussive.min(max),
        )
    }

    pub fn dominant(&self) -> Channel {
        let mut best = Channel::Thermal;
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
            self.thermal + o.thermal,
            self.kinetic + o.kinetic,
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
        Self::new(
            self.thermal * k,
            self.kinetic * k,
            self.severing * k,
            self.concussive * k,
        )
    }
}

/// Outcome class of a single hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitOutcome {
    /// Effective force below the threshold: 0 damage, 0 yield.
    Deflected,
    /// Inside the window: full damage, 100% pure yield on destruction.
    PureYield,
    /// Above the vaporization ceiling: full damage, yield drops to 10% slag.
    OverkillSlag,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitReport {
    pub outcome: HitOutcome,
    pub damage: f32,
    /// True only on the hit that took HP from above zero to zero or below.
    pub destroyed: bool,
}

/// Shared by harvestable nodes, structures and enemies.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MaterialResistance {
    pub max_hp: f32,
    pub hp: f32,
    /// Resource nodes: minimum single-hit force that does anything.
    pub hardness_floor: f32,
    /// Above this the material vaporizes into slag. `None` = no ceiling (enemies).
    pub vaporization_ceiling: Option<f32>,
    /// Enemies: plating that turns away weak hits.
    pub armor: f32,
}

impl MaterialResistance {
    pub const fn node(hp: f32, hardness_floor: f32, vaporization_ceiling: Option<f32>) -> Self {
        Self {
            max_hp: hp,
            hp,
            hardness_floor,
            vaporization_ceiling,
            armor: 0.0,
        }
    }

    pub const fn enemy(hp: f32, armor: f32) -> Self {
        Self {
            max_hp: hp,
            hp,
            hardness_floor: 0.0,
            vaporization_ceiling: None,
            armor,
        }
    }

    /// The effective force a hit must reach: `hardness_floor` for nodes,
    /// `armor` for enemies (whichever the material uses; they add).
    pub fn threshold(&self) -> f32 {
        self.hardness_floor + self.armor
    }

    /// Classify a hit without applying it (telemetry uses this).
    pub fn classify(&self, force: &ForceVector) -> HitOutcome {
        let f = force.total();
        if f < self.threshold() || f <= 0.0 {
            HitOutcome::Deflected
        } else {
            match self.vaporization_ceiling {
                Some(ceiling) if f > ceiling => HitOutcome::OverkillSlag,
                _ => HitOutcome::PureYield,
            }
        }
    }

    /// Classify against an explicit armor value (directional plating).
    pub fn classify_with_armor(&self, force: &ForceVector, armor: f32) -> HitOutcome {
        Self { armor, ..*self }.classify(force)
    }

    /// Resolve a hit where this hit's armor differs from the base (e.g. a
    /// Warden's front plate vs its rear).
    pub fn apply_hit_with_armor(&mut self, force: &ForceVector, armor: f32) -> HitReport {
        let base = self.armor;
        self.armor = armor;
        let r = self.apply_hit(force);
        self.armor = base;
        r
    }

    /// Resolve one hit: deflect, or deal full damage.
    pub fn apply_hit(&mut self, force: &ForceVector) -> HitReport {
        let outcome = self.classify(force);
        let damage = match outcome {
            HitOutcome::Deflected => 0.0,
            HitOutcome::PureYield | HitOutcome::OverkillSlag => force.total(),
        };
        let was_alive = self.hp > 0.0;
        self.hp -= damage;
        HitReport {
            outcome,
            damage,
            destroyed: was_alive && self.hp <= 0.0,
        }
    }

    pub fn is_destroyed(&self) -> bool {
        self.hp <= 0.0
    }

    pub fn restore(&mut self) {
        self.hp = self.max_hp;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TREE: MaterialResistance = MaterialResistance::node(120.0, 20.0, Some(100.0));

    #[test]
    fn deflect_below_floor() {
        let mut m = TREE;
        let r = m.apply_hit(&ForceVector::new(19.99, 0.0, 0.0, 0.0));
        assert_eq!(
            r,
            HitReport {
                outcome: HitOutcome::Deflected,
                damage: 0.0,
                destroyed: false
            }
        );
        assert_eq!(m.hp, 120.0);
    }

    #[test]
    fn floor_and_ceiling_are_inclusive_pure_window() {
        assert_eq!(
            TREE.classify(&ForceVector::new(20.0, 0.0, 0.0, 0.0)),
            HitOutcome::PureYield
        );
        assert_eq!(
            TREE.classify(&ForceVector::new(50.0, 50.0, 0.0, 0.0)),
            HitOutcome::PureYield
        );
        assert_eq!(
            TREE.classify(&ForceVector::new(50.0, 50.01, 0.0, 0.0)),
            HitOutcome::OverkillSlag
        );
    }

    #[test]
    fn overkill_still_deals_full_damage() {
        let mut m = TREE;
        let r = m.apply_hit(&ForceVector::new(130.0, 0.0, 0.0, 0.0));
        assert_eq!(r.outcome, HitOutcome::OverkillSlag);
        assert_eq!(r.damage, 130.0);
        assert!(r.destroyed);
    }

    #[test]
    fn enemies_use_armor_and_have_no_ceiling() {
        let golem = MaterialResistance::enemy(400.0, 60.0);
        assert_eq!(
            golem.classify(&ForceVector::new(0.0, 59.9, 0.0, 0.0)),
            HitOutcome::Deflected
        );
        assert_eq!(
            golem.classify(&ForceVector::new(0.0, 60.0, 0.0, 0.0)),
            HitOutcome::PureYield
        );
        assert_eq!(
            golem.classify(&ForceVector::new(9999.0, 0.0, 0.0, 0.0)),
            HitOutcome::PureYield
        );
    }

    #[test]
    fn destroyed_reported_once() {
        let mut m = MaterialResistance::node(10.0, 1.0, None);
        let f = ForceVector::new(0.0, 6.0, 0.0, 0.0);
        assert!(!m.apply_hit(&f).destroyed);
        assert!(m.apply_hit(&f).destroyed);
        assert!(!m.apply_hit(&f).destroyed, "already dead");
    }

    #[test]
    fn clamp_each_channel() {
        let f = ForceVector::new(100.0, 10.0, 80.0, 75.0).clamp_each(75.0);
        assert_eq!(f, ForceVector::new(75.0, 10.0, 75.0, 75.0));
    }
}
