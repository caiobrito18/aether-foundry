//! Resources, recipes, content definitions and yields for the MVP slice.

use std::collections::BTreeMap;

use super::force::{ForceVector, MaterialResistance};
use super::frame::FrameKind;
use super::grid::{ModuleKind, MuzzleKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Resource {
    Wood,
    Iron,
    /// Overkill product of timber.
    Charcoal,
    /// Overkill product of ore.
    Slag,
    /// Outer-ring reward: needed for Chain Coils and Fragment Heads.
    Crystal,
}

impl Resource {
    pub const ALL: [Resource; 5] = [
        Resource::Wood,
        Resource::Iron,
        Resource::Charcoal,
        Resource::Slag,
        Resource::Crystal,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Resource::Wood => "Wood",
            Resource::Iron => "Iron",
            Resource::Charcoal => "Charcoal",
            Resource::Slag => "Slag",
            Resource::Crystal => "Aether Crystal",
        }
    }
}

/// What the fabrication buttons can produce.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Craftable {
    Frame(FrameKind),
    Module(ModuleKind),
    AutomatedExtractor,
}

impl Craftable {
    pub fn name(self) -> &'static str {
        match self {
            Craftable::Frame(f) => f.spec().name,
            Craftable::Module(m) => m.name(),
            Craftable::AutomatedExtractor => "Automated Extractor",
        }
    }
}

pub struct Recipe {
    pub item: Craftable,
    pub cost: &'static [(Resource, u32)],
}

use Resource::*;

/// The starter kit (Regulated frame + Core + Thermal Valve + Arc Welder) totals
/// 10 Wood, and branches respawn forever, so the player can never soft-lock.
pub const RECIPES: &[Recipe] = &[
    Recipe {
        item: Craftable::Frame(FrameKind::Regulated),
        cost: &[(Wood, 5)],
    },
    Recipe {
        item: Craftable::Module(ModuleKind::PowerCore),
        cost: &[(Wood, 2)],
    },
    Recipe {
        item: Craftable::Module(ModuleKind::ThermalValve),
        cost: &[(Wood, 2)],
    },
    Recipe {
        item: Craftable::Module(ModuleKind::MuzzleEmitter(MuzzleKind::ArcWelder)),
        cost: &[(Wood, 1)],
    },
    Recipe {
        item: Craftable::Module(ModuleKind::Conduit),
        cost: &[(Wood, 1)],
    },
    Recipe {
        item: Craftable::Module(ModuleKind::KineticAmp),
        cost: &[(Wood, 4)],
    },
    Recipe {
        item: Craftable::Module(ModuleKind::ChemOverclocker),
        cost: &[(Wood, 5)],
    },
    Recipe {
        item: Craftable::Module(ModuleKind::RegulatorValve),
        cost: &[(Wood, 2), (Iron, 1)],
    },
    Recipe {
        item: Craftable::Module(ModuleKind::TSplitter),
        cost: &[(Wood, 2), (Iron, 2)],
    },
    Recipe {
        item: Craftable::Module(ModuleKind::MuzzleEmitter(MuzzleKind::KineticLauncher)),
        cost: &[(Iron, 2)],
    },
    Recipe {
        item: Craftable::Frame(FrameKind::Volatile),
        cost: &[(Iron, 15)],
    },
    Recipe {
        item: Craftable::AutomatedExtractor,
        cost: &[(Iron, 8), (Wood, 6)],
    },
    // Delivery modules: blast and ricochet from iron; chain and fragment need
    // outer-ring crystal, so exploration buys the crowd-control tools.
    Recipe {
        item: Craftable::Module(ModuleKind::BlastCharge),
        cost: &[(Iron, 3), (Charcoal, 1)],
    },
    Recipe {
        item: Craftable::Module(ModuleKind::RicochetPlate),
        cost: &[(Iron, 3)],
    },
    Recipe {
        item: Craftable::Module(ModuleKind::ChainCoil),
        cost: &[(Iron, 2), (Crystal, 2)],
    },
    Recipe {
        item: Craftable::Module(ModuleKind::FragmentHead),
        cost: &[(Iron, 2), (Crystal, 2)],
    },
];

