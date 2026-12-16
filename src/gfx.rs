//! Procedural graphics: shapes, shadows, particles, bloom, camera shake.
//!
//! Gameplay modules spawn *logic* entities only. This module notices them
//! (`Added<T>`) and attaches layered vector visuals as children, so art can
//! change without touching rules. Effects are requested via the [`Fx`] message.

use aether_core::frame::{FrameArchetype, XorShift};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;

use crate::GameSet;
use crate::combat::Projectile;
use crate::enemy::{Enemy, EnemyKind};
use crate::items::Pickup;
use crate::machines::{Machine, MachineKind, Status};
use crate::player::{Loadout, Player};
use crate::world::{
    BASE_RADIUS, BIOMES, Harvestable, MainCamera, MedBay, NodeKind, PlayerBuilt, WORLD_HALF, Wall, Workbench,
};

/// Visual effect requests from gameplay code.
#[derive(Message, Clone, Copy, Debug)]
pub enum Fx {
    /// Something took a hit. `strength` ~ damage.
    Hit { pos: Vec2, color: Color, strength: f32, target: Entity },
    /// A hit bounced off below the hardness floor.
    Deflect { pos: Vec2 },
    Muzzle { pos: Vec2, dir: Vec2, color: Color },
    /// Thermal lockout venting.
    Steam { pos: Vec2 },
    Explosion { pos: Vec2, radius: f32 },
    /// Chips flying off a destroyed thing.
    Burst { pos: Vec2, color: Color, count: u32 },
}

#[derive(Clone, Copy)]
enum Shape {
    Circle,
    Tri,
    Diamond,
    Hex,
    Hept,
    Square,
    Ring,
}

#[derive(Clone, Copy)]
#[repr(usize)]
enum Pal {
    Shadow,
    Trunk,
    Canopy0,
    Canopy1,
    Canopy2,
    Rock,
    RockHi,
    IronRock,
    IronFleck,
    Crystal,
    CrystalCore,
    Scrap,
    ScrapDark,
    DroneBody,
    DroneCore,
    Rotor,
    CrawlerBody,
    CrawlerPlate,
    CrawlerEye,
    PlayerBody,
    PlayerRing,
    Ridge,
    RidgeHi,
    Plate,
    PlateHi,
    Rivet,
    MachineFrame,
    MachineDark,
    Bench,
    MedCross,
    Patch0,
    Patch1,
    Patch2,
    Patch3,
    Patch4,
    Patch5,
    PadLine,
}

const PALETTE: [Color; 37] = [
    Color::srgba(0.0, 0.0, 0.0, 0.35),  // Shadow
    Color::srgb(0.30, 0.20, 0.10),      // Trunk
    Color::srgb(0.10, 0.30, 0.13),      // Canopy0
    Color::srgb(0.15, 0.40, 0.17),      // Canopy1
    Color::srgb(0.24, 0.52, 0.22),      // Canopy2
    Color::srgb(0.40, 0.40, 0.42),      // Rock
    Color::srgb(0.58, 0.58, 0.60),      // RockHi
    Color::srgb(0.30, 0.24, 0.22),      // IronRock
    Color::srgb(1.10, 0.50, 0.25),      // IronFleck (slight glow)
    Color::srgb(0.45, 0.85, 1.10),      // Crystal
    Color::srgb(1.6, 2.6, 3.2),         // CrystalCore (bloom)
    Color::srgb(0.62, 0.56, 0.32),      // Scrap
    Color::srgb(0.36, 0.30, 0.18),      // ScrapDark
    Color::srgb(0.45, 0.12, 0.12),      // DroneBody
    Color::srgb(3.0, 0.5, 0.4),         // DroneCore (bloom)
    Color::srgba(0.8, 0.8, 0.8, 0.35),  // Rotor
    Color::srgb(0.28, 0.16, 0.36),      // CrawlerBody
    Color::srgb(0.42, 0.28, 0.52),      // CrawlerPlate
    Color::srgb(2.4, 1.0, 3.2),         // CrawlerEye (bloom)
    Color::srgb(0.88, 0.82, 0.70),      // PlayerBody
    Color::srgb(0.30, 0.26, 0.22),      // PlayerRing
    Color::srgb(0.22, 0.19, 0.17),      // Ridge
    Color::srgb(0.33, 0.29, 0.26),      // RidgeHi
    Color::srgb(0.24, 0.28, 0.34),      // Plate
    Color::srgb(0.38, 0.44, 0.52),      // PlateHi
    Color::srgb(0.9, 1.2, 1.6),         // Rivet
    Color::srgb(0.20, 0.21, 0.24),      // MachineFrame
    Color::srgb(0.10, 0.10, 0.12),      // MachineDark
    Color::srgb(0.55, 0.38, 0.18),      // Bench
    Color::srgb(0.6, 2.2, 1.0),         // MedCross (bloom)
    Color::srgba(0.14, 0.20, 0.12, 0.55), // Patch0 grass
    Color::srgba(0.09, 0.12, 0.08, 0.55), // Patch1 dark
    Color::srgba(0.18, 0.15, 0.10, 0.45), // Patch2 dirt
    Color::srgba(0.22, 0.12, 0.09, 0.45), // Patch3 iron-red
    Color::srgba(0.10, 0.16, 0.22, 0.45), // Patch4 crystal-blue
    Color::srgba(0.20, 0.19, 0.11, 0.45), // Patch5 scrap-yellow
    Color::srgba(0.35, 0.40, 0.50, 0.12), // PadLine
];

