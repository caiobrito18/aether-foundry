//! Silhouettes: decorates logic entities (`Added<T>`) with layered, cel-shaded
//! vector art in billboard space (x right, y up, foot at the origin, metres).
//!
//! Height ratios follow `docs/art-spec.md` (visual height / collider diameter):
//! player ~1.7x, golem/warden ~2.1x, mites ~0.8x, trees trunk 1.2x/canopy 2.2x.
//! Silhouette rules: Golem = broad hunched shoulders, Mite = low spiky
//! triangle, Warden = flat wide shield face, Stalker = tall thin hunch,
//! Sapper = round bomb with a fuse.

use aether_foundry::core::bestiary::EnemyKind;
use aether_foundry::core::economy::NodeKind;
use aether_foundry::core::worldgen::{Biome, ChunkCoord, biome_of};
use bevy::prelude::*;

use super::anim::{Facing, Gait, GaitStyle, GlowPulse, Hover, Limb, LimbRole, Stride, Sway};
use super::life::{Appear, Rotor};
use super::paint::{
    Art, FLAT, INKED, MatCache, Painted, Painter, SOLID, Shape, TechStyle, dark, glow, hash, light, mix,
    mv, pal, root, tier,
};
use crate::combat::AutomatedExtractor;
use crate::m;
use crate::world::enemy::Enemy;
use crate::world::pickups::ModulePickup;
use crate::world::player::{PLAYER_RADIUS_M, Player};
use crate::world::{Boulder, BoundaryWall, CampBeacon, ResourceNode, node_radius_m};

/// The eye/visor glow of an enemy (recoloured by AI state).
#[derive(Component)]
pub struct EnemyEye(pub Entity);

/// A Warden's tower shield group (tracks its facing in billboard space).
#[derive(Component)]
pub struct WardenShield(pub Entity);

#[derive(Component)]
pub struct ExtractorLamp(pub Entity);

#[derive(Component)]
pub struct Barrel;

#[derive(Component)]
pub struct BarrelTip;

/// The player's weapon pivot (rotates to the aim on screen).
#[derive(Component)]
pub struct Pivot;

#[derive(Component)]
pub struct Spin(pub f32);

/// Visual footprint radius of an extractor (its collider is a 0.35 m pin in
/// the vein; the machine itself reads at ~2.4 m wide).
pub const EXTRACTOR_FOOTPRINT_M: f32 = 1.2;
/// Height (m) of the player's weapon pivot; point effects lift to this too.
pub const MUZZLE_HEIGHT_M: f32 = 1.5;

// ---- Systems -----------------------------------------------------------------

pub fn decorate_nodes(
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    mut cache: ResMut<MatCache>,
    q: Query<(Entity, &ResourceNode, &Transform), Added<ResourceNode>>,
) {
    let mut p = Painter::new(&art, &mut mats, &mut cache);
    for (e, node, tf) in &q {
        paint_node(&mut commands, &mut p, e, tf.translation.z, node.kind, tf.translation.truncate());
    }
}

pub fn decorate_static(
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    mut cache: ResMut<MatCache>,
    style: Res<TechStyle>,
    beacons: Query<(Entity, &Transform, Option<&Painted>), With<CampBeacon>>,
    new_beacons: Query<(), Added<CampBeacon>>,
    boulders: Query<(Entity, &Boulder, &Transform), Added<Boulder>>,
    walls: Query<(Entity, &BoundaryWall), Added<BoundaryWall>>,
) {
    let mut p = Painter::new(&art, &mut mats, &mut cache);
    if style.is_changed() || !new_beacons.is_empty() {
        for (e, tf, painted) in &beacons {
            unpaint(&mut commands, painted);
            paint_beacon(&mut commands, &mut p, e, tf.translation.z, *style);
        }
    }
    for (e, b, tf) in &boulders {
        paint_boulder(&mut commands, &mut p, e, tf.translation.z, b.radius_m, tf.translation.truncate());
    }
    for (e, w) in &walls {
        // The world's edge: a dark slate cliff band with a lighter lip.
        commands.entity(e).insert(Sprite::from_color(pal::ASH, w.size)).with_child((
            Sprite::from_color(pal::SLATE, w.size - Vec2::splat(m(1.2))),
            Transform::from_xyz(0.0, 0.0, 0.01),
        ));
    }
}

pub fn decorate_enemies(
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    mut cache: ResMut<MatCache>,
    q: Query<(Entity, &Enemy, &Transform), Added<Enemy>>,
) {
    let mut p = Painter::new(&art, &mut mats, &mut cache);
    for (e, enemy, tf) in &q {
        paint_enemy(&mut commands, &mut p, e, tf.translation.z, enemy.kind, true);
        commands.entity(e).insert(Appear::default());
    }
}

pub fn decorate_player(
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    mut cache: ResMut<MatCache>,
    style: Res<TechStyle>,
    all: Query<(Entity, &Transform, Option<&Painted>), With<Player>>,
    added: Query<(), Added<Player>>,
) {
    if !style.is_changed() && added.is_empty() {
        return;
    }
    let mut p = Painter::new(&art, &mut mats, &mut cache);
    for (e, tf, painted) in &all {
        unpaint(&mut commands, painted);
        paint_player(&mut commands, &mut p, e, tf.translation.z, *style, true);
    }
}

pub fn decorate_extractors(
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    mut cache: ResMut<MatCache>,
    style: Res<TechStyle>,
    all: Query<(Entity, &Transform, Option<&Painted>), With<AutomatedExtractor>>,
    added: Query<Entity, Added<AutomatedExtractor>>,
) {
    let mut p = Painter::new(&art, &mut mats, &mut cache);
    for (e, tf, painted) in &all {
        if style.is_changed() || added.contains(e) {
            unpaint(&mut commands, painted);
            paint_extractor(&mut commands, &mut p, e, tf.translation.z, *style, true);
            if added.contains(e) {
                commands.entity(e).insert(Appear::default());
            }
        }
    }
}

pub fn decorate_pickups(
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    mut cache: ResMut<MatCache>,
    q: Query<(Entity, &ModulePickup, &Transform), Added<ModulePickup>>,
) {
    let mut p = Painter::new(&art, &mut mats, &mut cache);
    for (e, pk, tf) in &q {
        paint_pickup(&mut commands, &mut p, e, tf.translation.z, pk.kind.glyph());
        commands.entity(e).insert(Appear::default());
    }
}

