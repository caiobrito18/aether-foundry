//! Procedural visuals and feedback. Gameplay spawns logic entities only; this
//! module decorates them (`Added<T>`) with layered vector art and turns [`Fx`]
//! messages into particles, beams, shockwaves, floaters and camera shake.

use aether_foundry::core::economy::NodeKind;
use aether_foundry::core::force::{Channel, ForceVector};
use aether_foundry::core::frame::{FrameKind, FrameState};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;

use crate::combat::{AutomatedExtractor, Projectile};
use crate::view::{Occluder, Pulse, ViewBasis, VisualRoot};
use crate::world::golem::{GOLEM_RADIUS_M, Golem, GolemState};
use crate::world::pickups::ModulePickup;
use crate::world::player::{PLAYER_RADIUS_M, Player};
use crate::world::{
    BEACON_HEAL_RADIUS_M, Boulder, BoundaryWall, CLEARING_HALF_M, CampBeacon, MainCamera,
    ResourceNode, node_radius_m,
};
use crate::{GameSet, m};

/// Visual effect requests from gameplay.
#[derive(Message, Clone, Copy, Debug)]
pub enum Fx {
    Muzzle {
        pos: Vec2,
        dir: Vec2,
        color: Color,
    },
    Beam {
        from: Vec2,
        to: Vec2,
        color: Color,
        power: f32,
    },
    Hit {
        pos: Vec2,
        target: Entity,
        color: Color,
        power: f32,
    },
    Deflect {
        pos: Vec2,
        dir: Vec2,
    },
    Punch {
        pos: Vec2,
        dir: Vec2,
    },
    Steam {
        pos: Vec2,
    },
    Explosion {
        pos: Vec2,
        radius: f32,
    },
    Burst {
        pos: Vec2,
        color: Color,
    },
    Slam {
        pos: Vec2,
    },
    PlayerHurt {
        amount: f32,
    },
}

pub fn force_color(f: &ForceVector) -> Color {
    match f.dominant() {
        Channel::Thermal => Color::srgb(1.0, 0.5, 0.18),
        Channel::Kinetic => Color::srgb(1.0, 0.95, 0.6),
        Channel::Severing => Color::srgb(0.6, 0.95, 1.0),
        Channel::Concussive => Color::srgb(0.75, 0.5, 1.0),
    }
}

fn hdr(c: Color, k: f32) -> Color {
    let l = c.to_linear();
    Color::linear_rgba(l.red * k, l.green * k, l.blue * k, l.alpha)
}

/// Rising, fading world-space text.
#[derive(Component)]
pub struct Floater {
    life: f32,
    /// Spawn point on the ground; the text rises along screen-up from here.
    base: Option<Vec2>,
}

impl Floater {
    pub fn bundle(pos: Vec2, text: String, color: Color) -> impl Bundle {
        (
            Floater {
                life: 1.2,
                base: None,
            },
            Text2d::new(text),
            TextFont {
                font_size: FontSize::Px(14.0),
                ..default()
            },
            TextColor(color),
            bevy::sprite::Text2dShadow::default(),
            Transform::from_translation(pos.extend(40.0)),
        )
    }
}

/// Tag carried by launcher projectiles so they get a glowing look.
#[derive(Component)]
pub struct ProjectileLook(pub Color);

#[derive(Resource, Default)]
pub struct Shake(pub f32);

#[derive(Resource, Default)]
struct CamAnchor(Option<Vec2>);

#[derive(Resource)]
struct FxRng(u64);

impl FxRng {
    fn f(&mut self) -> f32 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32) / (1u64 << 24) as f32
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f()
    }
    fn dir(&mut self) -> Vec2 {
        Vec2::from_angle(self.range(0.0, std::f32::consts::TAU))
    }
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

#[derive(Resource)]
struct Art {
    meshes: [Handle<Mesh>; 7],
}

#[derive(Component)]
struct Particle {
    vel: Vec2,
    life: f32,
    max_life: f32,
    drag: f32,
    grow: f32,
    alpha: f32,
}

#[derive(Component)]
struct Fade {
    life: f32,
    max_life: f32,
    alpha: f32,
}

#[derive(Component)]
struct Shockwave {
    life: f32,
    max_life: f32,
    radius: f32,
    alpha: f32,
    material: Handle<ColorMaterial>,
}

#[derive(Component)]
struct Barrel;

#[derive(Component)]
struct BarrelTip;

#[derive(Component)]
struct Pivot;

#[derive(Component)]
struct GolemEye(Entity);

#[derive(Component)]
struct ExtractorLamp(Entity);

#[derive(Component)]
struct Spin(f32);

const MAX_PARTICLES: usize = 1500;

/// Camera translation follow; the view module applies rotation/squash after it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CameraFollow;

pub struct FxPlugin;

impl Plugin for FxPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Fx>()
            .insert_resource(FxRng(0x9E37_79B9_7F4A_7C15))
            .init_resource::<Shake>()
            .init_resource::<CamAnchor>()
            .add_systems(PreStartup, init_art)
            .add_systems(Startup, (camera_post, ground))
            .add_systems(
                Update,
                (
                    (
                        decorate_nodes,
                        decorate_static,
                        decorate_golems,
                        decorate_player,
                        decorate_extractors,
                        decorate_pickups,
                        decorate_projectiles,
                    ),
                    (
                        spawn_fx,
                        particles,
                        fades,
                        shockwaves,
                        spins,
                        floaters,
                        barrel,
                        golem_eyes,
                        extractor_lamps,
                    ),
                )
                    .chain()
                    .in_set(GameSet::Present),
            )
            .add_systems(
                PostUpdate,
                camera_follow
                    .in_set(CameraFollow)
                    .before(TransformSystems::Propagate),
            );
    }
}