#[derive(Resource)]
struct Gfx {
    meshes: [Handle<Mesh>; 7],
    mats: Vec<Handle<ColorMaterial>>,
}

impl Gfx {
    fn shape(&self, s: Shape, p: Pal, offset: Vec2, scale: Vec2, z: f32, rot: f32) -> impl Bundle {
        (
            Mesh2d(self.meshes[s as usize].clone()),
            MeshMaterial2d(self.mats[p as usize].clone()),
            Transform {
                translation: offset.extend(z),
                rotation: Quat::from_rotation_z(rot),
                scale: scale.extend(1.0),
            },
        )
    }
}

/// Container for an entity's visuals (pulsed on hit without touching colliders).
#[derive(Component)]
struct VisualRoot;

#[derive(Component)]
struct Pulse(f32);

#[derive(Component)]
struct Spin(f32);

/// Spins/glows according to its machine's status.
#[derive(Component)]
struct MachineAnim {
    owner: Entity,
    base_spin: f32,
}

#[derive(Component)]
struct WeaponPivot;

#[derive(Component)]
struct WeaponBarrel;

#[derive(Component)]
struct WeaponTip;

#[derive(Component)]
struct Breathe {
    phase: f32,
    base: Vec3,
}

impl Breathe {
    fn new(phase: f32) -> Self {
        Self { phase, base: Vec3::ZERO }
    }
}

/// Expanding ring + flash from a detonation (own material so it can fade).
#[derive(Component)]
struct Shockwave {
    life: f32,
    max_life: f32,
    radius: f32,
    alpha: f32,
    material: Handle<ColorMaterial>,
}

/// UI panel that hides itself while all its text children are empty.
#[derive(Component)]
pub struct AutoHide;

#[derive(Component)]
pub struct Particle {
    vel: Vec2,
    life: f32,
    max_life: f32,
    drag: f32,
    grow: f32,
    base_alpha: f32,
}

#[derive(Resource)]
struct FxRng(XorShift);

impl FxRng {
    fn f(&mut self) -> f32 {
        self.0.next_f32()
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f()
    }
    fn dir(&mut self) -> Vec2 {
        Vec2::from_angle(self.range(0.0, std::f32::consts::TAU))
    }
}

#[derive(Resource, Default)]
pub struct Shake(pub f32);

/// Smoothed follow point; shake is applied on top so it never accumulates.
#[derive(Resource, Default)]
struct CamAnchor(Option<Vec2>);

const MAX_PARTICLES: usize = 1800;

pub struct GfxPlugin;

impl Plugin for GfxPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Fx>()
            .insert_resource(FxRng(XorShift::new(0xF00D)))
            .init_resource::<Shake>()
            .init_resource::<CamAnchor>()
            .add_systems(PreStartup, init_gfx)
            .add_systems(Startup, (camera_post, ground))
            .add_systems(
                Update,
                (
                    decorate_nodes,
                    decorate_enemies,
                    decorate_machines,
                    decorate_walls,
                    decorate_base,
                    decorate_player,
                )
                    .in_set(GameSet::Present),
            )
            .add_systems(
                Update,
                (spawn_fx, particles, trails, pulses, spins, machine_anims, weapon, pickups_bob, breathe, shockwaves, auto_hide)
                    .in_set(GameSet::Present),
            )
            .add_systems(PostUpdate, camera_follow.before(TransformSystems::Propagate));
    }
}

fn init_gfx(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<ColorMaterial>>) {
    let m = [
        meshes.add(Circle::new(1.0)),
        meshes.add(RegularPolygon::new(1.0, 3)),
        meshes.add(RegularPolygon::new(1.0, 4)),
        meshes.add(RegularPolygon::new(1.0, 6)),
        meshes.add(RegularPolygon::new(1.0, 7)),
        meshes.add(Rectangle::new(1.0, 1.0)),
        meshes.add(Annulus::new(0.82, 1.0)),
    ];
    let mats = PALETTE.iter().map(|&c| mats.add(c)).collect();
    commands.insert_resource(Gfx { meshes: m, mats });
}

fn camera_post(mut commands: Commands, cam: Single<Entity, With<MainCamera>>) {
    commands.entity(*cam).insert((
        Tonemapping::TonyMcMapface,
        Bloom { intensity: 0.18, ..Bloom::NATURAL },
        DebandDither::Enabled,
    ));
}

/// Cheap deterministic hash so each node looks a little different.
fn hash(p: Vec2) -> f32 {
    let h = (p.x * 12.9898 + p.y * 78.233).sin() * 43_758.547;
    h.fract().abs()
}