/// F2 cycles the multi-punk tech style (until progression drives it).
pub fn cycle_style(keys: Res<ButtonInput<KeyCode>>, mut style: ResMut<TechStyle>) {
    if keys.just_pressed(KeyCode::F2) {
        *style = style.next();
    }
}

/// A limb group pivoting at `pivot` (metres, body space).
fn limb<'c>(
    p: &mut Painter,
    c: &'c mut ChildSpawnerCommands,
    owner: Entity,
    pivot: (f32, f32),
    offset: f32,
    swing: f32,
    role: LimbRole,
) -> EntityCommands<'c> {
    let mut g = p.group(c, mv(pivot));
    g.insert(Limb::new(owner, offset, swing, role));
    g
}

fn unpaint(commands: &mut Commands, painted: Option<&Painted>) {
    if let Some(pt) = painted {
        commands.entity(pt.root).try_despawn();
        commands.entity(pt.shadow).try_despawn();
    }
}

// ---- Nodes -------------------------------------------------------------------

pub fn paint_node(commands: &mut Commands, p: &mut Painter, e: Entity, z: f32, kind: NodeKind, pos: Vec2) {
    let r = m(node_radius_m(kind));
    let h = hash(pos);
    let v = root(commands, p, e, z, r);
    commands.entity(v).with_children(|c| match kind {
        NodeKind::LooseBranch => {
            let rot = h * 0.6 - 0.3;
            p.pm(c, Shape::Square, pal::BARK, (0.0, 0.14), (1.4, 0.2), 0.12 + rot, SOLID);
            p.pm(c, Shape::Square, light(pal::BARK), (0.1, 0.3), (1.0, 0.16), -0.45 + rot, SOLID);
            p.pm(c, Shape::Square, pal::BARK, (-0.3, 0.45), (0.13, 0.8), 0.45, SOLID);
            p.pm(c, Shape::Square, dark(pal::BARK), (0.42, 0.42), (0.5, 0.1), 0.9, INKED);
            p.pm(c, Shape::Circle, pal::CROWN, (0.6, 0.55), (0.28, 0.22), 0.0, INKED);
            p.pm(c, Shape::Circle, pal::CANOPY, (-0.55, 0.78), (0.24, 0.2), 0.0, INKED);
        }
        NodeKind::TimberTree => {
            let k = 0.9 + 0.2 * hash(pos + Vec2::splat(3.7));
            let mut g = p.group(c, Vec2::ZERO);
            g.insert(Transform::from_scale(Vec3::new(k, k, 1.0)));
            g.with_children(|c| {
                if h < 0.55 {
                    paint_oak(c, p, e, h);
                } else {
                    paint_pine(c, p, e, h);
                }
            });
        }
        NodeKind::AetherCrystal => {
            p.pm(c, Shape::Hept, pal::SLATE, (0.0, 0.5), (3.2, 1.3), 0.0, SOLID);
            p.pm(c, Shape::Hex, pal::STONE, (-1.1, 0.45), (1.2, 0.9), 0.0, SOLID);
            p.pm(c, Shape::Hex, pal::SLATE, (1.2, 0.35), (1.0, 0.7), 0.0, SOLID);
            // Shards: (x, height, width, tilt, emissive tier).
            let shards = [
                (-0.85, 1.6, 0.6, 0.32, 1.2),
                (0.8, 1.4, 0.55, -0.38, 1.2),
                (0.35, 1.9, 0.55, -0.16, 1.3),
                (-0.35, 2.1, 0.6, 0.18, 1.3),
                (0.0, 2.9, 0.95, 0.0, tier::IDLE),
            ];
            for (i, (x, sh, w, tilt, k)) in shards.into_iter().enumerate() {
                let at = (x - tilt * sh * 0.45, 0.55 + sh * 0.5);
                p.pm(c, Shape::Shard, glow(pal::AETHER, k * 0.85), at, (w, sh), tilt, INKED);
                // Pale facet on the lit (left) side.
                p.pm(c, Shape::Shard, glow(pal::KINETIC, 1.05), (at.0 - w * 0.16, at.1 + sh * 0.06), (w * 0.38, sh * 0.62), tilt, FLAT);
                if i == 4 {
                    let base = glow(pal::AETHER, 1.0).to_linear();
                    let (mut core, mat) = p.gm(c, Shape::Shard, glow(pal::AETHER, k), (at.0 + 0.1, at.1 - 0.1), (w * 0.4, sh * 0.55), 0.0);
                    core.insert(GlowPulse { mat, base, lo: 1.15, hi: 1.5, freq: 1.7, phase: h * 6.0 });
                }
            }
            let mut mote = p.pm(c, Shape::Diamond, glow(pal::AETHER, tier::IDLE), (1.5, 2.8), (0.32, 0.45), 0.0, FLAT);
            mote.insert(Hover { base: m(2.8), amp: m(0.25), freq: 1.6, phase: h * 5.0 });
        }
        NodeKind::IronVein => {
            p.pm(c, Shape::Dome, pal::SLATE, (0.0, 1.1), (4.3, 2.2), 0.0, SOLID);
            p.pm(c, Shape::Spike, pal::SLATE, (0.55, 2.0), (1.1, 1.9), -0.15, SOLID);
            p.pm(c, Shape::Spike, pal::STONE, (-0.55, 1.95), (0.9, 1.5), 0.22, SOLID);
            p.pm(c, Shape::Hept, pal::STONE, (-1.3, 0.6), (1.7, 1.2), 0.0, SOLID);
            p.pm(c, Shape::Hex, pal::SLATE, (1.4, 0.55), (1.5, 1.1), 0.0, SOLID);
            // Raw iron lodes with brass-coloured glints (non-emissive: terrain stays < 1.0).
            for k in 0..6 {
                let hk = hash(pos + Vec2::splat(k as f32 * 7.3));
                let hy = hash(pos - Vec2::splat(k as f32 * 3.1));
                let at = (-1.3 + 2.6 * hk, 0.5 + 1.3 * hy);
                p.pm(c, Shape::Diamond, light(pal::IRON), at, (0.7, 0.52), hk, SOLID);
                p.pm(c, Shape::Diamond, light(pal::BRASS), (at.0 - 0.1, at.1 + 0.08), (0.22, 0.22), 0.0, FLAT);
            }
        }
    });
}