fn init_art(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    commands.insert_resource(Art {
        meshes: [
            meshes.add(Circle::new(1.0)),
            meshes.add(RegularPolygon::new(1.0, 3)),
            meshes.add(RegularPolygon::new(1.0, 4)),
            meshes.add(RegularPolygon::new(1.0, 6)),
            meshes.add(RegularPolygon::new(1.0, 7)),
            meshes.add(Rectangle::new(1.0, 1.0)),
            meshes.add(Annulus::new(0.82, 1.0)),
        ],
    });
}

/// One mesh shape with its own color material.
fn shape(
    art: &Art,
    mats: &mut Assets<ColorMaterial>,
    s: Shape,
    color: Color,
    offset: Vec2,
    scale: Vec2,
    z: f32,
    rot: f32,
) -> impl Bundle {
    (
        Mesh2d(art.meshes[s as usize].clone()),
        MeshMaterial2d(mats.add(color)),
        Transform {
            translation: offset.extend(z),
            rotation: Quat::from_rotation_z(rot),
            scale: scale.extend(1.0),
        },
    )
}

fn camera_post(mut commands: Commands, cam: Single<Entity, With<MainCamera>>) {
    commands.entity(*cam).insert((
        Tonemapping::TonyMcMapface,
        Bloom {
            intensity: 0.16,
            ..Bloom::NATURAL
        },
        DebandDither::Enabled,
    ));
}

fn hash(p: Vec2) -> f32 {
    ((p.x * 12.9898 + p.y * 78.233).sin() * 43_758.547)
        .fract()
        .abs()
}

fn ground(
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    mut rng: ResMut<FxRng>,
) {
    let half = m(CLEARING_HALF_M);
    commands.spawn((
        Sprite::from_color(Color::srgb(0.085, 0.10, 0.08), Vec2::splat(half * 2.0)),
        Transform::from_xyz(0.0, 0.0, -10.0),
    ));
    let tints = [
        Color::srgba(0.14, 0.20, 0.12, 0.5),
        Color::srgba(0.09, 0.12, 0.08, 0.5),
        Color::srgba(0.18, 0.15, 0.10, 0.4),
    ];
    let tint_mats: Vec<_> = tints.iter().map(|&c| mats.add(c)).collect();
    for _ in 0..900 {
        let p = Vec2::new(rng.range(-half, half), rng.range(-half, half));
        let r = m(rng.range(2.5, 12.0));
        let k = (rng.f() * 3.0) as usize % 3;
        commands.spawn((
            Mesh2d(art.meshes[Shape::Circle as usize].clone()),
            MeshMaterial2d(tint_mats[k].clone()),
            Transform::from_translation(p.extend(-9.5 + rng.f() * 0.2))
                .with_scale(Vec3::new(r, r * rng.range(0.5, 1.0), 1.0))
                .with_rotation(Quat::from_rotation_z(rng.range(0.0, 3.0))),
        ));
    }
    // Camp pad.
    commands.spawn(shape(
        &art,
        &mut mats,
        Shape::Circle,
        Color::srgba(0.25, 0.28, 0.32, 0.35),
        Vec2::ZERO,
        Vec2::splat(m(BEACON_HEAL_RADIUS_M)),
        -9.0,
        0.0,
    ));
    commands.spawn(shape(
        &art,
        &mut mats,
        Shape::Ring,
        Color::srgba(0.4, 0.8, 1.0, 0.25),
        Vec2::ZERO,
        Vec2::splat(m(BEACON_HEAL_RADIUS_M)),
        -8.9,
        0.0,
    ));
}

/// Upright visual root + flat ground shadow under `e`.
///
/// Children of the root are authored in billboard space: x right, y up (px),
/// the entity's foot at the origin. z offsets stay tiny (0.001 steps) so that
/// depth sorting between different entities wins over intra-entity layering.
fn root(
    commands: &mut Commands,
    art: &Art,
    mats: &mut Assets<ColorMaterial>,
    e: Entity,
    parent_z: f32,
    shadow: Vec2,
) -> Entity {
    let v = commands
        .spawn((VisualRoot, Transform::default(), Visibility::default()))
        .id();
    let s = commands
        .spawn(shape(
            art,
            mats,
            Shape::Circle,
            Color::srgba(0.0, 0.0, 0.0, 0.38),
            Vec2::ZERO,
            shadow,
            0.2 - parent_z,
            0.0,
        ))
        .id();
    commands
        .entity(e)
        .insert(Visibility::default())
        .add_children(&[s, v]);
    v
}