fn ground(mut commands: Commands, gfx: Res<Gfx>, mut rng: ResMut<FxRng>) {
    // Biome-tinted soft patches break up the flat ground.
    for _ in 0..1100 {
        let p = Vec2::new(rng.range(-WORLD_HALF, WORLD_HALF), rng.range(-WORLD_HALF, WORLD_HALF));
        if p.length() < BASE_RADIUS * 0.85 {
            continue;
        }
        let mut pal = if rng.f() < 0.5 { Pal::Patch0 } else { Pal::Patch1 };
        for &(kind, center, spread) in BIOMES.iter() {
            if p.distance(center) < spread * 0.9 && rng.f() < 0.65 {
                pal = match kind {
                    NodeKind::Tree => Pal::Patch0,
                    NodeKind::IronVein => Pal::Patch3,
                    NodeKind::CrystalCluster => Pal::Patch4,
                    NodeKind::ScrapSeam => Pal::Patch5,
                    NodeKind::Boulder => Pal::Patch2,
                };
            }
        }
        let r = rng.range(20.0, 95.0);
        let squash = rng.range(0.55, 1.0);
        commands.spawn(gfx.shape(Shape::Circle, pal, p, Vec2::new(r, r * squash), -9.5 + rng.f() * 0.3, rng.range(0.0, 3.0)));
    }
    // Pebbles.
    for _ in 0..900 {
        let p = Vec2::new(rng.range(-WORLD_HALF, WORLD_HALF), rng.range(-WORLD_HALF, WORLD_HALF));
        let r = rng.range(1.5, 4.0);
        commands.spawn(gfx.shape(Shape::Hept, Pal::Patch2, p, Vec2::splat(r), -9.0, rng.range(0.0, 3.0)));
    }
    // Base pad grid lines.
    let half = BASE_RADIUS * 0.8;
    let mut x = -half;
    while x <= half {
        commands.spawn(gfx.shape(Shape::Square, Pal::PadLine, Vec2::new(x, 0.0), Vec2::new(1.5, half * 2.0), -8.9, 0.0));
        commands.spawn(gfx.shape(Shape::Square, Pal::PadLine, Vec2::new(0.0, x), Vec2::new(half * 2.0, 1.5), -8.9, 0.0));
        x += 40.0;
    }
}

/// Spawn the visual root + soft shadow under `e`.
fn root(commands: &mut Commands, gfx: &Gfx, e: Entity, parent_z: f32, shadow: Vec2) -> Entity {
    let vroot = commands.spawn((VisualRoot, Transform::default(), Visibility::default())).id();
    let shadow_e = commands
        .spawn(gfx.shape(Shape::Circle, Pal::Shadow, Vec2::new(4.0, -6.0), shadow, 0.2 - parent_z, 0.0))
        .id();
    commands.entity(e).insert(Visibility::default()).add_children(&[shadow_e, vroot]);
    vroot
}

