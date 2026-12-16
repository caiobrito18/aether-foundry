//! Map generation, resource nodes, base structures, camera, floating text.

use aether_core::force::{MaterialResistance, materials};
use aether_core::frame::XorShift;
use avian2d::prelude::*;
use bevy::prelude::*;

use crate::combat::Health;
use crate::items::{Item, Pickup, Raw, spawn_pickup};
use crate::{GameSet, Layer};

pub const WORLD_HALF: f32 = 2000.0;
pub const BASE_RADIUS: f32 = 320.0;

/// Where each node type clusters: (kind, center, half-spread).
pub const BIOMES: [(NodeKind, Vec2, f32); 5] = [
    (NodeKind::Tree, Vec2::new(-1100.0, 200.0), 900.0),
    (NodeKind::Boulder, Vec2::ZERO, 1900.0),
    (NodeKind::IronVein, Vec2::new(1200.0, 1100.0), 650.0),
    (NodeKind::CrystalCluster, Vec2::new(1200.0, -1100.0), 600.0),
    (NodeKind::ScrapSeam, Vec2::new(0.0, -1300.0), 700.0),
];

/// Solid terrain: blocks movement, bounces saw discs.
#[derive(Component)]
pub struct Wall {
    pub half: Vec2,
}

/// Player-built base wall. Regulated frames' Harmonic Keys phase through it.
#[derive(Component)]
pub struct PlayerBuilt;

#[derive(Component)]
pub struct Workbench;

#[derive(Component)]
pub struct MedBay;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Tree,
    Boulder,
    IronVein,
    CrystalCluster,
    ScrapSeam,
}

impl NodeKind {
    pub const ALL: [NodeKind; 5] = [
        NodeKind::Tree,
        NodeKind::Boulder,
        NodeKind::IronVein,
        NodeKind::CrystalCluster,
        NodeKind::ScrapSeam,
    ];

    pub fn name(self) -> &'static str {
        match self {
            NodeKind::Tree => "Timber",
            NodeKind::Boulder => "Stone",
            NodeKind::IronVein => "Iron Ore",
            NodeKind::CrystalCluster => "Crystal",
            NodeKind::ScrapSeam => "Scrap Seam",
        }
    }

    pub fn material(self) -> MaterialResistance {
        match self {
            NodeKind::Tree => materials::TIMBER,
            NodeKind::Boulder => materials::STONE,
            NodeKind::IronVein => materials::IRON_ORE,
            NodeKind::CrystalCluster => materials::CRYSTAL,
            NodeKind::ScrapSeam => materials::SCRAP_SEAM,
        }
    }

    /// (hp, pure resource, base yield, slag resource, radius, color)
    fn stats(self) -> (f32, Raw, u32, Raw, f32, Color) {
        match self {
            NodeKind::Tree => (60.0, Raw::Wood, 4, Raw::Charcoal, 18.0, Color::srgb(0.18, 0.42, 0.20)),
            NodeKind::Boulder => (90.0, Raw::Stone, 4, Raw::Slag, 20.0, Color::srgb(0.45, 0.45, 0.47)),
            NodeKind::IronVein => (150.0, Raw::Iron, 4, Raw::Slag, 22.0, Color::srgb(0.55, 0.32, 0.25)),
            NodeKind::CrystalCluster => {
                (50.0, Raw::Crystal, 3, Raw::Slag, 16.0, Color::srgb(0.45, 0.80, 0.95))
            }
            NodeKind::ScrapSeam => (80.0, Raw::Scrap, 4, Raw::Slag, 18.0, Color::srgb(0.62, 0.58, 0.35)),
        }
    }
}

/// A harvestable node. Tracks, damage-weighted, how cleanly it was broken.
#[derive(Component)]
pub struct Harvestable {
    pub kind: NodeKind,
    pub pure: Raw,
    pub slag: Raw,
    pub base_yield: u32,
    pub pure_weight: f32,
    pub slag_weight: f32,
    pub total_weight: f32,
}

impl Harvestable {
    /// Items dropped when the node breaks.
    pub fn drops(&self) -> Vec<Item> {
        if self.total_weight <= 0.0 {
            return vec![];
        }
        let base = self.base_yield as f32;
        let pure = (base * self.pure_weight / self.total_weight).round() as u32;
        let slag = (base * self.slag_weight / self.total_weight).ceil() as u32;
        let mut out = vec![];
        if pure > 0 {
            out.push(Item::Raw(self.pure, pure));
        }
        if slag > 0 {
            out.push(Item::Raw(self.slag, slag));
        }
        out
    }
}