fn decorate_nodes(
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    q: Query<(Entity, &ResourceNode, &Transform), Added<ResourceNode>>,
) {
    for (e, node, tf) in &q {
        let p = tf.translation.truncate();
        let h = hash(p);
        let rot = h * std::f32::consts::TAU;
        let r = m(node_radius_m(node.kind));
        match node.kind {
            NodeKind::LooseBranch => {
                let v = root(
                    &mut commands,
                    &art,
                    &mut mats,
                    e,
                    tf.translation.z,
                    Vec2::new(r * 0.9, r * 0.5),
                );
                let mats = &mut *mats;
                commands.entity(v).with_children(|c| {
                    c.spawn(shape(
                        &art,
                        mats,
                        Shape::Square,
                        Color::srgb(0.42, 0.28, 0.15),
                        Vec2::new(0.0, m(0.12)),
                        Vec2::new(m(1.3), m(0.17)),
                        0.001,
                        h * 0.4 - 0.2,
                    ));
                    c.spawn(shape(
                        &art,
                        mats,
                        Shape::Square,
                        Color::srgb(0.56, 0.39, 0.21),
                        Vec2::new(m(0.3), m(0.26)),
                        Vec2::new(m(0.55), m(0.11)),
                        0.002,
                        0.6,
                    ));
                });
            }
            NodeKind::TimberTree => {
                let v = root(
                    &mut commands,
                    &art,
                    &mut mats,
                    e,
                    tf.translation.z,
                    Vec2::new(r * 1.25, r * 1.05),
                );
                let mats = &mut *mats;
                commands.entity(v).with_children(|c| {
                    c.spawn(shape(
                        &art,
                        mats,
                        Shape::Square,
                        Color::srgb(0.24, 0.16, 0.08),
                        Vec2::new(0.0, m(1.1)),
                        Vec2::new(m(0.55), m(2.2)),
                        0.001,
                        0.0,
                    ));
                    c.spawn(shape(
                        &art,
                        mats,
                        Shape::Square,
                        Color::srgb(0.36, 0.24, 0.12),
                        Vec2::new(-m(0.1), m(1.1)),
                        Vec2::new(m(0.16), m(2.1)),
                        0.0015,
                        0.0,
                    ));
                    let canopy = [
                        ((0.0, 2.9), 1.6, Color::srgb(0.09, 0.27, 0.12), 0.002),
                        ((0.5, 3.0), 0.85, Color::srgb(0.11, 0.33, 0.15), 0.0025),
                        ((-0.3, 3.3), 1.15, Color::srgb(0.14, 0.41, 0.17), 0.003),
                        ((-0.55, 3.65), 0.5, Color::srgb(0.27, 0.57, 0.26), 0.0035),
                    ];
                    for ((x, y), size, color, z) in canopy {
                        c.spawn((
                            shape(
                                &art,
                                mats,
                                Shape::Hept,
                                color,
                                Vec2::new(m(x), m(y)),
                                Vec2::splat(m(size)),
                                z,
                                rot + x,
                            ),
                            Occluder {
                                owner: e,
                                alpha: 1.0,
                            },
                        ));
                    }
                });
            }
            NodeKind::IronVein => {
                let v = root(
                    &mut commands,
                    &art,
                    &mut mats,
                    e,
                    tf.translation.z,
                    Vec2::new(r * 1.2, r * 0.95),
                );
                let mats = &mut *mats;
                commands.entity(v).with_children(|c| {
                    c.spawn(shape(
                        &art,
                        mats,
                        Shape::Hex,
                        Color::srgb(0.20, 0.17, 0.16),
                        Vec2::new(0.0, m(0.75)),
                        Vec2::new(r, r * 0.72),
                        0.001,
                        0.0,
                    ));
                    c.spawn(shape(
                        &art,
                        mats,
                        Shape::Hex,
                        Color::srgb(0.33, 0.30, 0.29),
                        Vec2::new(0.0, m(0.98)),
                        Vec2::new(r * 0.8, r * 0.52),
                        0.0015,
                        0.0,
                    ));
                    c.spawn(shape(
                        &art,
                        mats,
                        Shape::Hex,
                        Color::srgb(0.47, 0.44, 0.43),
                        Vec2::new(-m(0.25), m(1.25)),
                        Vec2::new(r * 0.42, r * 0.28),
                        0.002,
                        0.0,
                    ));
                    for k in 0..6 {
                        let hk = hash(p + Vec2::splat(k as f32 * 7.3));
                        let at = Vec2::new(
                            m(-1.15 + 2.3 * hk),
                            m(0.45 + 0.9 * hash(p - Vec2::splat(k as f32 * 3.1))),
                        );
                        c.spawn(shape(
                            &art,
                            mats,
                            Shape::Diamond,
                            Color::srgb(1.7, 0.7, 0.25),
                            at,
                            Vec2::splat(m(0.2)),
                            0.003,
                            hk * 3.0,
                        ));
                    }
                });
            }
        }
    }
}

