//! Inventory, loose pickups, and crafting.

use std::collections::{BTreeMap, BTreeSet};

use aether_core::frame::{Chassis, FrameSpec, frames};
use aether_core::grid::{ChassisGrid, CoreKind, EmitterKind, Modifier, Part, Tile, TileKind};
use bevy::prelude::*;

use crate::GameSet;
use crate::player::{Loadout, Player};
use crate::world::{Workbench, spawn_floater};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Raw {
    Wood,
    Stone,
    Iron,
    Crystal,
    Scrap,
    Slag,
    Charcoal,
}

impl Raw {
    pub const ALL: [Raw; 7] =
        [Raw::Wood, Raw::Stone, Raw::Iron, Raw::Crystal, Raw::Scrap, Raw::Slag, Raw::Charcoal];

    pub fn name(self) -> &'static str {
        match self {
            Raw::Wood => "Wood",
            Raw::Stone => "Stone",
            Raw::Iron => "Iron",
            Raw::Crystal => "Crystal",
            Raw::Scrap => "Scrap",
            Raw::Slag => "Slag",
            Raw::Charcoal => "Charcoal",
        }
    }

    pub fn color(self) -> Color {
        match self {
            Raw::Wood => Color::srgb(0.55, 0.36, 0.18),
            Raw::Stone => Color::srgb(0.55, 0.55, 0.55),
            Raw::Iron => Color::srgb(0.70, 0.45, 0.35),
            Raw::Crystal => Color::srgb(0.55, 0.85, 1.0),
            Raw::Scrap => Color::srgb(0.75, 0.72, 0.45),
            Raw::Slag => Color::srgb(0.30, 0.22, 0.20),
            Raw::Charcoal => Color::srgb(0.15, 0.15, 0.15),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    Raw(Raw, u32),
    Part(Part),
    /// Replicator-printed clone of a part (fragile: never survives a detonation).
    Synthetic(Part),
}

impl Item {
    pub fn from_tile(t: Tile) -> Self {
        if t.synthetic { Item::Synthetic(t.kind) } else { Item::Part(t.kind) }
    }
}

#[derive(Resource, Default, Debug)]
pub struct Inventory {
    pub res: BTreeMap<Raw, u32>,
    pub parts: BTreeMap<Part, u32>,
    pub synthetic: BTreeMap<Part, u32>,
    /// Every genuine part kind the player has ever held — what replicators can clone.
    pub discovered: BTreeSet<Part>,
}

impl Inventory {
    pub fn count(&self, r: Raw) -> u32 {
        self.res.get(&r).copied().unwrap_or(0)
    }
    pub fn add(&mut self, item: Item) {
        match item {
            Item::Raw(r, n) => *self.res.entry(r).or_default() += n,
            Item::Part(p) => {
                *self.parts.entry(p).or_default() += 1;
                self.discovered.insert(p);
            }
            Item::Synthetic(p) => *self.synthetic.entry(p).or_default() += 1,
        }
    }
    pub fn take(&mut self, r: Raw, n: u32) -> u32 {
        let have = self.res.entry(r).or_default();
        let took = n.min(*have);
        *have -= took;
        took
    }
    /// Remove one part (genuine or synthetic) from the inventory.
    pub fn take_part(&mut self, p: Part, synthetic: bool) -> bool {
        let map = if synthetic { &mut self.synthetic } else { &mut self.parts };
        match map.get_mut(&p) {
            Some(n) if *n > 0 => {
                *n -= 1;
                true
            }
            _ => false,
        }
    }
    pub fn can_afford(&self, cost: &[(Raw, u32)]) -> bool {
        cost.iter().all(|&(r, n)| self.count(r) >= n)
    }
    pub fn pay(&mut self, cost: &[(Raw, u32)]) -> bool {
        if !self.can_afford(cost) {
            return false;
        }
        for &(r, n) in cost {
            *self.res.get_mut(&r).unwrap() -= n;
        }
        true
    }
}

/// A loose item lying in the world.
#[derive(Component)]
pub struct Pickup {
    pub item: Item,
    /// Small delay so freshly scattered salvage doesn't vanish instantly.
    pub arm: f32,
}

pub fn spawn_pickup(commands: &mut Commands, pos: Vec2, item: Item) {
    let (color, size) = match item {
        Item::Raw(r, _) => (r.color(), 9.0),
        Item::Part(_) => (Color::srgb(0.95, 0.85, 0.25), 12.0),
        Item::Synthetic(_) => (Color::srgb(0.6, 0.95, 0.9), 11.0),
    };
    commands.spawn((
        Pickup { item, arm: 0.6 },
        Sprite::from_color(color, Vec2::splat(size)),
        Transform::from_translation(pos.extend(2.0)).with_rotation(Quat::from_rotation_z(0.785)),
    ));
}

pub enum Product {
    Frame(FrameSpec),
    Part(Part),
}

pub struct Recipe {
    pub product: Product,
    pub cost: &'static [(Raw, u32)],
}

impl Recipe {
    pub fn name(&self) -> &'static str {
        match &self.product {
            Product::Frame(f) => f.name,
            Product::Part(p) => p.name(),
        }
    }
}