fn paint_oak(c: &mut ChildSpawnerCommands, p: &mut Painter, owner: Entity, h: f32) {
    p.pm(c, Shape::Tri, dark(pal::BARK), (-0.5, 0.2), (0.8, 0.55), 0.5, INKED);
    p.pm(c, Shape::Tri, dark(pal::BARK), (0.5, 0.2), (0.8, 0.55), -0.5, INKED);
    p.pm(c, Shape::Trap, pal::BARK, (0.0, 1.9), (1.05, 3.8), 0.0, SOLID);
    p.pm(c, Shape::Circle, dark(pal::BARK), (0.15, 1.5), (0.28, 0.32), 0.0, FLAT);
    p.pm(c, Shape::Square, dark(pal::BARK), (0.7, 3.2), (0.25, 1.1), -0.7, INKED);
    p.occlude = Some(owner);
    let mut canopy = p.group(c, Vec2::new(0.0, m(3.4)));
    canopy.insert(Sway { amp: 0.022, freq: 0.8 + h, phase: h * 6.0 });
    canopy.with_children(|c| {
        let blobs = [
            ((-1.25, 0.3), (2.4, 2.0)),
            ((1.3, 0.35), (2.5, 2.1)),
            ((0.0, 1.0), (3.4, 2.8)),
            ((-0.7, 2.0), (2.5, 2.2)),
            ((0.85, 1.9), (2.2, 2.0)),
            ((0.0, 2.6), (1.8, 1.4)),
        ];
        for (at, size) in blobs {
            p.pm(c, Shape::Circle, pal::CANOPY, at, size, 0.0, INKED);
        }
        // Shadow mass bottom-right, crown light top-left.
        for (at, size) in [((1.1, -0.05), (1.9, 1.3)), ((0.25, 0.25), (2.2, 1.2))] {
            p.pm(c, Shape::Circle, dark(pal::CANOPY), at, size, 0.0, FLAT);
        }
        for (at, size, col) in [
            ((-0.75, 2.2), (1.7, 1.4), pal::CROWN),
            ((-1.45, 0.95), (1.2, 0.9), pal::CROWN),
            ((0.35, 2.75), (1.1, 0.8), pal::CROWN),
            ((-0.95, 2.45), (0.7, 0.5), light(pal::CROWN)),
        ] {
            p.pm(c, Shape::Circle, col, at, size, 0.0, FLAT);
        }
    });
    p.occlude = None;
}

fn paint_pine(c: &mut ChildSpawnerCommands, p: &mut Painter, owner: Entity, h: f32) {
    let needle = mix(pal::CANOPY, pal::SLATE, 0.25);
    p.pm(c, Shape::Trap, pal::BARK, (0.0, 1.0), (0.75, 2.2), 0.0, SOLID);
    p.occlude = Some(owner);
    let mut canopy = p.group(c, Vec2::new(0.0, m(1.6)));
    canopy.insert(Sway { amp: 0.018, freq: 0.7 + h, phase: h * 4.0 });
    canopy.with_children(|c| {
        for (y, w, ht) in [(0.95, 4.1, 2.6), (2.2, 3.4, 2.4), (3.35, 2.5, 2.2), (4.35, 1.5, 1.7)] {
            p.pm(c, Shape::Spike, needle, (0.0, y), (w, ht), 0.0, SOLID);
        }
        p.pm(c, Shape::Spike, pal::CROWN, (-0.45, 3.7), (0.8, 1.0), 0.15, FLAT);
        p.pm(c, Shape::Spike, pal::CROWN, (-0.7, 2.5), (1.0, 1.1), 0.15, FLAT);
    });
    p.occlude = None;
}

pub fn paint_boulder(commands: &mut Commands, p: &mut Painter, e: Entity, z: f32, radius_m: f32, pos: Vec2) {
    let r = radius_m;
    let rot = hash(pos) * 0.5;
    let pos_m = pos / crate::PX_PER_M;
    let badlands = biome_of(ChunkCoord::of((pos_m.x, pos_m.y))) == Biome::OuterRing;
    let v = root(commands, p, e, z, m(r));
    commands.entity(v).with_children(|c| {
        p.pm(c, Shape::Hept, pal::SLATE, (0.0, r * 0.72), (r * 2.15, r * 1.55), rot, SOLID);
        p.pm(c, Shape::Hex, pal::STONE, (-r * 0.4, r * 1.05), (r * 1.0, r * 0.8), rot, SOLID);
        p.pm(c, Shape::Hept, pal::SLATE, (r * 0.75, r * 0.4), (r * 0.9, r * 0.7), 0.0, SOLID);
        if !badlands {
            p.pm(c, Shape::Dome, pal::MOSS, (-r * 0.25, r * 1.4), (r * 1.2, r * 0.42), 0.0, INKED);
            p.pm(c, Shape::Dome, dark(pal::CANOPY), (-r * 0.4, r * 1.47), (r * 0.6, r * 0.25), 0.0, FLAT);
        }
        p.pm(c, Shape::Square, pal::INK, (r * 0.3, r * 0.75), (r * 0.06, r * 0.5), 0.5, FLAT);
    });
}

pub fn paint_beacon(commands: &mut Commands, p: &mut Painter, e: Entity, z: f32, style: TechStyle) {
    let t = style.palette();
    let v = root(commands, p, e, z, m(1.3));
    commands.entity(v).with_children(|c| {
        p.pm(c, Shape::Hex, pal::SLATE, (0.0, 0.4), (3.2, 1.0), 0.0, SOLID);
        p.pm(c, Shape::Hex, pal::STONE, (0.0, 0.95), (2.3, 0.6), 0.0, SOLID);
        p.pm(c, Shape::Trap, t.casing, (0.0, 2.85), (1.2, 3.5), 0.0, SOLID);
        for y in [1.55, 2.9, 4.2] {
            p.pm(c, Shape::Square, t.trim, (0.0, y), (1.0 - (y - 1.5) * 0.08, 0.16), 0.0, INKED);
        }
        let base = glow(t.glow, 1.0).to_linear();
        let (mut channel, mat) = p.gm(c, Shape::Square, glow(t.glow, tier::IDLE), (0.0, 2.85), (0.18, 2.5), 0.0);
        channel.insert(GlowPulse { mat, base, lo: 1.1, hi: 1.5, freq: 2.0, phase: 0.0 });
        p.pm(c, Shape::Spike, t.trim, (-0.5, 4.85), (0.32, 0.9), 0.3, SOLID);
        p.pm(c, Shape::Spike, t.trim, (0.5, 4.85), (0.32, 0.9), -0.3, SOLID);
        // Pennants on the base.
        for sx in [-1.0, 1.0] {
            p.pm(c, Shape::Square, t.dark, (1.45 * sx, 1.45), (0.1, 2.5), 0.0, INKED);
            p.pm(c, Shape::Trap, t.cloth, (1.45 * sx + 0.32 * sx, 2.3), (0.6, 0.8), sx * -std::f32::consts::FRAC_PI_2, SOLID);
        }
        let mut crystal = p.group(c, Vec2::new(0.0, m(5.4)));
        crystal.insert(Hover { base: m(5.4), amp: m(0.15), freq: 1.3, phase: 0.0 });
        crystal.with_children(|c| {
            p.pm(c, Shape::Diamond, glow(t.glow, 1.15), (0.0, 0.0), (0.85, 1.35), 0.0, INKED);
            let (mut core, mat) = p.gm(c, Shape::Diamond, glow(t.glow2, tier::IDLE), (-0.05, 0.08), (0.35, 0.65), 0.0);
            core.insert(GlowPulse { mat, base: glow(t.glow2, 1.0).to_linear(), lo: 1.0, hi: 1.5, freq: 2.0, phase: 1.0 });
        });
    });
}