fn decorate_static(
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    beacons: Query<(Entity, &Transform), Added<CampBeacon>>,
    boulders: Query<(Entity, &Boulder, &Transform), Added<Boulder>>,
    walls: Query<(Entity, &BoundaryWall), Added<BoundaryWall>>,
) {
    for (e, tf) in &beacons {
        let v = root(
            &mut commands,
            &art,
            &mut mats,
            e,
            tf.translation.z,
            Vec2::new(m(1.5), m(1.25)),
        );
        let mats = &mut *mats;
        commands.entity(v).with_children(|c| {
            c.spawn(shape(
                &art,
                mats,
                Shape::Hex,
                Color::srgb(0.2, 0.22, 0.28),
                Vec2::new(0.0, m(0.35)),
                Vec2::new(m(1.4), m(0.6)),
                0.001,
                0.0,
            ));
            c.spawn(shape(
                &art,
                mats,
                Shape::Square,
                Color::srgb(0.3, 0.34, 0.42),
                Vec2::new(0.0, m(1.75)),
                Vec2::new(m(0.8), m(2.7)),
                0.002,
                0.0,
            ));
            c.spawn(shape(
                &art,
                mats,
                Shape::Square,
                Color::srgb(0.5, 1.6, 2.2),
                Vec2::new(0.0, m(1.75)),
                Vec2::new(m(0.16), m(2.4)),
                0.003,
                0.0,
            ));
            c.spawn(shape(
                &art,
                mats,
                Shape::Diamond,
                Color::srgb(0.6, 2.4, 3.2),
                Vec2::new(0.0, m(3.75)),
                Vec2::new(m(0.55), m(0.95)),
                0.004,
                0.0,
            ));
        });
    }
    for (e, b, tf) in &boulders {
        let r = m(b.radius_m);
        let rot = hash(tf.translation.truncate()) * 0.6;
        let v = root(
            &mut commands,
            &art,
            &mut mats,
            e,
            tf.translation.z,
            Vec2::new(r * 1.15, r * 0.95),
        );
        let mats = &mut *mats;
        commands.entity(v).with_children(|c| {
            c.spawn(shape(
                &art,
                mats,
                Shape::Hept,
                Color::srgb(0.30, 0.30, 0.32),
                Vec2::new(0.0, r * 0.62),
                Vec2::new(r, r * 0.82),
                0.001,
                rot,
            ));
            c.spawn(shape(
                &art,
                mats,
                Shape::Hept,
                Color::srgb(0.42, 0.42, 0.44),
                Vec2::new(-r * 0.12, r * 0.8),
                Vec2::new(r * 0.72, r * 0.55),
                0.0015,
                rot,
            ));
            c.spawn(shape(
                &art,
                mats,
                Shape::Hept,
                Color::srgb(0.55, 0.55, 0.57),
                Vec2::new(-r * 0.28, r * 1.0),
                Vec2::new(r * 0.36, r * 0.26),
                0.002,
                rot,
            ));
        });
    }
    for (e, w) in &walls {
        commands
            .entity(e)
            .insert(Sprite::from_color(Color::srgb(0.18, 0.16, 0.14), w.size));
    }
}

fn decorate_golems(
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    q: Query<(Entity, &Transform), Added<Golem>>,
) {
    for (e, tf) in &q {
        let v = root(
            &mut commands,
            &art,
            &mut mats,
            e,
            tf.translation.z,
            Vec2::new(m(2.2), m(1.8)),
        );
        let mats = &mut *mats;
        commands.entity(v).with_children(|c| {
            let dark = Color::srgb(0.25, 0.21, 0.17);
            let body = Color::srgb(0.34, 0.29, 0.23);
            let plate = Color::srgb(0.48, 0.40, 0.30);
            for sx in [-1.0, 1.0] {
                c.spawn(shape(
                    &art,
                    mats,
                    Shape::Square,
                    dark,
                    Vec2::new(m(0.65 * sx), m(0.65)),
                    Vec2::new(m(0.62), m(1.3)),
                    0.001,
                    0.0,
                ));
            }
            c.spawn(shape(
                &art,
                mats,
                Shape::Hex,
                body,
                Vec2::new(0.0, m(2.1)),
                Vec2::splat(m(1.45)),
                0.002,
                0.0,
            ));
            c.spawn(shape(
                &art,
                mats,
                Shape::Ring,
                plate,
                Vec2::new(0.0, m(2.1)),
                Vec2::splat(m(1.25)),
                0.0025,
                0.0,
            ));
            c.spawn(shape(
                &art,
                mats,
                Shape::Hex,
                plate,
                Vec2::new(0.0, m(2.1)),
                Vec2::splat(m(0.6)),
                0.0026,
                0.52,
            ));
            for sx in [-1.0, 1.0] {
                c.spawn(shape(
                    &art,
                    mats,
                    Shape::Square,
                    Color::srgb(0.40, 0.34, 0.27),
                    Vec2::new(m(1.6 * sx), m(1.9)),
                    Vec2::new(m(0.55), m(1.6)),
                    0.003,
                    0.0,
                ));
                c.spawn(shape(
                    &art,
                    mats,
                    Shape::Hex,
                    dark,
                    Vec2::new(m(1.6 * sx), m(1.0)),
                    Vec2::splat(m(0.45)),
                    0.0035,
                    0.0,
                ));
            }
            c.spawn(shape(
                &art,
                mats,
                Shape::Hex,
                Color::srgb(0.38, 0.32, 0.26),
                Vec2::new(0.0, m(3.4)),
                Vec2::splat(m(0.62)),
                0.004,
                0.0,
            ));
            c.spawn((
                Sprite::from_color(Color::srgb(2.6, 0.7, 0.2), Vec2::new(m(0.5), m(0.26))),
                Transform::from_xyz(0.0, m(3.4), 0.005),
                GolemEye(e),
            ));
        });
    }
}