fn decorate_nodes(mut commands: Commands, gfx: Res<Gfx>, q: Query<(Entity, &Harvestable, &Transform), Added<Harvestable>>) {
    for (e, node, tf) in &q {
        let p = tf.translation.truncate();
        let h = hash(p);
        let rot = h * std::f32::consts::TAU;
        match node.kind {
            NodeKind::Tree => {
                let r = 18.0 + h * 6.0;
                let v = root(&mut commands, &gfx, e, tf.translation.z, Vec2::new(r * 1.2, r * 0.8));
                commands.entity(v).with_children(|c| {
                    c.spawn(gfx.shape(Shape::Circle, Pal::Trunk, Vec2::ZERO, Vec2::splat(6.0), 0.01, 0.0));
                    c.spawn(gfx.shape(Shape::Hept, Pal::Canopy0, Vec2::new(0.0, 4.0), Vec2::splat(r), 0.02, rot));
                    c.spawn(gfx.shape(Shape::Hept, Pal::Canopy1, Vec2::new(-3.0, 7.0), Vec2::splat(r * 0.72), 0.03, rot + 0.5));
                    c.spawn(gfx.shape(Shape::Circle, Pal::Canopy2, Vec2::new(-6.0, 10.0), Vec2::splat(r * 0.35), 0.04, 0.0));
                });
            }
            NodeKind::Boulder => {
                let r = 20.0;
                let v = root(&mut commands, &gfx, e, tf.translation.z, Vec2::new(r * 1.15, r * 0.7));
                commands.entity(v).with_children(|c| {
                    c.spawn(gfx.shape(Shape::Hept, Pal::Rock, Vec2::ZERO, Vec2::new(r, r * 0.85), 0.01, rot));
                    c.spawn(gfx.shape(Shape::Hept, Pal::RockHi, Vec2::new(-5.0, 5.0), Vec2::new(r * 0.5, r * 0.4), 0.02, rot + 1.0));
                });
            }
            NodeKind::IronVein => {
                let r = 22.0;
                let v = root(&mut commands, &gfx, e, tf.translation.z, Vec2::new(r * 1.15, r * 0.7));
                commands.entity(v).with_children(|c| {
                    c.spawn(gfx.shape(Shape::Hex, Pal::IronRock, Vec2::ZERO, Vec2::splat(r), 0.01, rot));
                    c.spawn(gfx.shape(Shape::Hex, Pal::Rock, Vec2::new(-3.0, 4.0), Vec2::splat(r * 0.6), 0.015, rot));
                    for k in 0..4 {
                        let a = rot + k as f32 * 1.7;
                        let d = Vec2::from_angle(a) * r * 0.45;
                        c.spawn(gfx.shape(Shape::Diamond, Pal::IronFleck, d, Vec2::splat(3.5), 0.02, a));
                    }
                });
            }
            NodeKind::CrystalCluster => {
                let r = 16.0;
                let v = root(&mut commands, &gfx, e, tf.translation.z, Vec2::new(r * 1.1, r * 0.6));
                commands.entity(v).insert(Breathe::new(h * 6.0)).with_children(|c| {
                    for k in 0..3 {
                        let a = rot + k as f32 * 2.1;
                        let d = Vec2::from_angle(a) * 6.0;
                        c.spawn(gfx.shape(Shape::Diamond, Pal::Crystal, d, Vec2::new(5.5, r * 0.95), 0.01 + k as f32 * 0.005, a - 1.57));
                    }
                    c.spawn(gfx.shape(Shape::Diamond, Pal::CrystalCore, Vec2::ZERO, Vec2::new(3.0, 7.0), 0.03, 0.0));
                });
            }
            NodeKind::ScrapSeam => {
                let r = 18.0;
                let v = root(&mut commands, &gfx, e, tf.translation.z, Vec2::new(r * 1.2, r * 0.7));
                commands.entity(v).with_children(|c| {
                    c.spawn(gfx.shape(Shape::Square, Pal::ScrapDark, Vec2::ZERO, Vec2::splat(r * 1.7), 0.01, rot));
                    c.spawn(gfx.shape(Shape::Square, Pal::Scrap, Vec2::new(-2.0, 3.0), Vec2::new(r * 1.2, r * 0.8), 0.02, rot + 0.4));
                    c.spawn(gfx.shape(Shape::Tri, Pal::Scrap, Vec2::new(8.0, -6.0), Vec2::splat(5.0), 0.03, rot));
                    c.spawn(gfx.shape(Shape::Square, Pal::IronFleck, Vec2::new(-7.0, -5.0), Vec2::new(5.0, 2.0), 0.03, rot));
                });
            }
        }
    }
}

fn decorate_enemies(mut commands: Commands, gfx: Res<Gfx>, q: Query<(Entity, &Enemy, &Transform), Added<Enemy>>) {
    for (e, enemy, tf) in &q {
        let r = enemy.radius;
        let v = root(&mut commands, &gfx, e, tf.translation.z, Vec2::new(r * 1.1, r * 0.7));
        match enemy.kind {
            EnemyKind::Drone => {
                commands.entity(v).insert(Spin(5.0)).with_children(|c| {
                    for k in 0..3 {
                        let d = Vec2::from_angle(k as f32 * 2.094) * r * 0.95;
                        c.spawn(gfx.shape(Shape::Circle, Pal::Rotor, d, Vec2::splat(r * 0.55), 0.01, 0.0));
                    }
                    c.spawn(gfx.shape(Shape::Circle, Pal::DroneBody, Vec2::ZERO, Vec2::splat(r * 0.8), 0.02, 0.0));
                    c.spawn(gfx.shape(Shape::Circle, Pal::DroneCore, Vec2::ZERO, Vec2::splat(r * 0.32), 0.03, 0.0));
                });
            }
            EnemyKind::Crawler => {
                commands.entity(v).with_children(|c| {
                    c.spawn(gfx.shape(Shape::Hex, Pal::CrawlerBody, Vec2::ZERO, Vec2::splat(r), 0.01, 0.0));
                    c.spawn(gfx.shape(Shape::Ring, Pal::CrawlerPlate, Vec2::ZERO, Vec2::splat(r * 0.85), 0.02, 0.0));
                    c.spawn(gfx.shape(Shape::Hex, Pal::CrawlerPlate, Vec2::ZERO, Vec2::splat(r * 0.5), 0.02, 0.52));
                    c.spawn(gfx.shape(Shape::Circle, Pal::CrawlerEye, Vec2::new(0.0, r * 0.15), Vec2::splat(r * 0.2), 0.03, 0.0));
                });
            }
        }
    }
}

fn machine_accent(kind: MachineKind) -> Color {
    match kind {
        MachineKind::Drill => Color::srgb(1.2, 1.0, 0.4),
        MachineKind::Refinery => Color::srgb(2.5, 0.9, 0.2),
        MachineKind::Depot => Color::srgb(0.6, 0.5, 0.35),
        MachineKind::Bench => Color::srgb(0.4, 1.6, 1.8),
        MachineKind::Assembler => Color::srgb(0.8, 0.9, 2.2),
        MachineKind::Replicator => Color::srgb(0.5, 2.2, 1.9),
    }
}