// ---- Player --------------------------------------------------------------------

/// `live`: the real player (gets the weapon markers the `barrel` system drives).
pub fn paint_player(commands: &mut Commands, p: &mut Painter, e: Entity, z: f32, style: TechStyle, live: bool) {
    let t = style.palette();
    let accent = mix(t.glow, pal::INK, 0.45);
    let boot = mix(pal::HULL, pal::INK, 0.4);
    let v = root(commands, p, e, z, m(PLAYER_RADIUS_M));
    commands.entity(e).insert(Stride::default());
    commands.entity(v).with_children(|c| {
        let mut body = p.group(c, Vec2::ZERO);
        body.insert(Gait::new(e, GaitStyle::Walk, 0.0));
        body.with_children(|b| {
            // Backpack rig (slides away from the aim, so it reads as "behind").
            let mut back = p.group(b, Vec2::ZERO);
            back.insert(Facing::new(e, -m(0.32)));
            back.with_children(|k| paint_pack(k, p, style));

            for (i, sx) in [-1.0f32, 1.0].into_iter().enumerate() {
                limb(p, b, e, (0.2 * sx, 1.15), i as f32, 0.5, LimbRole::Leg).with_children(|l| {
                    p.pm(l, Shape::Square, t.dark, (0.0, -0.43), (0.36, 0.95), 0.0, SOLID);
                    p.pm(l, Shape::Square, boot, (0.03 * sx, -0.98), (0.48, 0.34), 0.0, SOLID);
                });
            }
            p.pm(b, Shape::Trap, t.cloth, (0.0, 1.32), (1.35, 1.4), 0.0, SOLID);
            p.pm(b, Shape::Square, t.casing, (0.0, 1.8), (0.84, 0.75), 0.0, SOLID);
            p.pm(b, Shape::Square, t.trim, (0.0, 1.18), (1.04, 0.13), 0.0, INKED);
            p.pm(b, Shape::Square, light(t.trim), (0.12, 1.18), (0.18, 0.17), 0.0, FLAT);
            p.pm(b, Shape::Square, accent, (0.0, 2.17), (0.66, 0.17), 0.0, SOLID);
            // Sleeves swing counter to the legs.
            for (i, sx) in [-1.0f32, 1.0].into_iter().enumerate() {
                limb(p, b, e, (0.5 * sx, 2.05), 1.0 - i as f32, 0.45, LimbRole::Arm).with_children(|a| {
                    p.pm(a, Shape::Square, t.cloth, (0.02 * sx, -0.38), (0.26, 0.8), 0.0, SOLID);
                    p.pm(a, Shape::Circle, pal::SKIN, (0.03 * sx, -0.84), (0.22, 0.22), 0.0, INKED);
                });
            }
            for sx in [-1.0, 1.0] {
                p.pm(b, Shape::Dome, t.trim, (0.47 * sx, 2.12), (0.52, 0.36), 0.0, SOLID);
            }
            let mut head = p.group(b, Vec2::ZERO);
            head.insert(Facing::new(e, m(0.08)));
            head.with_children(|h| paint_head(h, p, style));
        });
        paint_gun(c, style, live);
    });
}

fn paint_pack(k: &mut ChildSpawnerCommands, p: &mut Painter, style: TechStyle) {
    let t = style.palette();
    p.pm(k, Shape::Square, t.casing, (0.0, 1.85), (0.78, 1.05), 0.0, SOLID);
    p.pm(k, Shape::Square, t.trim, (0.0, 2.3), (0.84, 0.11), 0.0, INKED);
    p.pm(k, Shape::Square, t.trim, (0.0, 1.4), (0.84, 0.11), 0.0, INKED);
    match style {
        TechStyle::Steampunk => {
            p.pm(k, Shape::Square, t.dark, (-0.22, 2.65), (0.2, 0.75), 0.0, SOLID);
            p.pm(k, Shape::Square, t.trim, (-0.22, 3.05), (0.3, 0.12), 0.0, INKED);
            p.pm(k, Shape::Circle, pal::KINETIC, (0.15, 1.9), (0.32, 0.32), 0.0, INKED);
            p.pm(k, Shape::Square, pal::INK, (0.18, 1.94), (0.03, 0.14), -0.6, FLAT);
        }
        TechStyle::Magipunk => {
            p.pm(k, Shape::Square, glow(t.glow, tier::IDLE), (0.0, 1.85), (0.2, 0.62), 0.0, FLAT);
            p.pm(k, Shape::Shard, glow(t.glow, 1.2), (-0.2, 2.7), (0.3, 0.7), 0.2, INKED);
        }
        TechStyle::Cyberpunk => {
            p.pm(k, Shape::Square, t.trim, (-0.25, 2.9), (0.05, 1.0), 0.0, FLAT);
            p.pm(k, Shape::Square, glow(t.glow, tier::IDLE), (-0.25, 3.42), (0.12, 0.12), 0.0, FLAT);
            for y in [1.6, 1.85, 2.1] {
                p.pm(k, Shape::Square, glow(t.glow2, 1.2), (0.12, y), (0.3, 0.06), 0.0, FLAT);
            }
        }
        TechStyle::Chempunk => {
            for x in [-0.18, 0.18] {
                p.pm(k, Shape::Square, mix(t.glow, pal::INK, 0.2), (x, 2.55), (0.26, 0.6), 0.0, INKED);
                p.pm(k, Shape::Square, glow(t.glow, 1.2), (x, 2.48), (0.16, 0.38), 0.0, FLAT);
                p.pm(k, Shape::Square, t.dark, (x, 2.9), (0.3, 0.1), 0.0, FLAT);
            }
        }
    }
}