fn decorate_player(
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    q: Query<(Entity, &Transform), Added<Player>>,
) {
    for (e, tf) in &q {
        let r = m(PLAYER_RADIUS_M);
        let v = root(
            &mut commands,
            &art,
            &mut mats,
            e,
            tf.translation.z,
            Vec2::new(m(0.95), m(0.75)),
        );
        let mats = &mut *mats;
        commands.entity(v).with_children(|c| {
            c.spawn(shape(
                &art,
                mats,
                Shape::Square,
                Color::srgb(0.24, 0.22, 0.2),
                Vec2::new(0.0, m(0.45)),
                Vec2::new(m(0.55), m(0.9)),
                0.001,
                0.0,
            ));
            c.spawn(shape(
                &art,
                mats,
                Shape::Circle,
                Color::srgb(0.3, 0.26, 0.22),
                Vec2::new(0.0, m(1.2)),
                Vec2::new(m(0.62), m(0.66)),
                0.002,
                0.0,
            ));
            c.spawn(shape(
                &art,
                mats,
                Shape::Circle,
                Color::srgb(0.88, 0.82, 0.7),
                Vec2::new(0.0, m(1.2)),
                Vec2::splat(m(0.48)),
                0.0025,
                0.0,
            ));
            c.spawn(shape(
                &art,
                mats,
                Shape::Circle,
                Color::srgb(0.93, 0.8, 0.66),
                Vec2::new(0.0, m(1.95)),
                Vec2::splat(m(0.36)),
                0.003,
                0.0,
            ));
            c.spawn((
                Pivot,
                Transform::from_xyz(0.0, m(1.15), 0.004),
                Visibility::default(),
            ))
            .with_children(|w| {
                w.spawn((
                    Barrel,
                    Sprite::from_color(Color::srgb(0.4, 0.45, 0.55), Vec2::new(r * 1.4, r * 0.55)),
                    Transform::from_xyz(r * 1.05, 0.0, 0.0),
                ));
                w.spawn((
                    BarrelTip,
                    Sprite::from_color(Color::WHITE, Vec2::new(r * 0.3, r * 0.55)),
                    Transform::from_xyz(r * 1.85, 0.0, 0.0002),
                ));
            });
        });
    }
}

fn decorate_extractors(
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    q: Query<(Entity, &Transform), Added<AutomatedExtractor>>,
) {
    for (e, tf) in &q {
        let s = m(2.4);
        let v = root(
            &mut commands,
            &art,
            &mut mats,
            e,
            tf.translation.z,
            Vec2::new(s * 0.75, s * 0.65),
        );
        let mats = &mut *mats;
        commands.entity(v).with_children(|c| {
            for sx in [-1.0, 1.0] {
                c.spawn(shape(
                    &art,
                    mats,
                    Shape::Square,
                    Color::srgb(0.5, 0.5, 0.55),
                    Vec2::new(s * 0.38 * sx, m(0.2)),
                    Vec2::new(m(0.22), m(0.5)),
                    0.001,
                    0.0,
                ));
            }
            c.spawn(shape(
                &art,
                mats,
                Shape::Square,
                Color::srgb(0.17, 0.18, 0.22),
                Vec2::new(0.0, m(1.35)),
                Vec2::new(s, m(2.0)),
                0.0015,
                0.0,
            ));
            c.spawn(shape(
                &art,
                mats,
                Shape::Square,
                Color::srgb(0.09, 0.09, 0.11),
                Vec2::new(0.0, m(1.35)),
                Vec2::new(s * 0.74, m(1.5)),
                0.002,
                0.0,
            ));
            c.spawn(shape(
                &art,
                mats,
                Shape::Square,
                Color::srgb(0.32, 0.34, 0.40),
                Vec2::new(0.0, m(2.55)),
                Vec2::new(s, m(0.45)),
                0.0025,
                0.0,
            ));
            for (x, y) in [(-1.0, 0.45), (1.0, 0.45), (-1.0, 2.25), (1.0, 2.25)] {
                c.spawn(shape(
                    &art,
                    mats,
                    Shape::Circle,
                    Color::srgb(0.9, 1.2, 1.6),
                    Vec2::new(s * 0.42 * x, m(y)),
                    Vec2::splat(m(0.11)),
                    0.003,
                    0.0,
                ));
            }
            c.spawn((
                shape(
                    &art,
                    mats,
                    Shape::Tri,
                    Color::srgb(0.75, 0.7, 0.5),
                    Vec2::new(0.0, m(1.35)),
                    Vec2::splat(s * 0.26),
                    0.0035,
                    -std::f32::consts::FRAC_PI_2,
                ),
                Spin(0.0),
            ));
            c.spawn((
                Sprite::from_color(Color::srgb(0.4, 0.4, 0.35), Vec2::splat(s * 0.13)),
                Transform::from_xyz(s * 0.36, m(2.6), 0.004),
                ExtractorLamp(e),
            ));
        });
    }
}

fn decorate_pickups(
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    q: Query<(Entity, &ModulePickup, &Transform), Added<ModulePickup>>,
) {
    for (e, pk, tf) in &q {
        let v = root(
            &mut commands,
            &art,
            &mut mats,
            e,
            tf.translation.z,
            Vec2::new(m(0.45), m(0.35)),
        );
        let mats = &mut *mats;
        commands.entity(v).with_children(|c| {
            c.spawn((
                shape(
                    &art,
                    mats,
                    Shape::Diamond,
                    Color::srgb(1.6, 1.3, 0.4),
                    Vec2::new(0.0, m(0.5)),
                    Vec2::new(m(0.4), m(0.5)),
                    0.001,
                    0.0,
                ),
                Spin(2.5),
            ));
            c.spawn((
                Text2d::new(pk.kind.glyph()),
                TextFont {
                    font_size: FontSize::Px(9.0),
                    ..default()
                },
                TextColor(Color::srgb(1.0, 0.95, 0.7)),
                Transform::from_xyz(0.0, m(1.25), 0.002),
            ));
        });
    }
}