use Raw::*;
pub static RECIPES: &[Recipe] = &[
    Recipe { product: Product::Frame(frames::REGULATED_3X3), cost: &[(Iron, 6), (Scrap, 6)] },
    Recipe { product: Product::Frame(frames::VOLATILE_3X3), cost: &[(Iron, 3), (Scrap, 8)] },
    Recipe {
        product: Product::Frame(frames::VOLATILE_5X5),
        cost: &[(Iron, 12), (Scrap, 10), (Crystal, 4)],
    },
    Recipe {
        product: Product::Part(TileKind::Core(CoreKind::Scrap)),
        cost: &[(Scrap, 4), (Stone, 2)],
    },
    Recipe {
        product: Product::Part(TileKind::Core(CoreKind::Aether)),
        cost: &[(Iron, 6), (Crystal, 4)],
    },
    Recipe {
        product: Product::Part(TileKind::Core(CoreKind::Chem)),
        cost: &[(Charcoal, 4), (Scrap, 4), (Crystal, 2)],
    },
    Recipe {
        product: Product::Part(TileKind::Modifier(Modifier::ThermalValve)),
        cost: &[(Scrap, 4), (Iron, 2)],
    },
    Recipe {
        product: Product::Part(TileKind::Modifier(Modifier::KineticAmp)),
        cost: &[(Iron, 3), (Stone, 2)],
    },
    Recipe {
        product: Product::Part(TileKind::Modifier(Modifier::SeveringEdge)),
        cost: &[(Iron, 4), (Wood, 2)],
    },
    Recipe {
        product: Product::Part(TileKind::Modifier(Modifier::ConcussiveCoil)),
        cost: &[(Crystal, 3), (Stone, 2)],
    },
    Recipe {
        product: Product::Part(TileKind::Modifier(Modifier::RegulatorValve)),
        cost: &[(Scrap, 4), (Crystal, 2)],
    },
    Recipe {
        product: Product::Part(TileKind::Modifier(Modifier::RangeLens)),
        cost: &[(Crystal, 3)],
    },
    Recipe {
        product: Product::Part(TileKind::Modifier(Modifier::ChemOverclocker)),
        cost: &[(Scrap, 6), (Crystal, 4), (Slag, 2)],
    },
    Recipe { product: Product::Part(TileKind::Modifier(Modifier::Conduit)), cost: &[(Scrap, 2)] },
    Recipe { product: Product::Part(TileKind::Splitter), cost: &[(Iron, 3), (Scrap, 2)] },
    Recipe { product: Product::Part(TileKind::DualTrigger), cost: &[(Scrap, 5), (Crystal, 2)] },
    Recipe { product: Product::Part(TileKind::Emitter(EmitterKind::Bolt)), cost: &[(Iron, 2)] },
    Recipe {
        product: Product::Part(TileKind::Emitter(EmitterKind::Disc)),
        cost: &[(Iron, 3), (Wood, 1)],
    },
    Recipe {
        product: Product::Part(TileKind::Emitter(EmitterKind::Torch)),
        cost: &[(Scrap, 3), (Charcoal, 1)],
    },
    Recipe {
        product: Product::Part(TileKind::Emitter(EmitterKind::Ram)),
        cost: &[(Stone, 3), (Iron, 2)],
    },
];

/// Crude Scrap Pipe: craftable anywhere, from bare-handed forage (GDD §6).
/// Raw materials to build one fully wired copy of a chassis from scratch
/// (frame + every part's recipe). Used by the Auto-Assembler.
pub fn blueprint_cost(spec: &FrameSpec, grid: &ChassisGrid) -> Vec<(Raw, u32)> {
    let mut total: BTreeMap<Raw, u32> = BTreeMap::new();
    let mut add = |cost: &[(Raw, u32)]| {
        for &(r, n) in cost {
            *total.entry(r).or_default() += n;
        }
    };
    match RECIPES.iter().find(|r| matches!(r.product, Product::Frame(f) if f.name == spec.name)) {
        Some(r) => add(r.cost),
        None => add(CRUDE_PIPE_COST),
    }
    for (_, tile) in grid.tiles() {
        if let Some(r) = RECIPES.iter().find(|r| matches!(r.product, Product::Part(p) if p == tile.kind)) {
            add(r.cost);
        }
    }
    total.into_iter().collect()
}

pub const CRUDE_PIPE_COST: &[(Raw, u32)] = &[(Wood, 2), (Stone, 2)];

#[derive(Resource, Default)]
pub struct Crafting {
    pub selected: usize,
    pub near_bench: bool,
}

pub struct ItemsPlugin;

impl Plugin for ItemsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Inventory>()
            .init_resource::<Crafting>()
            .add_systems(Startup, starting_inventory)
            .add_systems(Update, (collect_pickups, crafting).in_set(GameSet::Resolve));
    }
}