fn paint_head(h: &mut ChildSpawnerCommands, p: &mut Painter, style: TechStyle) {
    let t = style.palette();
    p.pm(h, Shape::Circle, pal::SKIN, (0.0, 2.5), (0.6, 0.62), 0.0, SOLID);
    match style {
        TechStyle::Steampunk => {
            p.pm(h, Shape::Square, t.dark, (0.0, 2.73), (0.98, 0.11), 0.0, INKED);
            p.pm(h, Shape::Square, t.dark, (0.0, 2.98), (0.56, 0.48), 0.0, SOLID);
            p.pm(h, Shape::Square, t.trim, (0.0, 2.82), (0.58, 0.1), 0.0, FLAT);
            for x in [-0.1, 0.13] {
                p.pm(h, Shape::Circle, t.trim, (x, 2.9), (0.2, 0.2), 0.0, INKED);
                p.pm(h, Shape::Circle, glow(t.glow2, 1.1), (x, 2.9), (0.11, 0.11), 0.0, FLAT);
            }
        }
        TechStyle::Magipunk => {
            p.pm(h, Shape::Dome, t.cloth, (-0.02, 2.67), (0.8, 0.64), 0.0, SOLID);
            p.pm(h, Shape::Square, t.dark, (0.06, 2.52), (0.6, 0.13), 0.0, INKED);
            for x in [0.1, 0.3] {
                p.pm(h, Shape::Circle, glow(t.glow, tier::IDLE), (x, 2.52), (0.14, 0.14), 0.0, FLAT);
            }
        }
        TechStyle::Cyberpunk => {
            p.pm(h, Shape::Dome, t.casing, (0.0, 2.66), (0.72, 0.56), 0.0, SOLID);
            p.pm(h, Shape::Square, glow(t.glow, tier::IDLE), (0.1, 2.5), (0.5, 0.12), 0.0, FLAT);
            p.pm(h, Shape::Square, t.trim, (-0.27, 2.95), (0.05, 0.45), -0.2, FLAT);
            p.pm(h, Shape::Square, glow(t.glow2, 1.2), (-0.31, 3.17), (0.08, 0.08), 0.0, FLAT);
        }
        TechStyle::Chempunk => {
            p.pm(h, Shape::Dome, t.cloth, (0.0, 2.66), (0.78, 0.62), 0.0, SOLID);
            p.pm(h, Shape::Circle, t.dark, (0.13, 2.42), (0.44, 0.4), 0.0, SOLID);
            p.pm(h, Shape::Square, t.trim, (0.33, 2.33), (0.2, 0.22), 0.0, SOLID);
            for x in [0.04, 0.22] {
                p.pm(h, Shape::Circle, glow(t.glow2, 1.15), (x, 2.56), (0.12, 0.12), 0.0, FLAT);
            }
        }
    }
}

/// The handheld tool: a pivot at hand height that the `barrel` system aims.
fn paint_gun(c: &mut ChildSpawnerCommands, style: TechStyle, live: bool) {
    let t = style.palette();
    let r = m(PLAYER_RADIUS_M);
    let mut pivot = c.spawn((Transform::from_xyz(0.0, m(MUZZLE_HEIGHT_M), 0.02), Visibility::default()));
    if live {
        pivot.insert(Pivot);
    }
    pivot.with_children(|w| {
        w.spawn((
            Sprite::from_color(pal::INK, Vec2::new(r * 1.5 + 1.6, r * 0.5 + 1.6)),
            Transform::from_xyz(r * 0.92, 0.0, -0.0002),
        ));
        w.spawn((
            Sprite::from_color(t.dark, Vec2::new(r * 0.55, r * 0.42)),
            Transform::from_xyz(r * 0.25, -r * 0.2, -0.0001),
        ));
        let mut barrel = w.spawn((
            Sprite::from_color(t.casing, Vec2::new(r * 1.35, r * 0.5)),
            Transform::from_xyz(r * 0.88, 0.0, 0.0),
        ));
        if live {
            barrel.insert(Barrel);
        }
        w.spawn((
            Sprite::from_color(t.trim, Vec2::new(r * 0.18, r * 0.58)),
            Transform::from_xyz(r * 0.62, 0.0, 0.0001),
        ));
        let mut tip = w.spawn((
            Sprite::from_color(glow(t.glow2, 1.1), Vec2::new(r * 0.3, r * 0.56)),
            Transform::from_xyz(r * 1.6, 0.0, 0.0002),
        ));
        if live {
            tip.insert(BarrelTip);
        }
    });
}

// ---- Enemies -------------------------------------------------------------------