/// Launcher rounds fly on the ground plane; their glow is drawn at muzzle height.
fn decorate_projectiles(
    mut commands: Commands,
    basis: Res<ViewBasis>,
    q: Query<(Entity, &ProjectileLook, &Transform), Added<ProjectileLook>>,
) {
    for (e, look, tf) in &q {
        let lift = tf.rotation.inverse() * (basis.up() * m(1.1)).extend(0.0);
        commands
            .entity(e)
            .insert(Visibility::default())
            .with_child((
                Sprite::from_color(hdr(look.0, 4.0), Vec2::new(m(1.2), m(0.45))),
                Transform::from_translation(lift.truncate().extend(0.0)),
            ));
    }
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
    commands.spawn((
        Particle {
            vel,
            life,
            max_life: life,
            drag,
            grow,
            alpha: color.alpha(),
        },
        Sprite::from_color(color, Vec2::splat(size)),
        Transform::from_translation(pos.extend(30.0))
            .with_rotation(Quat::from_rotation_z(vel.to_angle())),
    ));
}

fn spawn_fx(
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    mut events: MessageReader<Fx>,
    basis: Res<ViewBasis>,
    mut rng: ResMut<FxRng>,
    mut shake: ResMut<Shake>,
    existing: Query<(), With<Particle>>,
    projectiles: Query<&Transform, With<Projectile>>,
) {
    let mut budget = MAX_PARTICLES.saturating_sub(existing.iter().count());
    let mut burst = |commands: &mut Commands,
                     rng: &mut FxRng,
                     n: u32,
                     pos: Vec2,
                     base: Vec2,
                     spread: f32,
                     speed: (f32, f32),
                     color: Color,
                     size: (f32, f32),
                     life: (f32, f32),
                     drag: f32,
                     grow: f32| {
        for _ in 0..n {
            if budget == 0 {
                return;
            }
            budget -= 1;
            let dir = if base == Vec2::ZERO {
                rng.dir()
            } else {
                Vec2::from_angle(rng.range(-spread, spread)).rotate(base)
            };
            spawn_particle(
                commands,
                pos,
                dir * m(rng.range(speed.0, speed.1)),
                color,
                m(rng.range(size.0, size.1)),
                rng.range(life.0, life.1),
                drag,
                grow,
            );
        }
    };
    let lift = basis.up() * m(1.0);
    for ev in events.read() {
        match lifted(*ev, lift) {
            Fx::Muzzle { pos, dir, color } => burst(
                &mut commands,
                &mut rng,
                5,
                pos,
                dir,
                0.5,
                (12.0, 30.0),
                hdr(color, 4.0),
                (0.25, 0.45),
                (0.05, 0.12),
                10.0,
                0.0,
            ),
            Fx::Beam {
                from,
                to,
                color,
                power,
            } => {
                let d = to - from;
                let width = m(0.25 + (power / 200.0).min(1.0) * 0.4);
                commands.spawn((
                    Fade {
                        life: 0.12,
                        max_life: 0.12,
                        alpha: 1.0,
                    },
                    Sprite::from_color(hdr(color, 4.0), Vec2::new(d.length(), width)),
                    Transform::from_translation(((from + to) / 2.0).extend(25.0))
                        .with_rotation(Quat::from_rotation_z(d.to_angle())),
                ));
            }
            Fx::Hit {
                pos,
                target,
                color,
                power,
            } => {
                commands.entity(target).try_insert(Pulse(0.12));
                let n = (4.0 + power.sqrt()).min(18.0) as u32;
                burst(
                    &mut commands,
                    &mut rng,
                    n,
                    pos,
                    Vec2::ZERO,
                    0.0,
                    (8.0, 28.0),
                    hdr(color, 3.0),
                    (0.2, 0.4),
                    (0.15, 0.35),
                    6.0,
                    0.0,
                );
                shake.0 = (shake.0 + power * 0.0015).min(0.45);
            }
            Fx::Deflect { pos, dir } => burst(
                &mut commands,
                &mut rng,
                7,
                pos,
                -dir,
                1.2,
                (8.0, 20.0),
                Color::srgb(1.6, 1.5, 1.2),
                (0.12, 0.25),
                (0.1, 0.25),
                8.0,
                0.0,
            ),
            Fx::Punch { pos, dir } => burst(
                &mut commands,
                &mut rng,
                3,
                pos,
                dir,
                0.6,
                (4.0, 10.0),
                Color::srgba(0.9, 0.9, 0.85, 0.7),
                (0.2, 0.35),
                (0.08, 0.15),
                10.0,
                0.0,
            ),
            Fx::Steam { pos } => burst(
                &mut commands,
                &mut rng,
                16,
                pos,
                Vec2::Y,
                1.4,
                (2.0, 7.0),
                Color::srgba(0.85, 0.9, 1.0, 0.45),
                (0.7, 1.2),
                (0.6, 1.1),
                2.0,
                m(2.0),
            ),
            Fx::Burst { pos, color } => burst(
                &mut commands,
                &mut rng,
                18,
                pos,
                Vec2::ZERO,
                0.0,
                (6.0, 22.0),
                color,
                (0.3, 0.6),
                (0.4, 0.8),
                4.0,
                -m(0.3),
            ),
            Fx::Slam { pos } => {
                spawn_shockwave(
                    &mut commands,
                    &art,
                    &mut mats,
                    pos,
                    m(GOLEM_RADIUS_M + 2.6),
                    Color::srgba(1.0, 0.8, 0.5, 0.6),
                    0.3,
                );
                burst(
                    &mut commands,
                    &mut rng,
                    14,
                    pos,
                    Vec2::ZERO,
                    0.0,
                    (6.0, 14.0),
                    Color::srgba(0.45, 0.4, 0.32, 0.7),
                    (0.5, 0.9),
                    (0.4, 0.7),
                    3.0,
                    m(1.0),
                );
                shake.0 = (shake.0 + 0.25).min(1.0);
            }
            Fx::Explosion { pos, radius } => {
                spawn_shockwave(
                    &mut commands,
                    &art,
                    &mut mats,
                    pos,
                    radius * 0.7,
                    Color::srgba(4.0, 2.0, 0.6, 0.8),
                    0.25,
                );
                spawn_shockwave(
                    &mut commands,
                    &art,
                    &mut mats,
                    pos,
                    radius,
                    Color::srgba(3.0, 1.4, 0.4, 0.9),
                    0.45,
                );
                burst(
                    &mut commands,
                    &mut rng,
                    40,
                    pos,
                    Vec2::ZERO,
                    0.0,
                    (15.0, 60.0),
                    Color::srgb(4.0, 1.6, 0.3),
                    (0.3, 0.6),
                    (0.3, 0.7),
                    4.0,
                    0.0,
                );
                burst(
                    &mut commands,
                    &mut rng,
                    20,
                    pos,
                    Vec2::ZERO,
                    0.0,
                    (3.0, 10.0),
                    Color::srgba(0.2, 0.18, 0.16, 0.6),
                    (1.5, 2.6),
                    (0.8, 1.6),
                    1.5,
                    m(3.0),
                );
                shake.0 = (shake.0 + 0.8).min(1.0);
            }
            Fx::PlayerHurt { amount } => shake.0 = (shake.0 + amount * 0.01).min(1.0),
        }
    }
    // Launcher trails.
    for tf in &projectiles {
        if budget == 0 {
            break;
        }
        budget -= 1;
        spawn_particle(
            &mut commands,
            tf.translation.truncate() + lift * 1.1,
            Vec2::ZERO,
            Color::srgba(1.5, 1.4, 0.9, 0.5),
            m(0.3),
            0.15,
            0.0,
            -m(1.5),
        );
    }
}