fn decorate_machines(mut commands: Commands, gfx: Res<Gfx>, q: Query<(Entity, &Machine, &Transform), Added<Machine>>) {
    for (e, m, tf) in &q {
        let s = MachineKind::SIZE;
        let v = root(&mut commands, &gfx, e, tf.translation.z, Vec2::new(s.x * 0.75, s.y * 0.5));
        let accent = machine_accent(m.kind);
        commands.entity(v).with_children(|c| {
            c.spawn(gfx.shape(Shape::Square, Pal::MachineFrame, Vec2::ZERO, s, 0.01, 0.0));
            c.spawn(gfx.shape(Shape::Square, Pal::MachineDark, Vec2::ZERO, s * 0.78, 0.02, 0.0));
            for corner in [Vec2::new(1.0, 1.0), Vec2::new(-1.0, 1.0), Vec2::new(1.0, -1.0), Vec2::new(-1.0, -1.0)] {
                c.spawn(gfx.shape(Shape::Circle, Pal::Rivet, corner * s * 0.42, Vec2::splat(1.6), 0.03, 0.0));
            }
            // Status lamp + kind-specific animated part, both tinted by the accent.
            let (shape, size, spin) = match m.kind {
                MachineKind::Drill => (Shape::Tri, 11.0, 6.0),
                MachineKind::Refinery => (Shape::Circle, 8.0, 0.0),
                MachineKind::Depot => (Shape::Square, 14.0, 0.0),
                MachineKind::Bench => (Shape::Diamond, 9.0, 0.0),
                MachineKind::Assembler => (Shape::Hept, 10.0, 2.0),
                MachineKind::Replicator => (Shape::Diamond, 10.0, 1.5),
            };
            c.spawn((
                Sprite::from_color(accent, Vec2::splat(4.0)),
                Transform::from_xyz(s.x * 0.3, -s.y * 0.3, 0.05),
                MachineAnim { owner: e, base_spin: 0.0 },
            ));
            let mut part = c.spawn(gfx.shape(shape, Pal::PlateHi, Vec2::ZERO, Vec2::splat(size), 0.04, 0.0));
            part.insert(MachineAnim { owner: e, base_spin: spin });
        });
    }
}

fn decorate_walls(mut commands: Commands, gfx: Res<Gfx>, q: Query<(Entity, &Wall, &Transform), Added<Wall>>) {
    for (e, wall, tf) in &q {
        let size = wall.half * 2.0;
        let v = root(&mut commands, &gfx, e, tf.translation.z, Vec2::ZERO);
        commands.entity(v).with_children(|c| {
            c.spawn(gfx.shape(Shape::Square, Pal::Shadow, Vec2::new(5.0, -7.0), size, -0.01, 0.0));
            c.spawn(gfx.shape(Shape::Square, Pal::Ridge, Vec2::ZERO, size, 0.01, 0.0));
            c.spawn(gfx.shape(Shape::Square, Pal::RidgeHi, Vec2::new(-2.0, 2.0), size - Vec2::splat(8.0).min(size * 0.5), 0.02, 0.0));
        });
    }
}

#[allow(clippy::type_complexity)]
fn decorate_base(
    mut commands: Commands,
    gfx: Res<Gfx>,
    walls: Query<(Entity, &Transform), (Added<PlayerBuilt>, Without<Machine>)>,
    benches: Query<(Entity, &Transform), Added<Workbench>>,
    bays: Query<Entity, Added<MedBay>>,
) {
    for (e, tf) in &walls {
        let v = root(&mut commands, &gfx, e, tf.translation.z, Vec2::new(18.0, 42.0));
        commands.entity(v).with_children(|c| {
            c.spawn(gfx.shape(Shape::Square, Pal::Plate, Vec2::ZERO, Vec2::new(30.0, 80.0), 0.01, 0.0));
            c.spawn(gfx.shape(Shape::Square, Pal::PlateHi, Vec2::ZERO, Vec2::new(18.0, 68.0), 0.02, 0.0));
            for y in [-30.0, 0.0, 30.0] {
                c.spawn(gfx.shape(Shape::Circle, Pal::Rivet, Vec2::new(0.0, y), Vec2::splat(2.0), 0.03, 0.0));
            }
        });
    }
    for (e, tf) in &benches {
        let v = root(&mut commands, &gfx, e, tf.translation.z, Vec2::new(32.0, 16.0));
        commands.entity(v).with_children(|c| {
            c.spawn(gfx.shape(Shape::Square, Pal::Trunk, Vec2::ZERO, Vec2::new(56.0, 36.0), 0.01, 0.0));
            c.spawn(gfx.shape(Shape::Square, Pal::Bench, Vec2::new(0.0, 2.0), Vec2::new(50.0, 28.0), 0.02, 0.0));
            c.spawn(gfx.shape(Shape::Square, Pal::PlateHi, Vec2::new(-12.0, 4.0), Vec2::new(14.0, 4.0), 0.03, 0.3));
            c.spawn(gfx.shape(Shape::Circle, Pal::Rivet, Vec2::new(12.0, 0.0), Vec2::splat(3.0), 0.03, 0.0));
        });
    }
    for e in &bays {
        commands.entity(e).with_children(|c| {
            c.spawn((gfx.shape(Shape::Square, Pal::MedCross, Vec2::ZERO, Vec2::new(36.0, 10.0), 0.01, 0.0), Breathe::new(0.0)));
            c.spawn((gfx.shape(Shape::Square, Pal::MedCross, Vec2::ZERO, Vec2::new(10.0, 36.0), 0.01, 0.0), Breathe::new(0.0)));
        });
    }
}