pub fn paint_enemy(commands: &mut Commands, p: &mut Painter, e: Entity, z: f32, kind: EnemyKind, live: bool) {
    let r = m(kind.spec().radius_m);
    let seed = (e.index_u32() % 97) as f32 * 0.37;
    let v = root(commands, p, e, z, r);
    commands.entity(e).insert(Stride::default());
    let eye = |c: &mut ChildSpawnerCommands, p: &mut Painter, col: Color, at: (f32, f32), size: (f32, f32)| {
        let mut s = p.sprite(c, col, at, size, 0.0);
        if live {
            s.insert(EnemyEye(e));
        }
    };
    commands.entity(v).with_children(|c| {
        let style = match kind {
            EnemyKind::ScrapGolem => GaitStyle::Stomp,
            EnemyKind::SwarmMite => GaitStyle::Skitter,
            EnemyKind::ResonanceStalker => GaitStyle::Glide,
            _ => GaitStyle::Walk,
        };
        let mut body = p.group(c, Vec2::ZERO);
        body.insert(Gait::new(e, style, seed));
        body.with_children(|b| match kind {
            EnemyKind::ScrapGolem => {
                let plate = pal::IRON;
                let hull = pal::HULL;
                let torso = mix(pal::IRON, pal::RUST, 0.35);
                let mut back = p.group(b, Vec2::ZERO);
                back.insert(Facing::new(e, -m(0.45)));
                back.with_children(|k| {
                    p.pm(k, Shape::Square, pal::SLAG, (-0.75, 6.25), (0.55, 1.9), 0.0, SOLID);
                    p.pm(k, Shape::Square, pal::SLAG, (0.0, 6.0), (0.45, 1.4), 0.0, SOLID);
                    p.pm(k, Shape::Square, pal::RUST, (-0.75, 7.2), (0.72, 0.2), 0.0, INKED);
                    p.pm(k, Shape::Square, pal::RUST, (0.0, 6.7), (0.6, 0.18), 0.0, INKED);
                });
                for (i, sx) in [-1.0f32, 1.0].into_iter().enumerate() {
                    limb(p, b, e, (0.85 * sx, 1.75), i as f32, 0.22, LimbRole::Leg).with_children(|l| {
                        p.pm(l, Shape::Square, hull, (0.0, -0.8), (1.1, 1.7), 0.0, SOLID);
                        p.pm(l, Shape::Trap, plate, (0.1 * sx, -1.45), (1.6, 0.6), 0.0, SOLID);
                    });
                }
                p.pm(b, Shape::Square, hull, (0.0, 2.0), (2.6, 0.85), 0.0, SOLID);
                // Arms: the upper arm sits behind the torso and the forearm in
                // front, so each arm is two groups sharing one shoulder pivot
                // and identical limb params (they move in lockstep).
                let golem_arm = |sx: f32, i: usize| {
                    Limb::new(e, 1.0 - i as f32, 0.14, LimbRole::Strike { raise: sx * 2.5 })
                };
                for (i, sx) in [-1.0f32, 1.0].into_iter().enumerate() {
                    let mut g = p.group(b, mv((2.3 * sx, 5.2)));
                    g.insert(golem_arm(sx, i));
                    g.with_children(|a| {
                        p.pm(a, Shape::Square, plate, (0.05 * sx, -1.05), (1.05, 2.3), 0.0, SOLID);
                    });
                }
                p.pm(b, Shape::TrapTop, torso, (0.0, 4.05), (4.5, 3.4), 0.0, SOLID);
                p.pm(b, Shape::Circle, pal::SLAG, (0.0, 3.75), (1.75, 1.75), 0.0, SOLID);
                let (mut core, mat) = p.gm(b, Shape::Circle, glow(pal::THERMAL, tier::IDLE), (0.0, 3.75), (1.15, 1.15), 0.0);
                core.insert(GlowPulse { mat, base: glow(pal::THERMAL, 1.0).to_linear(), lo: 1.1, hi: 1.5, freq: 2.6, phase: seed });
                for x in [-0.32, 0.0, 0.32] {
                    p.pm(b, Shape::Square, pal::SLAG, (x, 3.75), (0.13, 1.3), 0.0, FLAT);
                }
                for sx in [-1.0, 1.0] {
                    p.pm(b, Shape::Dome, plate, (2.05 * sx, 5.45), (2.35, 1.6), 0.0, SOLID);
                    p.pm(b, Shape::Square, pal::BRASS, (2.05 * sx, 4.97), (2.1, 0.16), 0.0, INKED);
                    for dx in [-0.6, 0.0, 0.6] {
                        p.pm(b, Shape::Circle, light(pal::BRASS), (2.05 * sx + dx, 5.5), (0.2, 0.2), 0.0, FLAT);
                    }
                }
                let mut head = p.group(b, Vec2::ZERO);
                head.insert(Facing::new(e, m(0.35)));
                head.with_children(|h| {
                    p.pm(h, Shape::Hex, hull, (0.0, 5.45), (1.45, 1.25), 0.0, SOLID);
                    p.pm(h, Shape::Square, pal::SLAG, (0.0, 5.8), (1.35, 0.3), 0.0, FLAT);
                    eye(h, p, glow(pal::THERMAL, tier::ACTIVE), (0.05, 5.42), (0.95, 0.24));
                });
                for (i, sx) in [-1.0f32, 1.0].into_iter().enumerate() {
                    let mut g = p.group(b, mv((2.3 * sx, 5.2)));
                    g.insert(golem_arm(sx, i));
                    g.with_children(|a| {
                        p.pm(a, Shape::Trap, plate, (0.3 * sx, -2.8), (1.5, 2.3), 0.0, SOLID);
                        p.pm(a, Shape::Hex, hull, (0.4 * sx, -4.2), (1.85, 1.6), 0.0, SOLID);
                        p.pm(a, Shape::Square, pal::RUST, (0.4 * sx, -3.8), (1.25, 0.3), 0.0, INKED);
                    });
                }
            }
            EnemyKind::SwarmMite => {
                let shell = pal::CHITIN;
                for (i, (x, y, a)) in [
                    (-0.48, 0.2, 0.6),
                    (-0.52, 0.12, 0.12),
                    (-0.44, 0.08, -0.4),
                    (0.48, 0.2, -0.6),
                    (0.52, 0.12, -0.12),
                    (0.44, 0.08, 0.4),
                ]
                .into_iter()
                .enumerate()
                {
                    // Tripod gait: alternate legs move together.
                    limb(p, b, e, (x * 0.35, y + 0.05), (i % 2) as f32, 0.4, LimbRole::Leg).with_children(|l| {
                        p.pm(l, Shape::Square, dark(shell), (x * 0.65, -0.05), (0.72, 0.08), a, INKED);
                    });
                }
                p.pm(b, Shape::Spike, shell, (0.0, 0.34), (1.4, 0.6), 0.0, SOLID);
                for (x, y, a) in [(-0.3, 0.55, 0.45), (0.0, 0.66, 0.0), (0.3, 0.55, -0.45)] {
                    p.pm(b, Shape::Spike, dark(shell), (x, y), (0.18, 0.28), a, INKED);
                }
                let mut face = p.group(b, Vec2::ZERO);
                face.insert(Facing::new(e, m(0.32)));
                face.with_children(|f| {
                    p.pm(f, Shape::Tri, pal::INK, (-0.06, 0.12), (0.16, 0.16), 0.3, FLAT);
                    p.pm(f, Shape::Tri, pal::INK, (0.12, 0.12), (0.16, 0.16), -0.3, FLAT);
                    eye(f, p, glow(pal::CRIT, tier::ACTIVE), (0.03, 0.34), (0.2, 0.14));
                });
            }
            EnemyKind::ShieldWarden => {
                let mut back = p.group(b, Vec2::ZERO);
                back.insert(Facing::new(e, -m(0.3)));
                back.with_children(|k| {
                    p.pm(k, Shape::Trap, pal::VOLATILE, (0.0, 3.0), (2.4, 3.6), 0.0, SOLID);
                });
                for (i, sx) in [-1.0f32, 1.0].into_iter().enumerate() {
                    limb(p, b, e, (0.65 * sx, 2.0), i as f32, 0.3, LimbRole::Leg).with_children(|l| {
                        p.pm(l, Shape::Square, pal::HULL, (0.0, -0.95), (0.85, 2.1), 0.0, SOLID);
                        p.pm(l, Shape::Trap, pal::IRON, (0.05 * sx, -1.78), (1.2, 0.45), 0.0, SOLID);
                    });
                }
                p.pm(b, Shape::Square, pal::REGULATED, (0.0, 3.3), (2.5, 2.6), 0.0, SOLID);
                p.pm(b, Shape::Square, pal::BRASS, (0.0, 2.08), (2.5, 0.2), 0.0, INKED);
                for sx in [-1.0, 1.0] {
                    p.pm(b, Shape::Dome, pal::REGULATED, (1.3 * sx, 4.5), (1.25, 0.85), 0.0, SOLID);
                }
                let mut head = p.group(b, Vec2::ZERO);
                head.insert(Facing::new(e, m(0.15)));
                head.with_children(|h| {
                    p.pm(h, Shape::Spike, pal::BRASS, (0.0, 6.2), (0.4, 1.15), 0.0, SOLID);
                    p.pm(h, Shape::Hex, pal::IRON, (0.0, 5.2), (1.35, 1.5), 0.0, SOLID);
                    eye(h, p, glow(pal::AETHER, tier::IDLE), (0.05, 5.2), (0.85, 0.18));
                });
            }
            EnemyKind::VolatileSapper => {
                let mut back = p.group(b, Vec2::ZERO);
                back.insert(Facing::new(e, -m(0.3)));
                back.with_children(|k| {
                    p.pm(k, Shape::Square, pal::RUST, (0.0, 1.35), (0.55, 1.0), 0.0, SOLID);
                    p.pm(k, Shape::Square, pal::BRASS, (0.0, 1.9), (0.62, 0.12), 0.0, INKED);
                });
                for (i, sx) in [-1.0f32, 1.0].into_iter().enumerate() {
                    limb(p, b, e, (0.32 * sx, 0.5), i as f32, 0.55, LimbRole::Leg).with_children(|l| {
                        p.pm(l, Shape::Square, pal::HULL, (0.0, -0.25), (0.32, 0.5), 0.0, SOLID);
                    });
                }
                p.pm(b, Shape::Circle, pal::VOLATILE, (0.0, 1.05), (1.75, 1.6), 0.0, SOLID);
                p.pm(b, Shape::Square, pal::WARN, (0.0, 0.92), (1.66, 0.3), 0.0, INKED);
                for x in [-0.55, -0.2, 0.15, 0.5] {
                    p.pm(b, Shape::Square, pal::INK, (x, 0.92), (0.1, 0.3), 0.5, FLAT);
                }
                p.pm(b, Shape::Circle, pal::SLAG, (0.12, 1.38), (0.64, 0.64), 0.0, SOLID);
                let (mut core, mat) = p.gm(b, Shape::Circle, glow(pal::CRIT, tier::IDLE), (0.12, 1.38), (0.42, 0.42), 0.0);
                core.insert(GlowPulse { mat, base: glow(pal::CRIT, 1.0).to_linear(), lo: 1.0, hi: 1.6, freq: 5.0, phase: seed });
                let mut face = p.group(b, Vec2::ZERO);
                face.insert(Facing::new(e, m(0.2)));
                face.with_children(|f| {
                    p.pm(f, Shape::Square, pal::SLAG, (0.15, 2.15), (0.08, 0.75), 0.2, INKED);
                    eye(f, p, glow(pal::SPARK, tier::ACTIVE), (0.23, 2.52), (0.22, 0.22));
                });
            }
            EnemyKind::ResonanceStalker => {
                let mut back = p.group(b, Vec2::ZERO);
                back.insert(Facing::new(e, -m(0.25)));
                back.with_children(|k| {
                    p.pm(k, Shape::Spike, pal::VOID_DARK, (-0.45, 3.65), (0.4, 1.15), 0.6, SOLID);
                    p.pm(k, Shape::Spike, pal::VOID_DARK, (-0.62, 3.0), (0.35, 0.95), 0.85, SOLID);
                });
                for sx in [-1.0f32, 1.0] {
                    p.pm(b, Shape::Square, pal::VOID_DARK, (0.25 * sx, 1.5), (0.28, 1.3), 0.35 * sx, SOLID);
                    p.pm(b, Shape::Square, pal::VOID_DARK, (0.38 * sx, 0.6), (0.22, 1.2), -0.35 * sx, SOLID);
                    p.pm(b, Shape::Spike, pal::VOID, (0.5 * sx, 0.08), (0.4, 0.2), 0.0, INKED);
                }
                p.pm(b, Shape::Shard, pal::VOID, (0.0, 2.9), (1.15, 2.4), -0.15, SOLID);
                for (i, sx) in [-1.0f32, 1.0].into_iter().enumerate() {
                    let role = LimbRole::Strike { raise: sx * 1.3 };
                    limb(p, b, e, (0.55 * sx, 3.2), i as f32, 0.1, role).with_children(|l| {
                        p.pm(l, Shape::Square, pal::VOID_DARK, (0.07 * sx, -0.8), (0.18, 1.8), 0.25 * sx, SOLID);
                        p.pm(l, Shape::Spike, light(pal::VOID), (0.3 * sx, -1.75), (0.2, 0.55), std::f32::consts::PI, INKED);
                    });
                }
                let mut head = p.group(b, Vec2::ZERO);
                head.insert(Facing::new(e, m(0.4)));
                head.with_children(|h| {
                    p.pm(h, Shape::Spike, pal::VOID, (0.2, 4.3), (0.65, 1.3), -0.5, SOLID);
                    eye(h, p, glow(pal::RESONANCE, tier::ACTIVE), (0.3, 4.18), (0.42, 0.14));
                });
                for (i, sx) in [-1.0f32, 1.0].into_iter().enumerate() {
                    let mut orb = p.pm(b, Shape::Diamond, glow(pal::RESONANCE, tier::IDLE), (1.05 * sx, 3.1), (0.34, 0.5), 0.0, INKED);
                    orb.insert(Hover { base: m(3.1), amp: m(0.3), freq: 2.2, phase: seed + i as f32 * 2.0 });
                }
            }
        });
        if kind == EnemyKind::ShieldWarden {
            paint_shield(c, p, e, live);
        }
    });
}