/// Raise point effects from the ground plane to body height.
fn lifted(ev: Fx, lift: Vec2) -> Fx {
    match ev {
        Fx::Muzzle { pos, dir, color } => Fx::Muzzle {
            pos: pos + lift,
            dir,
            color,
        },
        Fx::Beam {
            from,
            to,
            color,
            power,
        } => Fx::Beam {
            from: from + lift,
            to: to + lift,
            color,
            power,
        },
        Fx::Hit {
            pos,
            target,
            color,
            power,
        } => Fx::Hit {
            pos: pos + lift,
            target,
            color,
            power,
        },
        Fx::Deflect { pos, dir } => Fx::Deflect {
            pos: pos + lift,
            dir,
        },
        Fx::Punch { pos, dir } => Fx::Punch {
            pos: pos + lift,
            dir,
        },
        Fx::Steam { pos } => Fx::Steam { pos: pos + lift },
        Fx::Burst { pos, color } => Fx::Burst {
            pos: pos + lift * 0.6,
            color,
        },
        other => other,
    }
}

fn spawn_shockwave(
    commands: &mut Commands,
    art: &Art,
    mats: &mut Assets<ColorMaterial>,
    pos: Vec2,
    radius: f32,
    color: Color,
    life: f32,
) {
    let material = mats.add(color);
    commands.spawn((
        Shockwave {
            life,
            max_life: life,
            radius,
            alpha: color.alpha(),
            material: material.clone(),
        },
        Mesh2d(art.meshes[Shape::Ring as usize].clone()),
        MeshMaterial2d(material),
        Transform::from_translation(pos.extend(28.0)).with_scale(Vec3::splat(radius * 0.25)),
    ));
}

fn particles(
    mut commands: Commands,
    time: Res<Time>,
    mut q: Query<(Entity, &mut Particle, &mut Transform, &mut Sprite)>,
) {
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
        sprite.color.set_alpha(p.alpha * p.life / p.max_life);
    }
}

fn fades(mut commands: Commands, time: Res<Time>, mut q: Query<(Entity, &mut Fade, &mut Sprite)>) {
    for (e, mut f, mut s) in &mut q {
        f.life -= time.delta_secs();
        if f.life <= 0.0 {
            commands.entity(e).despawn();
        } else {
            s.color.set_alpha(f.alpha * f.life / f.max_life);
        }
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
        let t = 1.0 - s.life / s.max_life;
        let ease = 1.0 - (1.0 - t).powi(3);
        tf.scale = Vec3::new(
            s.radius * (0.25 + 0.75 * ease),
            s.radius * (0.25 + 0.75 * ease),
            1.0,
        );
        if let Some(mut mat) = mats.get_mut(&s.material) {
            mat.color.set_alpha(s.alpha * (1.0 - t));
        }
    }
}

