//! Procedural visuals and feedback. Gameplay spawns logic entities only; this
//! module decorates them (`Added<T>`) with layered vector art and turns [`Fx`]
//! messages into particles, beams, shockwaves, floaters and camera shake.
//!
//! Art follows `docs/art-spec.md`:
//! * [`paint`]: palette, emissive tiers, the cel-shading/outline painter, tech styles
//! * [`units`]: silhouettes of nodes, enemies, the player, machines, pickups
//! * [`terrain`]: ground, biome dressing, the camp, ambience
//! * [`anim`]: gait, limbs, facing, sway, hover, glow pulses
//! * [`life`]: pop-ins, death topples, felled trees, machine rotors
//! * [`contact`]: `AETHER_CONTACT=<dir>` contact sheets for visual review

pub mod anim;
pub mod contact;
pub mod life;
pub mod paint;
pub mod terrain;
pub mod units;

use aether_foundry::core::force::{Channel, ForceVector};
use aether_foundry::core::frame::{FrameKind, FrameState};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;

use crate::combat::{AutomatedExtractor, Projectile};
use crate::view::{Pulse, ViewBasis};
use crate::world::MainCamera;
use crate::world::enemy::{Enemy, EnemyState};
use crate::world::player::Player;
use crate::{GameSet, m};
use aether_foundry::core::bestiary::EnemyKind;
use paint::{Art, MatCache, Shape, TechStyle, glow, pal, tier};
use units::{Barrel, BarrelTip, EnemyEye, ExtractorLamp, MUZZLE_HEIGHT_M, Pivot, Spin, WardenShield};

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
    /// A footfall (or a body/tree hitting the ground): dust on the plane;
    /// heavy ones thump the camera when close.
    Footstep {
        pos: Vec2,
        heavy: bool,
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
    glow(c, k)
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

/// Handheld recoil (1 on a shot, decays): kicks the weapon pivot back.
#[derive(Resource, Default)]
struct Recoil(f32);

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
            .init_resource::<MatCache>()
            .init_resource::<TechStyle>()
            .init_resource::<terrain::Ambience>()
            .init_resource::<Recoil>()
            .add_observer(life::on_enemy_removed)
            .add_systems(PreStartup, paint::init_art)
            .add_systems(Startup, (camera_post, terrain::ground, terrain::spawn_ambience))
            .add_systems(
                Update,
                (
                    units::cycle_style,
                    (
                        units::decorate_nodes,
                        units::decorate_static,
                        units::decorate_enemies,
                        terrain::decorate_chunk_ground,
                        units::decorate_player,
                        units::decorate_extractors,
                        units::decorate_pickups,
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
                        enemy_eyes,
                        warden_shields,
                        extractor_lamps,
                    ),
                    (
                        (anim::gaits, anim::limbs, life::corpses, life::appears).chain(),
                        life::node_transitions,
                        life::rotors,
                        anim::facings,
                        anim::sways,
                        anim::hovers,
                        anim::glow_pulses,
                        terrain::camp_tint,
                        terrain::ambience,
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
        contact::plugin(app);
    }
}

fn camera_post(mut commands: Commands, cam: Single<Entity, With<MainCamera>>) {
    commands.entity(*cam).insert((
        Tonemapping::TonyMcMapface,
        Bloom {
            intensity: 0.18,
            ..Bloom::NATURAL
        },
        DebandDither::Enabled,
    ));
}

/// Launcher rounds fly on the ground plane; their glow is drawn at muzzle height.
fn decorate_projectiles(
    mut commands: Commands,
    basis: Res<ViewBasis>,
    q: Query<(Entity, &ProjectileLook, &Transform), Added<ProjectileLook>>,
) {
    for (e, look, tf) in &q {
        let lift = tf.rotation.inverse() * (basis.up() * m(MUZZLE_HEIGHT_M)).extend(0.0);
        commands
            .entity(e)
            .insert(Visibility::default())
            .with_children(|c| {
                c.spawn((
                    Sprite::from_color(hdr(look.0, 1.2).with_alpha(0.35), Vec2::new(m(1.8), m(0.9))),
                    Transform::from_translation(lift.truncate().extend(-0.01)),
                ));
                c.spawn((
                    Sprite::from_color(hdr(look.0, tier::ACTIVE), Vec2::new(m(1.2), m(0.4))),
                    Transform::from_translation(lift.truncate().extend(0.0)),
                ));
            });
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
    mut recoil: ResMut<Recoil>,
    anchor: Res<CamAnchor>,
    player: Query<&Transform, With<Player>>,
    existing: Query<(), With<Particle>>,
    projectiles: Query<&Transform, With<Projectile>>,
) {
    let player_pos = player.single().ok().map(|t| t.translation.truncate());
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
    let lift = basis.up() * m(MUZZLE_HEIGHT_M);
    for ev in events.read() {
        if let (Fx::Muzzle { pos, .. }, Some(pp)) = (ev, player_pos)
            && pos.distance(pp) < m(3.0)
        {
            recoil.0 = 1.0;
        }
        match lifted(*ev, lift) {
            Fx::Muzzle { pos, dir, color } => burst(
                &mut commands,
                &mut rng,
                5,
                pos,
                dir,
                0.5,
                (12.0, 30.0),
                hdr(color, tier::FLASH),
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
                // Active-tier core, a white-hot centre line and a soft halo.
                let d = to - from;
                let width = m(0.25 + (power / 200.0).min(1.0) * 0.4);
                let tf = Transform::from_translation(((from + to) / 2.0).extend(25.0))
                    .with_rotation(Quat::from_rotation_z(d.to_angle()));
                for (col, w, alpha, dz) in [
                    (hdr(color, 1.2), width * 2.6, 0.3, 0.0),
                    (hdr(color, tier::ACTIVE), width, 1.0, 0.01),
                    (hdr(pal::KINETIC, tier::ACTIVE), width * 0.3, 1.0, 0.02),
                ] {
                    commands.spawn((
                        Fade {
                            life: 0.12,
                            max_life: 0.12,
                            alpha,
                        },
                        Sprite::from_color(col.with_alpha(alpha), Vec2::new(d.length(), w)),
                        tf.with_translation(tf.translation + Vec3::Z * dz),
                    ));
                }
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
                    hdr(color, tier::FLASH),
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
                hdr(pal::SPARK, tier::FLASH),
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
                    m(4.4),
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
            Fx::Footstep { pos, heavy } => {
                let (n, size, speed) = if heavy { (7, (0.7, 1.2), (2.0, 6.0)) } else { (2, (0.35, 0.6), (1.0, 3.0)) };
                burst(
                    &mut commands,
                    &mut rng,
                    n,
                    pos,
                    Vec2::ZERO,
                    0.0,
                    speed,
                    paint::mix(pal::DIRT, pal::STONE, 0.4).with_alpha(if heavy { 0.55 } else { 0.4 }),
                    size,
                    (0.35, 0.7),
                    5.0,
                    m(if heavy { 1.6 } else { 0.8 }),
                );
                if heavy && let Some(a) = anchor.0 {
                    // Thump falls off with distance from the camera.
                    let near = 1.0 - (pos.distance(a) / m(30.0)).min(1.0);
                    shake.0 = (shake.0 + 0.14 * near).min(1.0);
                }
            }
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
            hdr(pal::SPARK, 1.2).with_alpha(0.5),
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
        Mesh2d(art.mesh(Shape::Ring)),
        MeshMaterial2d(material),
        Transform::from_translation(pos.extend(28.0)).with_scale(Vec3::splat(radius * 0.5)),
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
        // The ring mesh is unit-diameter: scale by the diameter.
        let d = 2.0 * s.radius * (0.25 + 0.75 * ease);
        tf.scale = Vec3::new(d, d, 1.0);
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
    time: Res<Time>,
    mut recoil: ResMut<Recoil>,
    basis: Res<ViewBasis>,
    style: Res<TechStyle>,
    player: Single<&Player>,
    frames: Query<&FrameState>,
    mut pivot: Single<&mut Transform, With<Pivot>>,
    mut barrel: Single<(&mut Sprite, &mut Visibility), (With<Barrel>, Without<BarrelTip>)>,
    mut tip: Single<(&mut Sprite, &mut Visibility), (With<BarrelTip>, Without<Barrel>)>,
) {
    // The pivot lives in upright billboard space: aim at the *screen* direction,
    // and tuck the tool behind the body when aiming away from the viewer.
    let screen = basis.world_to_screen(player.aim);
    pivot.rotation = Quat::from_rotation_z(screen.to_angle());
    // Kick back along the aim and snap forward again; a touch of muzzle climb.
    recoil.0 = (recoil.0 - time.delta_secs() * 7.0).max(0.0);
    let kick = recoil.0 * recoil.0;
    let back = screen.normalize_or(Vec2::X) * -m(0.35) * kick;
    pivot.translation.x = back.x;
    pivot.translation.y = m(MUZZLE_HEIGHT_M) + back.y;
    pivot.rotate_z(0.18 * kick * if screen.x < 0.0 { -1.0 } else { 1.0 });
    pivot.translation.z = if screen.normalize_or_zero().y > 0.35 { 0.00015 } else { 0.02 };
    let Some(frame) = player.equipped.and_then(|e| frames.get(e).ok()) else {
        *barrel.1 = Visibility::Hidden;
        *tip.1 = Visibility::Hidden;
        return;
    };
    *barrel.1 = Visibility::Inherited;
    *tip.1 = Visibility::Inherited;
    let t = style.palette();
    barrel.0.color = match frame.kind {
        FrameKind::Regulated => t.casing,
        FrameKind::Volatile => pal::VOLATILE,
    };
    let wear = 1.0 - frame.hp / frame.kind.spec().max_hp;
    tip.0.color = if frame.lockout > 0.0 {
        hdr(pal::KINETIC, tier::IDLE)
    } else if frame.kind == FrameKind::Volatile && wear > 0.5 {
        // Volatile below half HP: cracks run hot (active tier).
        hdr(pal::CRIT, tier::ACTIVE)
    } else {
        paint::mix(hdr(t.glow2, tier::IDLE), hdr(pal::CRIT, tier::ACTIVE), wear)
    };
}

fn enemy_eyes(time: Res<Time>, enemies: Query<&Enemy>, mut eyes: Query<(&EnemyEye, &mut Sprite)>) {
    let t = time.elapsed_secs();
    for (eye, mut s) in &mut eyes {
        let Ok(g) = enemies.get(eye.0) else { continue };
        s.color = match (g.kind, g.state) {
            // A lit fuse blinks fast.
            (EnemyKind::VolatileSapper, EnemyState::Windup) => {
                if (t * 24.0).sin() > 0.0 {
                    hdr(pal::SPARK, tier::FLASH)
                } else {
                    hdr(pal::CRIT, 0.6)
                }
            }
            // Wind-up telegraph: flickering flash tier.
            (_, EnemyState::Windup) => hdr(pal::CRIT, tier::FLASH + 0.5 * (t * 30.0).sin()),
            (_, EnemyState::Chase) if g.target.is_some() => hdr(pal::RESONANCE, tier::ACTIVE),
            (EnemyKind::ShieldWarden, _) => hdr(pal::AETHER, tier::IDLE),
            (EnemyKind::ResonanceStalker, _) => hdr(pal::RESONANCE, tier::ACTIVE),
            (EnemyKind::SwarmMite, _) => hdr(pal::CRIT, tier::ACTIVE),
            (_, EnemyState::Chase) => hdr(pal::THERMAL, tier::ACTIVE),
            _ => hdr(pal::THERMAL, tier::IDLE),
        };
    }
}

/// Keep each Warden's shield on its facing side: offset toward the facing as
/// seen on screen, in front of the body when it faces the viewer, and
/// foreshortened when seen edge-on.
fn warden_shields(
    basis: Res<ViewBasis>,
    enemies: Query<&Enemy>,
    mut shields: Query<(&WardenShield, &mut Transform)>,
) {
    for (ws, mut tf) in &mut shields {
        let Ok(e) = enemies.get(ws.0) else { continue };
        let screen = basis.world_to_screen(e.facing).normalize_or(Vec2::NEG_Y);
        // Shield bash: draw it in during the wind-up, shove it out on the
        // strike (the first 0.35 s of recovery), then settle.
        let cooldown = e.kind.spec().cooldown;
        let (reach, grow) = match e.state {
            EnemyState::Windup => (0.75, 0.96),
            EnemyState::Recover => {
                let k = ((e.timer - (cooldown - 0.35)) / 0.35).clamp(0.0, 1.0);
                (1.0 + 0.7 * k, 1.0 + 0.12 * k)
            }
            _ => (1.0, 1.0),
        };
        tf.translation.x = screen.x * m(1.4) * reach;
        tf.translation.y = m(2.8) + screen.y * m(0.5) * reach;
        tf.translation.z = if screen.y < 0.0 { 0.02 } else { -0.02 };
        tf.scale.x = (0.35 + 0.65 * screen.y.abs()) * grow;
        tf.scale.y = grow;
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
            // Unwired: blink a warning.
            if (t * 3.0).sin() > 0.0 {
                hdr(pal::CRIT, tier::ACTIVE)
            } else {
                hdr(pal::CRIT, 0.3)
            }
        } else if frame.lockout > 0.0 {
            hdr(pal::KINETIC, tier::IDLE)
        } else {
            // Charging toward the next cycle: idle -> active.
            hdr(Color::srgb(0.45, 1.0, 0.5), tier::IDLE + (tier::ACTIVE - tier::IDLE) * pulse)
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