/// Floating combat/harvest text.
#[derive(Component)]
pub struct Floater {
    life: f32,
}

pub fn spawn_floater(commands: &mut Commands, pos: Vec2, text: String, color: Color) {
    commands.spawn((
        Floater { life: 1.1 },
        Text2d::new(text),
        TextFont { font_size: FontSize::Px(15.0), ..default() },
        TextColor(color),
        bevy::sprite::Text2dShadow::default(),
        Transform::from_translation((pos + Vec2::new(0.0, 18.0)).extend(20.0)),
    ));
}

#[derive(Component)]
pub struct MainCamera;

#[derive(Resource)]
pub struct WorldRng(pub XorShift);

impl WorldRng {
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.0.next_f32()
    }
}

#[derive(Resource)]
struct ForageTimer(Timer);

pub struct WorldPlugin;

impl Plugin for WorldPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(WorldRng(XorShift::new(0xAE7E_F0D2)))
            .insert_resource(ForageTimer(Timer::from_seconds(15.0, TimerMode::Repeating)))
            .add_systems(Startup, (spawn_camera, spawn_world))
            .add_systems(Update, (floaters, respawn_forage).in_set(GameSet::Present));
    }
}

fn spawn_camera(mut commands: Commands) {
    commands.spawn((Camera2d, MainCamera));
}

pub fn spawn_wall(commands: &mut Commands, center: Vec2, size: Vec2) {
    commands.spawn((
        Wall { half: size / 2.0 },
        Transform::from_translation(center.extend(0.0)),
        RigidBody::Static,
        Collider::rectangle(size.x, size.y),
        CollisionLayers::new(Layer::World, [Layer::Player, Layer::Enemy, Layer::Projectile]),
    ));
}

pub fn spawn_node(commands: &mut Commands, kind: NodeKind, pos: Vec2) {
    let (hp, pure, base_yield, slag, radius, _color) = kind.stats();
    commands.spawn((
        Harvestable {
            kind,
            pure,
            slag,
            base_yield,
            pure_weight: 0.0,
            slag_weight: 0.0,
            total_weight: 0.0,
        },
        Health::new(hp, kind.material()),
        Transform::from_translation(pos.extend(1.0)),
        RigidBody::Static,
        Collider::circle(radius),
        CollisionLayers::new(Layer::World, [Layer::Player, Layer::Enemy, Layer::Projectile]),
    ));
}