pub fn recipe(item: Craftable) -> Option<&'static Recipe> {
    RECIPES.iter().find(|r| r.item == item)
}

/// A pile of raw resources (the player's pack).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stockpile(pub BTreeMap<Resource, u32>);

impl Stockpile {
    pub fn count(&self, r: Resource) -> u32 {
        self.0.get(&r).copied().unwrap_or(0)
    }
    pub fn add(&mut self, r: Resource, n: u32) {
        *self.0.entry(r).or_default() += n;
    }
    pub fn can_afford(&self, cost: &[(Resource, u32)]) -> bool {
        cost.iter().all(|&(r, n)| self.count(r) >= n)
    }
    /// Deduct `cost` if affordable. Returns whether it was paid.
    pub fn pay(&mut self, cost: &[(Resource, u32)]) -> bool {
        if !self.can_afford(cost) {
            return false;
        }
        for &(r, n) in cost {
            *self.0.get_mut(&r).expect("affordable") -= n;
        }
        true
    }
}

// ---- Content --------------------------------------------------------------

/// Bare-handed punch.
pub const BARE_HANDS: ForceVector = ForceVector::new(0.0, 2.0, 0.0, 0.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeKind {
    LooseBranch,
    TimberTree,
    IronVein,
    /// Outer ring: high floor, forces multi-channel amps or volatile rigs.
    AetherCrystal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NodeYield {
    pub pure: Resource,
    pub slag: Resource,
    pub amount: u32,
}

impl NodeKind {
    pub fn name(self) -> &'static str {
        match self {
            NodeKind::LooseBranch => "Loose Branch",
            NodeKind::TimberTree => "Timber Tree",
            NodeKind::IronVein => "Iron Ore Vein",
            NodeKind::AetherCrystal => "Aether Crystal",
        }
    }

    pub const fn material(self) -> MaterialResistance {
        match self {
            NodeKind::LooseBranch => MaterialResistance::node(4.0, 1.0, Some(60.0)),
            NodeKind::TimberTree => MaterialResistance::node(120.0, 20.0, Some(100.0)),
            NodeKind::IronVein => MaterialResistance::node(250.0, 65.0, Some(200.0)),
            NodeKind::AetherCrystal => MaterialResistance::node(300.0, 160.0, Some(380.0)),
        }
    }

    pub const fn yield_spec(self) -> NodeYield {
        match self {
            NodeKind::LooseBranch => NodeYield {
                pure: Wood,
                slag: Charcoal,
                amount: 2,
            },
            NodeKind::TimberTree => NodeYield {
                pure: Wood,
                slag: Charcoal,
                amount: 10,
            },
            NodeKind::IronVein => NodeYield {
                pure: Iron,
                slag: Slag,
                amount: 5,
            },
            NodeKind::AetherCrystal => NodeYield {
                pure: Crystal,
                slag: Slag,
                amount: 3,
            },
        }
    }

    /// Seconds until the node regrows after destruction. Ore veins are deep
    /// deposits: they refill immediately (so an extractor can work one forever).
    pub const fn respawn_secs(self) -> f32 {
        match self {
            NodeKind::LooseBranch => 20.0,
            NodeKind::TimberTree => 45.0,
            NodeKind::IronVein => 0.0,
            NodeKind::AetherCrystal => 90.0,
        }
    }
}

pub const SLAG_YIELD_FRACTION: f32 = 0.10;

/// What a destroyed node drops. Any overkill hit taints the whole node.
pub fn destruction_yield(y: NodeYield, overkilled: bool) -> (Resource, u32) {
    if overkilled {
        (
            y.slag,
            ((y.amount as f32) * SLAG_YIELD_FRACTION).ceil() as u32,
        )
    } else {
        (y.pure, y.amount)
    }
}

/// Scrap-Golem: chase + melee slam.
pub mod golem {
    use super::*;

    pub const MATERIAL: MaterialResistance = MaterialResistance::enemy(400.0, 60.0);
    pub const SALVAGE: (Resource, u32) = (Iron, 6);
    pub const SPEED_M: f32 = 3.2;
    pub const AGGRO_M: f32 = 28.0;
    pub const SLAM_RANGE_M: f32 = 2.6;
    pub const SLAM_WINDUP: f32 = 0.7;
    pub const SLAM_COOLDOWN: f32 = 1.6;
    pub const SLAM_DAMAGE: f32 = 22.0;
    pub const SLAM_KNOCKBACK: f32 = 14.0;
}

/// Automation and its side effect.
pub mod automation {
    /// The extractor pulls its trigger on this cadence (through the shared FireTool path).
    pub const EXTRACTOR_INTERVAL: f32 = 3.0;
    /// Resonance gained per trigger pull = shot pressure + this.
    pub const RESONANCE_BASE_PER_PULL: f32 = 6.0;
    pub const RAID_THRESHOLD: f32 = 60.0;
    pub const RAID_SIZE: usize = 2;
    pub const RESONANCE_DECAY_PER_SEC: f32 = 0.5;

    pub fn resonance_for_pull(shot_pressure: f32) -> f32 {
        shot_pressure + RESONANCE_BASE_PER_PULL
    }
}

pub const PLAYER_MAX_HP: f32 = 100.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starter_kit_costs_ten_wood() {
        let kit = [
            Craftable::Frame(FrameKind::Regulated),
            Craftable::Module(ModuleKind::PowerCore),
            Craftable::Module(ModuleKind::ThermalValve),
            Craftable::Module(ModuleKind::MuzzleEmitter(MuzzleKind::ArcWelder)),
        ];
        let wood: u32 = kit
            .iter()
            .map(|&c| recipe(c).unwrap().cost.iter().map(|(_, n)| n).sum::<u32>())
            .sum();
        assert_eq!(wood, 10);
        assert!(
            kit.iter()
                .all(|&c| recipe(c).unwrap().cost.iter().all(|(r, _)| *r == Wood))
        );
    }

    #[test]
    fn every_module_and_frame_is_craftable() {
        for m in ModuleKind::ALL {
            assert!(recipe(Craftable::Module(m)).is_some(), "{m:?}");
        }
        assert!(recipe(Craftable::Frame(FrameKind::Volatile)).is_some());
        assert_eq!(
            recipe(Craftable::Frame(FrameKind::Volatile)).unwrap().cost,
            &[(Iron, 15)]
        );
    }

    #[test]
    fn crystal_floor_rejects_mid_game_rigs() {
        use crate::core::force::HitOutcome;
        let crystal = NodeKind::AetherCrystal.material();
        // The step-3 breaker (125) deflects; a 175-force overclocked amp rig mines it.
        assert_eq!(
            crystal.classify(&ForceVector::new(50.0, 60.0, 10.0, 5.0)),
            HitOutcome::Deflected
        );
        assert_eq!(
            crystal.classify(&ForceVector::new(65.0, 80.0, 20.0, 10.0)),
            HitOutcome::PureYield
        );
    }

    #[test]
    fn stockpile_pay_is_all_or_nothing() {
        let mut s = Stockpile::default();
        s.add(Wood, 3);
        assert!(!s.pay(&[(Wood, 2), (Iron, 1)]));
        assert_eq!(s.count(Wood), 3);
        assert!(s.pay(&[(Wood, 2)]));
        assert_eq!(s.count(Wood), 1);
    }

    #[test]
    fn overkill_yields_ten_percent_slag() {
        assert_eq!(
            destruction_yield(NodeKind::TimberTree.yield_spec(), false),
            (Wood, 10)
        );
        assert_eq!(
            destruction_yield(NodeKind::TimberTree.yield_spec(), true),
            (Charcoal, 1)
        );
        assert_eq!(
            destruction_yield(NodeKind::IronVein.yield_spec(), true),
            (Slag, 1)
        );
    }

    #[test]
    fn bare_hands_break_branches_only() {
        assert_eq!(
            NodeKind::LooseBranch.material().classify(&BARE_HANDS),
            crate::core::force::HitOutcome::PureYield
        );
        assert_eq!(
            NodeKind::TimberTree.material().classify(&BARE_HANDS),
            crate::core::force::HitOutcome::Deflected
        );
        assert_eq!(
            golem::MATERIAL.classify(&BARE_HANDS),
            crate::core::force::HitOutcome::Deflected
        );
    }
}