fn decorate_player(mut commands: Commands, gfx: Res<Gfx>, q: Query<(Entity, &Transform), Added<Player>>) {
    for (e, tf) in &q {
        let v = root(&mut commands, &gfx, e, tf.translation.z, Vec2::new(16.0, 10.0));
        commands.entity(v).with_children(|c| {
            c.spawn(gfx.shape(Shape::Circle, Pal::PlayerRing, Vec2::ZERO, Vec2::splat(14.0), 0.01, 0.0));
            c.spawn(gfx.shape(Shape::Circle, Pal::PlayerBody, Vec2::ZERO, Vec2::splat(11.5), 0.02, 0.0));
            c.spawn((WeaponPivot, Transform::from_xyz(0.0, 0.0, 0.05), Visibility::default())).with_children(|w| {
                w.spawn((WeaponBarrel, Sprite::from_color(Color::srgb(0.4, 0.45, 0.55), Vec2::new(18.0, 7.0)), Transform::from_xyz(16.0, 0.0, 0.0)));
                w.spawn((WeaponTip, Sprite::from_color(Color::srgb(1.0, 1.0, 1.0), Vec2::new(4.0, 7.0)), Transform::from_xyz(26.0, 0.0, 0.01)));
            });
        });
    }
}

fn weapon(
    loadout: Res<Loadout>,
    player: Single<&Player>,
    mut pivot: Single<&mut Transform, With<WeaponPivot>>,
    mut barrel: Single<(&mut Sprite, &mut Visibility), (With<WeaponBarrel>, Without<WeaponTip>)>,
    mut tip: Single<(&mut Sprite, &mut Visibility), (With<WeaponTip>, Without<WeaponBarrel>)>,
) {
    pivot.rotation = Quat::from_rotation_z(player.aim.to_angle());
    let Some(c) = loadout.active() else {
        *barrel.1 = Visibility::Hidden;
        *tip.1 = Visibility::Hidden;
        return;
    };
    *barrel.1 = Visibility::Inherited;
    *tip.1 = Visibility::Inherited;
    barrel.0.color = match c.spec.archetype {
        FrameArchetype::Regulated => Color::srgb(0.40, 0.46, 0.56),
        FrameArchetype::Unthrottled => Color::srgb(0.62, 0.30, 0.20),
    };
    barrel.0.custom_size = Some(Vec2::new(12.0 + c.spec.width as f32 * 3.0, 5.0 + c.spec.height as f32 * 0.8));
    // Tip glows hotter with pressure (bloom picks up values > 1).
    let cap = if c.spec.pressure_cap.is_finite() { c.spec.pressure_cap } else { c.hp.max(1.0) };
    let heat = (c.pressure / cap).clamp(0.0, 1.0);
    tip.0.color = if c.lockout > 0.0 {
        Color::srgb(0.8, 1.2, 1.6)
    } else {
        Color::srgb(0.6 + heat * 3.4, 0.6 + heat * 0.8, 0.6 - heat * 0.4)
    };
}

fn spawn_particle(
    commands: &mut Commands,
    pos: Vec2,
    vel: Vec2,
    color: Color,
    size: f32,
    life: f32,
    drag: f32,
    grow: f32,
) {
    let base_alpha = color.alpha();
    commands.spawn((
        Particle { vel, life, max_life: life, drag, grow, base_alpha },
        Sprite::from_color(color, Vec2::splat(size)),
        Transform::from_translation(pos.extend(7.0)).with_rotation(Quat::from_rotation_z(vel.to_angle())),
    ));
}

fn hdr(c: Color, k: f32) -> Color {
    let l = c.to_linear();
    Color::linear_rgb(l.red * k, l.green * k, l.blue * k)
}