/// The Warden's tower shield: a separate group the `warden_shields` system
/// slides toward the Warden's facing (in front of the body when facing us).
fn paint_shield(c: &mut ChildSpawnerCommands, p: &mut Painter, e: Entity, live: bool) {
    let mut g = c.spawn((Transform::from_xyz(0.0, m(2.8), 0.02), Visibility::default()));
    if live {
        g.insert(WardenShield(e));
    }
    g.with_children(|s| {
        p.pm(s, Shape::Square, pal::BRASS, (0.0, 0.0), (3.5, 4.8), 0.0, SOLID);
        p.pm(s, Shape::Square, pal::IRON, (0.0, -0.05), (3.05, 4.35), 0.0, SOLID);
        for x in [-0.85, 0.85] {
            p.pm(s, Shape::Square, pal::HULL, (x, -0.05), (0.26, 4.35), 0.0, FLAT);
        }
        p.pm(s, Shape::Circle, pal::BRASS, (0.0, 0.45), (1.2, 1.2), 0.0, SOLID);
        p.pm(s, Shape::Diamond, glow(pal::AETHER, tier::IDLE), (0.0, 0.45), (0.55, 0.85), 0.0, FLAT);
        p.pm(s, Shape::Spike, pal::BRASS, (0.0, -2.5), (0.9, 0.5), std::f32::consts::PI, INKED);
    });
}

