//! Enemy archetypes. Each one pressures a different tool or chassis trade-off.
//!
//! | Enemy | Armor | Forces |
//! |---|---|---|
//! | Scrap-Golem | 60 | amplified single-target force / volatile burst |
//! | Swarm Mite | 12, tiny HP, packs | AoE, chain, split-on-impact |
//! | Shield Warden | 140 front / 20 rear | ricochet or flanking |
//! | Volatile Sapper | 8, explodes on death | quick precision shots, spacing |
//! | Resonance Stalker | 30, ranged | long beams or chains; only at high raid heat |

use super::economy::{Resource, golem};
use super::force::MaterialResistance;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EnemyKind {
    ScrapGolem,
    SwarmMite,
    ShieldWarden,
    VolatileSapper,
    ResonanceStalker,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnemySpec {
    pub name: &'static str,
    pub material: MaterialResistance,
    pub radius_m: f32,
    pub mass: f32,
    pub speed_m: f32,
    pub aggro_m: f32,
    /// Melee reach beyond both bodies' radii.
    pub reach_m: f32,
    pub damage: f32,
    pub windup: f32,
    pub cooldown: f32,
    pub knockback: f32,
    pub salvage: (Resource, u32),
}

impl EnemyKind {
    pub const ALL: [EnemyKind; 5] = [
        EnemyKind::ScrapGolem,
        EnemyKind::SwarmMite,
        EnemyKind::ShieldWarden,
        EnemyKind::VolatileSapper,
        EnemyKind::ResonanceStalker,
    ];

    pub const fn spec(self) -> EnemySpec {
        match self {
            EnemyKind::ScrapGolem => EnemySpec {
                name: "Scrap-Golem",
                material: golem::MATERIAL,
                radius_m: 1.8,
                mass: 400.0,
                speed_m: golem::SPEED_M,
                aggro_m: golem::AGGRO_M,
                reach_m: golem::SLAM_RANGE_M,
                damage: golem::SLAM_DAMAGE,
                windup: golem::SLAM_WINDUP,
                cooldown: golem::SLAM_COOLDOWN,
                knockback: golem::SLAM_KNOCKBACK,
                salvage: golem::SALVAGE,
            },
            EnemyKind::SwarmMite => EnemySpec {
                name: "Swarm Mite",
                material: MaterialResistance::enemy(18.0, 12.0),
                radius_m: 0.5,
                mass: 8.0,
                speed_m: 10.0,
                aggro_m: 34.0,
                reach_m: 0.6,
                damage: 5.0,
                windup: 0.12,
                cooldown: 0.7,
                knockback: 2.0,
                salvage: (Resource::Iron, 1),
            },
            EnemyKind::ShieldWarden => EnemySpec {
                name: "Shield Warden",
                // Base (rear) armor; the front plate comes from `WARDEN_ARMOR`.
                material: MaterialResistance::enemy(600.0, WARDEN_ARMOR.rear),
                radius_m: 1.6,
                mass: 600.0,
                speed_m: 2.4,
                aggro_m: 30.0,
                reach_m: 2.0,
                damage: 14.0,
                windup: 0.8,
                cooldown: 1.8,
                knockback: 20.0,
                salvage: (Resource::Iron, 10),
            },
            EnemyKind::VolatileSapper => EnemySpec {
                name: "Volatile Sapper",
                material: MaterialResistance::enemy(40.0, 8.0),
                radius_m: 0.8,
                mass: 30.0,
                speed_m: 7.0,
                aggro_m: 40.0,
                reach_m: 1.0,
                damage: 0.0, // it damages by exploding
                windup: SAPPER_FUSE,
                cooldown: 0.0,
                knockback: 0.0,
                salvage: (Resource::Charcoal, 2),
            },
            EnemyKind::ResonanceStalker => EnemySpec {
                name: "Resonance Stalker",
                material: MaterialResistance::enemy(140.0, 30.0),
                radius_m: 1.0,
                mass: 60.0,
                speed_m: 6.0,
                aggro_m: 45.0,
                reach_m: 0.0, // ranged
                damage: STALKER_BOLT_DAMAGE,
                windup: 0.5,
                cooldown: STALKER_FIRE_EVERY,
                knockback: 4.0,
                salvage: (Resource::Crystal, 1),
            },
        }
    }
}

/// Front-arc armor: tough facing the threat, soft from behind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DirectionalArmor {
    pub front: f32,
    pub rear: f32,
    /// Full width of the front arc (radians).
    pub front_arc: f32,
}

pub const WARDEN_ARMOR: DirectionalArmor = DirectionalArmor {
    front: 140.0,
    rear: 20.0,
    front_arc: 2.1,
};