#[allow(clippy::too_many_arguments)]
fn spawn_fx(
    mut commands: Commands,
    gfx: Res<Gfx>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    mut events: MessageReader<Fx>,
    mut rng: ResMut<FxRng>,
    mut shake: ResMut<Shake>,
    existing: Query<(), With<Particle>>,
) {
    let mut budget = MAX_PARTICLES.saturating_sub(existing.iter().count());
    for ev in events.read() {
        let mut emit = |commands: &mut Commands, rng: &mut FxRng, n: u32, f: &dyn Fn(&mut FxRng) -> (Vec2, Vec2, Color, f32, f32, f32, f32)| {
            for _ in 0..n {
                if budget == 0 {
                    return;
                }
                budget -= 1;
                let (pos, vel, color, size, life, drag, grow) = f(rng);
                spawn_particle(commands, pos, vel, color, size, life, drag, grow);
            }
        };
        match *ev {
            Fx::Hit { pos, color, strength, target } => {
                commands.entity(target).try_insert(Pulse(0.12));
                let n = (4.0 + strength.sqrt() * 1.5).min(18.0) as u32;
                let c = hdr(color, 3.0);
                emit(&mut commands, &mut rng, n, &|r| (pos, r.dir() * r.range(80.0, 260.0), c, r.range(2.0, 4.0), r.range(0.15, 0.35), 6.0, 0.0));
                shake.0 = (shake.0 + strength * 0.002).min(0.5);
            }
            Fx::Deflect { pos } => {
                emit(&mut commands, &mut rng, 5, &|r| {
                    (pos, r.dir() * r.range(60.0, 140.0), Color::srgb(0.75, 0.75, 0.8), 2.0, 0.18, 8.0, 0.0)
                });
            }
            Fx::Muzzle { pos, dir, color } => {
                let c = hdr(color, 4.0);
                emit(&mut commands, &mut rng, 6, &|r| {
                    let d = Vec2::from_angle(r.range(-0.5, 0.5)).rotate(dir);
                    (pos, d * r.range(120.0, 300.0), c, r.range(2.5, 4.5), r.range(0.05, 0.12), 10.0, 0.0)
                });
            }
            Fx::Steam { pos } => {
                emit(&mut commands, &mut rng, 14, &|r| {
                    let v = r.dir() * r.range(20.0, 70.0) + Vec2::Y * 40.0;
                    (pos + r.dir() * 6.0, v, Color::srgba(0.85, 0.9, 1.0, 0.45), r.range(6.0, 10.0), r.range(0.6, 1.1), 2.0, 18.0)
                });
            }
            Fx::Explosion { pos, radius } => {
                shake.0 = (shake.0 + 0.6).min(1.0);
                for (shape, color, life, alpha, scale) in [
                    (Shape::Circle, Color::srgba(4.0, 2.0, 0.6, 0.8), 0.25, 0.8, 0.7),
                    (Shape::Ring, Color::srgba(3.0, 1.4, 0.4, 0.9), 0.45, 0.9, 1.0),
                ] {
                    let material = mats.add(color);
                    commands.spawn((
                        Shockwave { life, max_life: life, radius: radius * scale, alpha, material: material.clone() },
                        Mesh2d(gfx.meshes[shape as usize].clone()),
                        MeshMaterial2d(material),
                        Transform::from_translation(pos.extend(15.0)).with_scale(Vec3::splat(radius * 0.25)),
                    ));
                }
                emit(&mut commands, &mut rng, 40, &|r| {
                    let c = if r.f() < 0.5 { Color::srgb(4.0, 1.6, 0.3) } else { Color::srgb(3.0, 0.6, 0.1) };
                    (pos, r.dir() * r.range(100.0, radius * 4.0), c, r.range(3.0, 6.0), r.range(0.3, 0.7), 4.0, 0.0)
                });
                emit(&mut commands, &mut rng, 22, &|r| {
                    (pos + r.dir() * r.range(0.0, radius * 0.4), r.dir() * r.range(20.0, 90.0), Color::srgba(0.2, 0.18, 0.16, 0.6), r.range(14.0, 24.0), r.range(0.8, 1.6), 1.5, 30.0)
                });
            }
            Fx::Burst { pos, color, count } => {
                emit(&mut commands, &mut rng, count, &|r| {
                    (pos, r.dir() * r.range(60.0, 220.0), color, r.range(3.0, 6.0), r.range(0.4, 0.8), 4.0, -3.0)
                });
            }
        }
    }
}

fn particles(mut commands: Commands, time: Res<Time>, mut q: Query<(Entity, &mut Particle, &mut Transform, &mut Sprite)>) {
    let dt = time.delta_secs();
    for (e, mut p, mut tf, mut sprite) in &mut q {
        p.life -= dt;
        if p.life <= 0.0 {
            commands.entity(e).despawn();
            continue;
        }
        let v = p.vel;
        tf.translation += (v * dt).extend(0.0);
        p.vel = v * (-p.drag * dt).exp();
        if let Some(size) = sprite.custom_size.as_mut() {
            *size = (*size + Vec2::splat(p.grow * dt)).max(Vec2::splat(0.5));
        }
        let t = p.life / p.max_life;
        sprite.color.set_alpha(p.base_alpha * t);
    }
}

fn trails(mut commands: Commands, q: Query<(&Projectile, &Transform, &Sprite)>, existing: Query<(), With<Particle>>) {
    if existing.iter().count() > MAX_PARTICLES {
        return;
    }
    for (p, tf, sprite) in &q {
        let size = match p.kind {
            aether_core::grid::EmitterKind::Torch => 7.0,
            aether_core::grid::EmitterKind::Disc => 5.0,
            _ => 3.0,
        };
        let mut c = sprite.color;
        c.set_alpha(0.5);
        spawn_particle(&mut commands, tf.translation.truncate(), Vec2::ZERO, c, size, 0.16, 0.0, -10.0);
    }
}