fn spawn_world(mut commands: Commands, mut rng: ResMut<WorldRng>) {
    // Ground.
    commands.spawn((
        Sprite::from_color(Color::srgb(0.085, 0.10, 0.08), Vec2::splat(WORLD_HALF * 2.0)),
        Transform::from_xyz(0.0, 0.0, -10.0),
    ));
    // Base pad.
    commands.spawn((
        Sprite::from_color(Color::srgb(0.13, 0.135, 0.15), Vec2::splat(BASE_RADIUS * 1.6)),
        Transform::from_xyz(0.0, 0.0, -9.0),
    ));

    // Boundary walls.
    let t = 40.0;
    let len = WORLD_HALF * 2.0 + t * 2.0;
    for (c, s) in [
        (Vec2::new(0.0, WORLD_HALF + t / 2.0), Vec2::new(len, t)),
        (Vec2::new(0.0, -WORLD_HALF - t / 2.0), Vec2::new(len, t)),
        (Vec2::new(WORLD_HALF + t / 2.0, 0.0), Vec2::new(t, len)),
        (Vec2::new(-WORLD_HALF - t / 2.0, 0.0), Vec2::new(t, len)),
    ] {
        spawn_wall(&mut commands, c, s);
    }
    // Scattered rock ridges (ricochet surfaces).
    for _ in 0..18 {
        let c = random_outside_base(&mut rng, 500.0);
        let horizontal = rng.0.next_f32() < 0.5;
        let l = rng.range(120.0, 320.0);
        let size = if horizontal { Vec2::new(l, 28.0) } else { Vec2::new(28.0, l) };
        spawn_wall(&mut commands, c, size);
    }

    // Base: workbench, med-bay, and a ring of base walls with gaps.
    commands.spawn((
        Workbench,
        Transform::from_xyz(-90.0, 60.0, 1.0),
        RigidBody::Static,
        Collider::rectangle(56.0, 36.0),
        CollisionLayers::new(Layer::World, [Layer::Player, Layer::Enemy]),
    ));
    commands.spawn((
        MedBay,
        Sprite::from_color(Color::srgba(0.2, 0.6, 0.35, 0.25), Vec2::splat(64.0)),
        Transform::from_xyz(90.0, 60.0, -1.0),
    ));
    for i in 0..16 {
        if i % 4 == 0 {
            continue; // Gates.
        }
        let a = i as f32 / 16.0 * std::f32::consts::TAU;
        let pos = Vec2::from_angle(a) * (BASE_RADIUS - 40.0);
        commands.spawn((
            PlayerBuilt,
            Health::new(220.0, materials::BASE_WALL),
            Transform::from_translation(pos.extend(1.0)).with_rotation(Quat::from_rotation_z(a)),
            RigidBody::Static,
            Collider::rectangle(30.0, 80.0),
            CollisionLayers::new(Layer::World, [Layer::Player, Layer::Enemy, Layer::Projectile]),
        ));
    }

    // Resource nodes, biased into biomes.
    let biome = |kind: NodeKind| -> (Vec2, f32) {
        BIOMES.iter().find(|(k, _, _)| *k == kind).map(|&(_, c, s)| (c, s)).unwrap()
    };
    for (kind, count) in [
        (NodeKind::Tree, 70),
        (NodeKind::Boulder, 45),
        (NodeKind::IronVein, 28),
        (NodeKind::CrystalCluster, 22),
        (NodeKind::ScrapSeam, 26),
    ] {
        let (center, spread) = biome(kind);
        let mut placed = 0;
        while placed < count {
            let p = center + Vec2::new(rng.range(-spread, spread), rng.range(-spread, spread));
            if p.length() < BASE_RADIUS + 60.0 || p.abs().max_element() > WORLD_HALF - 60.0 {
                continue;
            }
            spawn_node(&mut commands, kind, p);
            placed += 1;
        }
    }

    // Loose forage near base so bare-handed recovery is always possible.
    for _ in 0..14 {
        spawn_forage(&mut commands, &mut rng);
    }
}

fn random_outside_base(rng: &mut WorldRng, min: f32) -> Vec2 {
    loop {
        let p = Vec2::new(
            rng.range(-WORLD_HALF + 100.0, WORLD_HALF - 100.0),
            rng.range(-WORLD_HALF + 100.0, WORLD_HALF - 100.0),
        );
        if p.length() > min {
            return p;
        }
    }
}

fn spawn_forage(commands: &mut Commands, rng: &mut WorldRng) {
    let a = rng.range(0.0, std::f32::consts::TAU);
    let r = rng.range(BASE_RADIUS + 20.0, BASE_RADIUS + 450.0);
    let item = match (rng.0.next_f32() * 3.0) as u32 {
        0 => Item::Raw(Raw::Wood, 1),
        1 => Item::Raw(Raw::Stone, 1),
        _ => Item::Raw(Raw::Scrap, 1),
    };
    spawn_pickup(commands, Vec2::from_angle(a) * r, item);
}

fn respawn_forage(
    mut commands: Commands,
    time: Res<Time>,
    mut timer: ResMut<ForageTimer>,
    mut rng: ResMut<WorldRng>,
    pickups: Query<&Pickup>,
) {
    if timer.0.tick(time.delta()).just_finished() && pickups.iter().count() < 40 {
        for _ in 0..3 {
            spawn_forage(&mut commands, &mut rng);
        }
    }
}

fn floaters(
    mut commands: Commands,
    time: Res<Time>,
    mut q: Query<(Entity, &mut Floater, &mut Transform, &mut TextColor)>,
) {
    let dt = time.delta_secs();
    for (e, mut f, mut tf, mut color) in &mut q {
        f.life -= dt;
        tf.translation.y += 40.0 * dt;
        // Pop in, then settle.
        tf.scale = Vec3::splat(1.0 + 0.35 * ((f.life - 0.9) / 0.2).clamp(0.0, 1.0));
        color.0.set_alpha(f.life.clamp(0.0, 1.0));
        if f.life <= 0.0 {
            commands.entity(e).despawn();
        }
    }
}