impl DirectionalArmor {
    /// Armor against a hit travelling along `incoming` onto a body facing `facing`.
    /// The hit lands on the front when it arrives *from* within the front arc.
    pub fn armor_against(&self, facing: (f32, f32), incoming: (f32, f32)) -> f32 {
        let from = (-incoming.0, -incoming.1);
        let (fl, il) = (
            (facing.0 * facing.0 + facing.1 * facing.1).sqrt(),
            (from.0 * from.0 + from.1 * from.1).sqrt(),
        );
        if fl == 0.0 || il == 0.0 {
            return self.front;
        }
        let cos = (facing.0 * from.0 + facing.1 * from.1) / (fl * il);
        if cos >= (self.front_arc / 2.0).cos() {
            self.front
        } else {
            self.rear
        }
    }
}

/// Sappers detonate this long after reaching their target.
pub const SAPPER_FUSE: f32 = 0.6;
pub const SAPPER_BLAST_RADIUS_M: f32 = 4.5;
pub const SAPPER_BLAST_FORCE: f32 = 120.0;
pub const SAPPER_PLAYER_DAMAGE: f32 = 24.0;

pub const STALKER_PREFERRED_M: (f32, f32) = (14.0, 22.0);
pub const STALKER_FIRE_EVERY: f32 = 2.2;
pub const STALKER_BOLT_DAMAGE: f32 = 12.0;
pub const STALKER_BOLT_SPEED_M: f32 = 22.0;

/// Raid composition by how many raids have already hit this save.
/// The first raid is exactly two golems (the MVP loop depends on it); later
/// raids escalate, and Resonance Stalkers only appear at high raid heat.
pub fn raid_wave(raid_index: u32) -> Vec<EnemyKind> {
    use EnemyKind::*;
    match raid_index {
        0 => vec![ScrapGolem, ScrapGolem],
        1 => [vec![ScrapGolem; 2], vec![SwarmMite; 6]].concat(),
        _ => [
            vec![ScrapGolem; 2],
            vec![SwarmMite; 8],
            vec![VolatileSapper; 2],
            vec![ResonanceStalker],
        ]
        .concat(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::force::{ForceVector, HitOutcome};

    #[test]
    fn first_raid_is_exactly_two_golems() {
        assert_eq!(
            raid_wave(0),
            vec![EnemyKind::ScrapGolem, EnemyKind::ScrapGolem]
        );
    }

    #[test]
    fn stalkers_only_at_high_raid_heat() {
        assert!(!raid_wave(0).contains(&EnemyKind::ResonanceStalker));
        assert!(!raid_wave(1).contains(&EnemyKind::ResonanceStalker));
        assert!(raid_wave(2).contains(&EnemyKind::ResonanceStalker));
        assert!(
            raid_wave(1)
                .iter()
                .filter(|k| **k == EnemyKind::SwarmMite)
                .count()
                >= 6
        );
    }

    #[test]
    fn warden_front_plate_vs_rear() {
        let facing = (1.0, 0.0);
        // A shot travelling West (-x) hits the front of a body facing East.
        assert_eq!(WARDEN_ARMOR.armor_against(facing, (-1.0, 0.0)), 140.0);
        // A shot travelling East hits it from behind.
        assert_eq!(WARDEN_ARMOR.armor_against(facing, (1.0, 0.0)), 20.0);
        // A frontal 125-force breaker deflects; the same shot from behind lands.
        let mut w = EnemyKind::ShieldWarden.spec().material;
        let f = ForceVector::new(50.0, 60.0, 10.0, 5.0);
        assert_eq!(
            w.apply_hit_with_armor(&f, WARDEN_ARMOR.armor_against(facing, (-1.0, 0.0)))
                .outcome,
            HitOutcome::Deflected
        );
        assert_eq!(
            w.apply_hit_with_armor(&f, WARDEN_ARMOR.armor_against(facing, (1.0, 0.0)))
                .outcome,
            HitOutcome::PureYield
        );
    }

    #[test]
    fn mites_die_to_any_real_shot_but_shrug_off_fists() {
        let mite = EnemyKind::SwarmMite.spec().material;
        assert_eq!(
            mite.classify(&crate::core::economy::BARE_HANDS),
            HitOutcome::Deflected
        );
        // A bare core (50) or a halved fragment (25) both kill a mite in one hit.
        let mut m = mite;
        assert!(
            m.apply_hit(&ForceVector::new(
                15.0 * 0.5,
                20.0 * 0.5,
                10.0 * 0.5,
                5.0 * 0.5
            ))
            .destroyed
        );
    }
}