fn starting_inventory(mut inv: ResMut<Inventory>) {
    use TileKind as T;
    for (part, n) in [
        (T::Modifier(Modifier::ThermalValve), 2),
        (T::Modifier(Modifier::Conduit), 3),
        (T::Modifier(Modifier::RangeLens), 1),
        (T::Modifier(Modifier::ChemOverclocker), 1),
        (T::Splitter, 1),
        (T::Core(CoreKind::Scrap), 1),
        (T::Emitter(EmitterKind::Bolt), 2),
        (T::Emitter(EmitterKind::Torch), 1),
    ] {
        inv.parts.insert(part, n);
        inv.discovered.insert(part);
    }
}

fn collect_pickups(
    mut commands: Commands,
    time: Res<Time>,
    mut inv: ResMut<Inventory>,
    player: Single<&Transform, With<Player>>,
    mut pickups: Query<(Entity, &mut Pickup, &mut Transform), Without<Player>>,
) {
    let p = player.translation.truncate();
    let dt = time.delta_secs();
    for (e, mut pickup, mut tf) in &mut pickups {
        pickup.arm -= dt;
        if pickup.arm > 0.0 {
            continue;
        }
        let pos = tf.translation.truncate();
        let d = p.distance(pos);
        if d < 22.0 {
            inv.add(pickup.item);
            let label = match pickup.item {
                Item::Raw(r, n) => format!("+{n} {}", r.name()),
                Item::Part(part) => format!("+ {}", part.name()),
                Item::Synthetic(part) => format!("+ {} (synthetic)", part.name()),
            };
            spawn_floater(&mut commands, pos, label, Color::srgb(0.9, 0.9, 0.7));
            commands.entity(e).despawn();
        } else if d < 110.0 {
            // Magnet.
            let step = (p - pos).normalize_or_zero() * 260.0 * dt;
            tf.translation += step.extend(0.0);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn crafting(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    mut inv: ResMut<Inventory>,
    mut crafting: ResMut<Crafting>,
    mut loadout: ResMut<Loadout>,
    editor: Res<crate::editor::EditorState>,
    player: Single<&Transform, With<Player>>,
    benches: Query<&Transform, (With<Workbench>, Without<Player>)>,
) {
    let p = player.translation.truncate();

    // Anti-softlock: Crude Scrap Pipe anywhere, no bench.
    if keys.just_pressed(KeyCode::KeyC) {
        if inv.pay(CRUDE_PIPE_COST) {
            loadout.add(Chassis::crude_pipe());
            spawn_floater(&mut commands, p, "Crafted Crude Scrap Pipe".into(), Color::WHITE);
        } else {
            spawn_floater(&mut commands, p, "Need 2 Wood + 2 Stone".into(), Color::srgb(1.0, 0.5, 0.4));
        }
    }

    crafting.near_bench =
        benches.iter().any(|b| b.translation.truncate().distance(p) < 120.0);
    if !crafting.near_bench || editor.open {
        return;
    }
    let n = RECIPES.len();
    if keys.just_pressed(KeyCode::ArrowDown) {
        crafting.selected = (crafting.selected + 1) % n;
    }
    if keys.just_pressed(KeyCode::ArrowUp) {
        crafting.selected = (crafting.selected + n - 1) % n;
    }
    if keys.just_pressed(KeyCode::Enter) {
        let recipe = &RECIPES[crafting.selected];
        if inv.pay(recipe.cost) {
            match &recipe.product {
                Product::Frame(spec) => loadout.add(Chassis::empty(*spec)),
                Product::Part(part) => inv.add(Item::Part(*part)),
            }
            spawn_floater(&mut commands, p, format!("Crafted {}", recipe.name()), Color::WHITE);
        } else {
            spawn_floater(&mut commands, p, "Not enough materials".into(), Color::srgb(1.0, 0.5, 0.4));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_core::grid::presets;

    #[test]
    fn crude_pipe_blueprint_cost_sums_frame_and_parts() {
        let cost = blueprint_cost(&frames::CRUDE_PIPE, &presets::crude_scrap_pipe());
        let get = |r| cost.iter().find(|(x, _)| *x == r).map_or(0, |(_, n)| *n);
        // frame 2W+2S, scrap core 4Sc+2S, kinetic amp 3I+2S, bolt 2I
        assert_eq!(get(Raw::Wood), 2);
        assert_eq!(get(Raw::Stone), 6);
        assert_eq!(get(Raw::Scrap), 4);
        assert_eq!(get(Raw::Iron), 5);
    }

    #[test]
    fn synthetic_parts_are_tracked_separately_and_not_discovered() {
        let mut inv = Inventory::default();
        inv.add(Item::Synthetic(TileKind::Splitter));
        assert!(inv.discovered.is_empty());
        assert!(!inv.take_part(TileKind::Splitter, false));
        assert!(inv.take_part(TileKind::Splitter, true));
    }
}