// ---- Machines & pickups --------------------------------------------------------

pub fn paint_extractor(commands: &mut Commands, p: &mut Painter, e: Entity, z: f32, style: TechStyle, live: bool) {
    let t = style.palette();
    let v = root(commands, p, e, z, m(EXTRACTOR_FOOTPRINT_M));
    commands.entity(v).with_children(|c| {
        for sx in [-1.0f32, 1.0] {
            p.pm(c, Shape::Square, t.dark, (0.95 * sx, 0.72), (0.24, 1.55), 0.35 * sx, SOLID);
            p.pm(c, Shape::Square, t.trim, (1.22 * sx, 0.1), (0.52, 0.18), 0.0, INKED);
        }
        p.pm(c, Shape::Spike, t.trim, (0.0, 0.45), (0.7, 1.0), std::f32::consts::PI, INKED);
        p.pm(c, Shape::Square, t.dark, (-1.25, 1.2), (0.72, 0.85), 0.0, SOLID);
        p.pm(c, Shape::Square, t.trim, (-1.25, 1.6), (0.78, 0.1), 0.0, FLAT);
        p.pm(c, Shape::Square, t.casing, (0.0, 1.75), (2.0, 1.9), 0.0, SOLID);
        for y in [1.0, 2.5] {
            p.pm(c, Shape::Square, t.trim, (0.0, y), (2.12, 0.16), 0.0, INKED);
        }
        p.pm(c, Shape::Circle, t.dark, (0.0, 1.75), (1.18, 1.18), 0.0, SOLID);
        let (mut core, mat) = p.gm(c, Shape::Circle, glow(t.glow, tier::IDLE), (0.0, 1.75), (0.82, 0.82), 0.0);
        core.insert(GlowPulse { mat, base: glow(t.glow, 1.0).to_linear(), lo: 1.15, hi: 1.5, freq: 3.0, phase: 0.0 });
        let mut rotor = p.pm(c, Shape::Tri, t.trim, (0.0, 1.75), (0.66, 0.66), -std::f32::consts::FRAC_PI_2, INKED);
        rotor.insert(Rotor { owner: e, last: 0.0 });
        p.pm(c, Shape::Dome, t.casing, (0.0, 2.95), (1.65, 0.85), 0.0, SOLID);
        p.pm(c, Shape::Square, t.dark, (0.55, 3.5), (0.36, 1.05), 0.0, SOLID);
        p.pm(c, Shape::Square, t.trim, (0.55, 4.02), (0.52, 0.14), 0.0, INKED);
        match style {
            TechStyle::Steampunk => {
                p.pm(c, Shape::Circle, pal::KINETIC, (-0.62, 2.15), (0.36, 0.36), 0.0, INKED);
                p.pm(c, Shape::Square, pal::INK, (-0.6, 2.18), (0.03, 0.16), -0.7, FLAT);
            }
            TechStyle::Magipunk => {
                p.pm(c, Shape::Shard, glow(t.glow, 1.2), (-0.35, 3.55), (0.35, 0.85), 0.15, INKED);
            }
            TechStyle::Cyberpunk => {
                for y in [1.25, 1.45, 1.65] {
                    p.pm(c, Shape::Square, glow(t.glow2, 1.25), (-1.25, y), (0.5, 0.06), 0.0, FLAT);
                }
            }
            TechStyle::Chempunk => {
                p.pm(c, Shape::Square, mix(t.glow, pal::INK, 0.25), (-1.25, 2.05), (0.42, 0.9), 0.0, INKED);
                p.pm(c, Shape::Square, glow(t.glow, 1.2), (-1.25, 1.95), (0.28, 0.6), 0.0, FLAT);
            }
        }
        let mut lamp = p.sprite(c, Color::srgb(0.4, 0.4, 0.35), (-0.4, 3.32), (0.3, 0.3), 0.0);
        if live {
            lamp.insert(ExtractorLamp(e));
        }
    });
}

pub fn paint_pickup(commands: &mut Commands, p: &mut Painter, e: Entity, z: f32, glyph: &'static str) {
    let v = root(commands, p, e, z, m(0.4));
    let h = (e.index_u32() % 13) as f32;
    commands.entity(v).with_children(|c| {
        let mut g = p.group(c, Vec2::new(0.0, m(0.8)));
        g.insert(Hover { base: m(0.8), amp: m(0.15), freq: 2.4, phase: h });
        g.with_children(|g| {
            p.pm(g, Shape::Diamond, pal::BRASS, (0.0, 0.0), (0.6, 0.78), 0.0, SOLID);
            let (mut core, mat) = p.gm(g, Shape::Diamond, glow(pal::SPARK, tier::IDLE), (0.0, 0.0), (0.24, 0.32), 0.0);
            core.insert(GlowPulse { mat, base: glow(pal::SPARK, 1.0).to_linear(), lo: 1.0, hi: 1.5, freq: 4.0, phase: h });
        });
        c.spawn((
            Text2d::new(glyph),
            TextFont {
                font_size: FontSize::Px(9.0),
                ..default()
            },
            TextColor(light(pal::SPARK)),
            bevy::sprite::Text2dShadow::default(),
            Transform::from_xyz(0.0, m(1.75), 0.01),
        ));
    });
}