fn spins(time: Res<Time>, mut q: Query<(&Spin, &mut Transform)>) {
    for (s, mut tf) in &mut q {
        tf.rotate_z(s.0 * time.delta_secs());
    }
}

fn floaters(
    mut commands: Commands,
    time: Res<Time>,
    basis: Res<ViewBasis>,
    mut q: Query<(Entity, &mut Floater, &mut Transform, &mut TextColor)>,
) {
    let dt = time.delta_secs();
    let (rot, scale) = basis.billboard();
    let up = basis.up();
    for (e, mut f, mut tf, mut c) in &mut q {
        let base = *f.base.get_or_insert(tf.translation.truncate());
        f.life -= dt;
        let age = 1.2 - f.life;
        tf.translation = (base + up * (m(2.2) + m(4.0) * age)).extend(tf.translation.z);
        tf.rotation = rot;
        // Counter the zoom too, so floaters keep a constant on-screen size.
        tf.scale = scale * basis.zoom * 1.6 * (1.0 + 0.3 * ((f.life - 1.0) / 0.2).clamp(0.0, 1.0));
        c.0.set_alpha(f.life.clamp(0.0, 1.0));
        if f.life <= 0.0 {
            commands.entity(e).despawn();
        }
    }
}

fn barrel(
    basis: Res<ViewBasis>,
    player: Single<&Player>,
    frames: Query<&FrameState>,
    mut pivot: Single<&mut Transform, With<Pivot>>,
    mut barrel: Single<(&mut Sprite, &mut Visibility), (With<Barrel>, Without<BarrelTip>)>,
    mut tip: Single<(&mut Sprite, &mut Visibility), (With<BarrelTip>, Without<Barrel>)>,
) {
    // The pivot lives in upright billboard space: aim at the *screen* direction.
    pivot.rotation = Quat::from_rotation_z(basis.world_to_screen(player.aim).to_angle());
    let Some(frame) = player.equipped.and_then(|e| frames.get(e).ok()) else {
        *barrel.1 = Visibility::Hidden;
        *tip.1 = Visibility::Hidden;
        return;
    };
    *barrel.1 = Visibility::Inherited;
    *tip.1 = Visibility::Inherited;
    barrel.0.color = match frame.kind {
        FrameKind::Regulated => Color::srgb(0.4, 0.46, 0.56),
        FrameKind::Volatile => Color::srgb(0.62, 0.3, 0.2),
    };
    let wear = 1.0 - frame.hp / frame.kind.spec().max_hp;
    tip.0.color = if frame.lockout > 0.0 {
        Color::srgb(0.8, 1.2, 1.8)
    } else {
        Color::srgb(0.8 + wear * 3.0, 0.8, 0.7 - wear * 0.5)
    };
}

fn golem_eyes(time: Res<Time>, golems: Query<&Golem>, mut eyes: Query<(&GolemEye, &mut Sprite)>) {
    let t = time.elapsed_secs();
    for (eye, mut s) in &mut eyes {
        let Ok(g) = golems.get(eye.0) else { continue };
        s.color = match g.state {
            GolemState::Windup => Color::srgb(6.0 + 2.0 * (t * 30.0).sin(), 1.2, 0.3),
            GolemState::Chase if g.target.is_some() => Color::srgb(3.0, 0.4, 1.8),
            GolemState::Chase => Color::srgb(3.0, 0.8, 0.2),
            _ => Color::srgb(1.2, 0.4, 0.15),
        };
    }
}

fn extractor_lamps(
    time: Res<Time>,
    ex: Query<(
        &AutomatedExtractor,
        &FrameState,
        &aether_foundry::core::grid::CompiledTool,
    )>,
    mut lamps: Query<(&ExtractorLamp, &mut Sprite)>,
) {
    let t = time.elapsed_secs();
    for (lamp, mut s) in &mut lamps {
        let Ok((x, frame, tool)) = ex.get(lamp.0) else {
            continue;
        };
        let pulse = 1.0 - x.timer.fraction();
        s.color = if tool.shots.is_empty() {
            if (t * 3.0).sin() > 0.0 {
                Color::srgb(2.5, 0.3, 0.2)
            } else {
                Color::srgb(0.3, 0.05, 0.05)
            }
        } else if frame.lockout > 0.0 {
            Color::srgb(0.8, 1.2, 1.8)
        } else {
            Color::srgb(0.4 + 2.0 * pulse, 1.4 + 1.0 * pulse, 0.4)
        };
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
    let dt = time.delta_secs();
    let target = player.translation.truncate();
    let k = 1.0 - (-8.0 * dt).exp();
    let a = anchor.0.unwrap_or(target).lerp(target, k);
    anchor.0 = Some(a);
    let amp = shake.0 * shake.0 * m(1.6);
    let offset = Vec2::new(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0)) * amp;
    shake.0 = (shake.0 - 1.6 * dt).max(0.0);
    cam.translation = (a + offset).extend(cam.translation.z);
}