fn pulses(
    mut commands: Commands,
    time: Res<Time>,
    mut q: Query<(Entity, &mut Pulse, &Children)>,
    mut roots: Query<&mut Transform, With<VisualRoot>>,
) {
    for (e, mut p, children) in &mut q {
        p.0 -= time.delta_secs();
        let s = 1.0 + 0.18 * (p.0 / 0.12).max(0.0);
        for c in children.iter() {
            if let Ok(mut tf) = roots.get_mut(c) {
                tf.scale = Vec3::splat(s);
            }
        }
        if p.0 <= 0.0 {
            commands.entity(e).remove::<Pulse>();
        }
    }
}

fn spins(time: Res<Time>, mut q: Query<(&Spin, &mut Transform)>) {
    for (s, mut tf) in &mut q {
        tf.rotate_z(s.0 * time.delta_secs());
    }
}

fn machine_anims(
    time: Res<Time>,
    machines: Query<&Machine>,
    mut parts: Query<(&MachineAnim, &mut Transform, Option<&mut Sprite>)>,
) {
    let t = time.elapsed_secs();
    for (anim, mut tf, sprite) in &mut parts {
        let Ok(m) = machines.get(anim.owner) else { continue };
        let working = m.status == Status::Working;
        if anim.base_spin != 0.0 {
            let speed = if working { anim.base_spin } else { anim.base_spin * 0.05 };
            tf.rotate_z(speed * time.delta_secs());
        }
        if let Some(mut s) = sprite {
            let accent = machine_accent(m.kind);
            s.color = match m.status {
                Status::Working => hdr(accent, 1.0 + 0.6 * (t * 6.0).sin().abs()),
                Status::NoFuel | Status::Lockout | Status::Deflected => {
                    if (t * 4.0).sin() > 0.0 { Color::srgb(3.0, 0.3, 0.2) } else { Color::srgb(0.3, 0.05, 0.05) }
                }
                _ => Color::srgb(0.35, 0.35, 0.3),
            };
        }
    }
}

fn pickups_bob(time: Res<Time>, mut q: Query<(&Pickup, &mut Transform)>) {
    let t = time.elapsed_secs();
    for (_, mut tf) in &mut q {
        tf.rotate_z(1.5 * time.delta_secs());
        let s = 1.0 + 0.15 * (t * 4.0 + tf.translation.x * 0.05).sin();
        tf.scale = Vec3::splat(s);
    }
}

fn breathe(time: Res<Time>, mut q: Query<(&mut Breathe, &mut Transform)>) {
    let t = time.elapsed_secs();
    for (mut b, mut tf) in &mut q {
        if b.base == Vec3::ZERO {
            b.base = tf.scale;
        }
        tf.scale = b.base * (1.0 + 0.06 * (t * 2.0 + b.phase).sin());
    }
}

fn shockwaves(
    mut commands: Commands,
    time: Res<Time>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    mut q: Query<(Entity, &mut Shockwave, &mut Transform)>,
) {
    for (e, mut s, mut tf) in &mut q {
        s.life -= time.delta_secs();
        if s.life <= 0.0 {
            mats.remove(&s.material);
            commands.entity(e).despawn();
            continue;
        }
        let t = 1.0 - s.life / s.max_life; // 0 -> 1
        let ease = 1.0 - (1.0 - t).powi(3);
        tf.scale = Vec3::splat(s.radius * (0.25 + 0.75 * ease)).with_z(1.0);
        if let Some(mut m) = mats.get_mut(&s.material) {
            m.color.set_alpha(s.alpha * (1.0 - t));
        }
    }
}

fn auto_hide(mut panels: Query<(&mut Node, &Children), With<AutoHide>>, texts: Query<&Text>) {
    for (mut node, children) in &mut panels {
        let empty = children.iter().all(|c| texts.get(c).is_ok_and(|t| t.0.is_empty()));
        let want = if empty { Display::None } else { Display::Flex };
        if node.display != want {
            node.display = want;
        }
    }
}

fn camera_follow(
    time: Res<Time>,
    mut shake: ResMut<Shake>,
    mut anchor: ResMut<CamAnchor>,
    mut rng: ResMut<FxRng>,
    player: Single<&Transform, (With<Player>, Without<MainCamera>)>,
    mut cam: Single<&mut Transform, With<MainCamera>>,
) {
    // Follow a smoothed anchor, then add trauma-style shake on top.
    let dt = time.delta_secs();
    let target = player.translation.truncate();
    let k = 1.0 - (-8.0 * dt).exp();
    let a = anchor.0.unwrap_or(target).lerp(target, k);
    anchor.0 = Some(a);
    let amp = shake.0 * shake.0 * 14.0;
    let offset = Vec2::new(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0)) * amp;
    shake.0 = (shake.0 - 1.6 * dt).max(0.0);
    cam.translation = (a + offset).extend(cam.translation.z);
}
