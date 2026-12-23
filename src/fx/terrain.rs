//! The world around the action: meadow ground, per-chunk biome dressing
//! (grass, flowers, bushes, rocks, logs, ruins, slate badlands), the camp
//! plaza and its props, trails, and ambience (cloud shadows, aether motes,
//! the beacon's heal ripple).
//!
//! Everything here is decoration: no colliders, no gameplay. Chunk props are
//! children of their `ChunkGround`, so they stream out with the chunk, and are
//! placed by a hash of the chunk so a revisited chunk looks the same. Props
//! avoid the chunk's nodes and boulders (read from the pure `chunk_plan`).

use aether_foundry::core::economy::NodeKind;
use aether_foundry::core::worldgen::{Biome, CHUNK_M, ChunkCoord, biome_of, chunk_plan, origin};
use bevy::prelude::*;

use super::anim::{GlowPulse, Sway};
use super::paint::{
    Art, FLAT, INKED, MatCache, Painter, SOLID, Shape, TechStyle, dark, glow, light, mix, mv, pal, root, tier,
};
use crate::view::{Anchor, ViewBasis, VisualRoot};
use crate::world::chunks::{ChunkGround, WorldSeed};
use crate::world::player::Player;
use crate::world::{BEACON_HEAL_RADIUS_M, MainCamera, WORLD_HALF_M, node_radius_m};
use crate::{PX_PER_M, m};

/// The heal ring on the camp plaza (tinted by the tech style).
#[derive(Component)]
pub struct CampRing;

/// An expanding pulse from the beacon.
#[derive(Component)]
pub struct Ripple {
    life: f32,
    max: f32,
    mat: Handle<ColorMaterial>,
}

#[derive(Component)]
pub struct CloudShadow {
    vel: Vec2,
}

#[derive(Component)]
pub struct Mote {
    life: f32,
    max: f32,
    vel: Vec2,
    alpha: f32,
    phase: f32,
}

#[derive(Resource, Default)]
pub struct Ambience {
    ripple_timer: f32,
}

/// Wind on the ground plane (m/s): drives cloud shadows and motes.
const WIND_M: Vec2 = Vec2::new(2.2, 0.9);
const MOTES: usize = 46;
const CLOUDS: usize = 6;
/// Camp props sit inside this radius, so chunk dressing stays out of it.
const CAMP_CLEAR_M: f32 = 11.5;
/// The heal ring and its ripple stay soft (they're ground decals, not lights).
const RING_ALPHA: f32 = 0.12;
const RIPPLE_ALPHA: f32 = 0.2;

/// Tiny deterministic stream from a seed.
struct Noise(Vec2);

impl Noise {
    fn new(c: ChunkCoord, salt: f32) -> Self {
        Self(Vec2::new(c.x as f32 * 17.13 + 3.1 + salt, c.y as f32 * 9.71 - 1.7 - salt))
    }
    fn f(&mut self) -> f32 {
        self.0 += Vec2::new(0.731, 1.317);
        super::paint::hash(self.0)
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f()
    }
}

// ---- Startup: ground, camp, ambience -----------------------------------------------

pub fn ground(
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    mut cache: ResMut<MatCache>,
    style: Res<TechStyle>,
) {
    commands.insert_resource(ClearColor(dark(pal::ASH)));
    let half = m(WORLD_HALF_M);
    commands.spawn((
        Sprite::from_color(pal::MEADOW, Vec2::splat(half * 2.0)),
        Transform::from_xyz(0.0, 0.0, -10.0),
    ));
    let mut p = Painter::new(&art, &mut mats, &mut cache);

    // Plaza: packed dirt, a paved inner ring, a stone kerb, and the heal ring.
    let flat = |p: &mut Painter, commands: &mut Commands, s: Shape, col: Color, at: Vec2, size: Vec2, z: f32, rot: f32| {
        commands.spawn((
            Mesh2d(p.art.mesh(s)),
            MeshMaterial2d(p.mat(col)),
            Transform {
                translation: at.extend(z),
                rotation: Quat::from_rotation_z(rot),
                scale: size.extend(1.0),
            },
        ));
    };
    flat(&mut p, &mut commands, Shape::Circle, pal::DIRT.with_alpha(0.9), Vec2::ZERO, Vec2::splat(m(19.0)), -9.08, 0.0);
    flat(&mut p, &mut commands, Shape::Circle, mix(pal::DIRT, pal::STONE, 0.35), Vec2::ZERO, Vec2::splat(m(12.5)), -9.07, 0.0);
    let mut n = Noise(Vec2::new(5.5, 1.25));
    // Flagstones on the inner pad.
    for i in 0..26 {
        let a = i as f32 * 2.399;
        let r = m(1.8 + 4.0 * ((i as f32 + 0.5) / 26.0).sqrt());
        let at = Vec2::from_angle(a) * r;
        let col = if n.f() < 0.5 { pal::STONE } else { mix(pal::STONE, pal::SLATE, 0.5) };
        let s = m(n.range(0.9, 1.4));
        flat(&mut p, &mut commands, Shape::Hex, pal::INK.with_alpha(0.5), at, Vec2::splat(s + 1.6), -9.065, a);
        flat(&mut p, &mut commands, Shape::Hex, col, at, Vec2::splat(s), -9.06, a);
    }
    // Kerb stones around the heal radius.
    for i in 0..30 {
        let a = i as f32 / 30.0 * std::f32::consts::TAU;
        let at = Vec2::from_angle(a) * m(BEACON_HEAL_RADIUS_M + 0.9);
        let s = m(n.range(0.7, 1.05));
        flat(&mut p, &mut commands, Shape::Hept, pal::INK.with_alpha(0.6), at, Vec2::splat(s + 1.6), -9.05, a);
        flat(&mut p, &mut commands, Shape::Hept, if i % 3 == 0 { pal::SLATE } else { pal::STONE }, at, Vec2::splat(s), -9.045, a);
    }
    let t = style.palette();
    let ring_mat = p.own_mat(t.glow.with_alpha(RING_ALPHA));
    commands.spawn((
        CampRing,
        Mesh2d(p.art.mesh(Shape::Ring)),
        MeshMaterial2d(ring_mat),
        Transform::from_xyz(0.0, 0.0, -9.0).with_scale(Vec3::new(m(BEACON_HEAL_RADIUS_M * 2.0), m(BEACON_HEAL_RADIUS_M * 2.0), 1.0)),
    ));

    // Camp props (billboards).
    for (at, kind) in CAMP_PROPS {
        let e = commands
            .spawn((Transform::from_translation(mv(at).extend(1.0)), Visibility::default()))
            .id();
        let r = match kind {
            CampProp::Tent => 1.6,
            CampProp::Crates => 0.8,
            CampProp::Barrels => 0.6,
            CampProp::Lantern => 0.3,
            CampProp::Anvil => 0.7,
        };
        let v = root(&mut commands, &mut p, e, 1.0, m(r));
        commands.entity(v).with_children(|c| paint_camp_prop(c, &mut p, kind, *style));
    }
}

#[derive(Clone, Copy)]
pub enum CampProp {
    Tent,
    Crates,
    Barrels,
    Lantern,
    Anvil,
}

/// Hand-placed around the beacon, clear of the authored branches and the
/// player spawn (see `core::worldgen::origin`).
const CAMP_PROPS: [((f32, f32), CampProp); 10] = [
    ((-4.2, 4.6), CampProp::Tent),
    ((3.4, 6.2), CampProp::Tent),
    ((5.6, -3.6), CampProp::Crates),
    ((-5.8, -2.2), CampProp::Barrels),
    ((-3.6, -1.0), CampProp::Anvil),
    ((6.3, 6.3), CampProp::Lantern),
    ((-6.3, 6.3), CampProp::Lantern),
    ((-6.3, -6.3), CampProp::Lantern),
    ((6.3, -6.3), CampProp::Lantern),
    ((0.4, 7.6), CampProp::Crates),
];

pub fn paint_camp_prop(c: &mut ChildSpawnerCommands, p: &mut Painter, kind: CampProp, style: TechStyle) {
    let t = style.palette();
    let canvas = Color::srgb_u8(0x8c, 0x80, 0x66);
    let wood = light(pal::BARK);
    match kind {
        CampProp::Tent => {
            p.pm(c, Shape::Spike, canvas, (0.0, 1.05), (3.2, 2.1), 0.0, SOLID);
            p.pm(c, Shape::Spike, dark(dark(canvas)), (0.15, 0.55), (0.9, 1.1), 0.0, FLAT);
            p.pm(c, Shape::Square, wood, (0.0, 2.15), (0.1, 0.5), 0.0, INKED);
            p.pm(c, Shape::Trap, t.cloth, (0.28, 2.3), (0.45, 0.3), -std::f32::consts::FRAC_PI_2, FLAT);
            p.pm(c, Shape::Square, dark(canvas), (-0.8, 0.95), (0.08, 1.4), 0.55, FLAT);
        }
        CampProp::Crates => {
            p.pm(c, Shape::Square, wood, (-0.35, 0.4), (0.8, 0.8), 0.0, SOLID);
            p.pm(c, Shape::Square, pal::BARK, (0.45, 0.32), (0.7, 0.64), 0.0, SOLID);
            p.pm(c, Shape::Square, wood, (0.0, 1.05), (0.62, 0.55), 0.08, SOLID);
            p.pm(c, Shape::Square, dark(pal::BARK), (-0.35, 0.4), (0.8, 0.08), 0.0, FLAT);
            p.pm(c, Shape::Square, t.trim, (0.45, 0.32), (0.1, 0.64), 0.0, FLAT);
        }
        CampProp::Barrels => {
            for (x, y) in [(-0.3, 0.45), (0.35, 0.4)] {
                p.pm(c, Shape::Square, pal::BARK, (x, y), (0.55, 0.85), 0.0, SOLID);
                p.pm(c, Shape::Square, pal::IRON, (x, y + 0.22), (0.58, 0.08), 0.0, FLAT);
                p.pm(c, Shape::Square, pal::IRON, (x, y - 0.22), (0.58, 0.08), 0.0, FLAT);
            }
        }
        CampProp::Lantern => {
            p.pm(c, Shape::Square, pal::BARK, (0.0, 1.0), (0.16, 2.0), 0.0, SOLID);
            p.pm(c, Shape::Square, pal::BARK, (0.22, 1.95), (0.5, 0.1), 0.0, INKED);
            p.pm(c, Shape::Square, pal::HULL, (0.42, 1.72), (0.3, 0.36), 0.0, INKED);
            let base = glow(pal::THERMAL, 1.0).to_linear();
            let (mut lamp, mat) = p.gm(c, Shape::Square, glow(pal::THERMAL, tier::IDLE), (0.42, 1.72), (0.2, 0.26), 0.0);
            lamp.insert(GlowPulse { mat, base, lo: 1.1, hi: 1.45, freq: 7.3, phase: 0.0 });
        }
        CampProp::Anvil => {
            p.pm(c, Shape::Square, pal::BARK, (0.0, 0.3), (0.7, 0.6), 0.0, SOLID);
            p.pm(c, Shape::TrapTop, pal::IRON, (0.0, 0.8), (1.2, 0.4), 0.0, SOLID);
            p.pm(c, Shape::Spike, pal::IRON, (0.75, 0.86), (0.35, 0.3), -std::f32::consts::FRAC_PI_2, INKED);
            p.pm(c, Shape::Square, pal::BRASS, (-0.25, 1.1), (0.4, 0.12), 0.3, INKED);
        }
    }
}

// ---- Chunk dressing ----------------------------------------------------------------

pub fn decorate_chunk_ground(
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    mut cache: ResMut<MatCache>,
    seed: Res<WorldSeed>,
    q: Query<(Entity, &ChunkGround, &Transform), Added<ChunkGround>>,
) {
    let mut p = Painter::new(&art, &mut mats, &mut cache);
    for (e, cg, tf) in &q {
        dress_chunk(&mut commands, &mut p, e, cg.0, tf.translation.z, seed.0);
    }
}

/// Things props must not overlap (metres): nodes, boulders, the camp.
fn blockers(c: ChunkCoord, seed: u64) -> Vec<(Vec2, f32)> {
    let mut v = vec![];
    let v2 = |p: (f32, f32)| Vec2::new(p.0, p.1);
    match biome_of(c) {
        Biome::Origin => {
            v.push((Vec2::ZERO, CAMP_CLEAR_M));
            for p in origin::BRANCHES {
                v.push((v2(p), node_radius_m(NodeKind::LooseBranch) + 0.6));
            }
            for p in origin::TREES {
                v.push((v2(p), node_radius_m(NodeKind::TimberTree) + 1.2));
            }
            for p in origin::VEINS {
                v.push((v2(p), node_radius_m(NodeKind::IronVein) + 1.0));
            }
            for (x, y, r) in origin::BOULDERS {
                v.push((Vec2::new(x, y), r + 1.0));
            }
        }
        _ => {
            let plan = chunk_plan(seed, c);
            for (kind, p) in plan.nodes {
                v.push((v2(p), node_radius_m(kind) + 1.0));
            }
            for (p, r) in plan.boulders {
                v.push((v2(p), r + 1.0));
            }
        }
    }
    v
}

/// Dirt trails out of camp (metres): to the timber grove, the iron ridge, and
/// north/south into the field.
const TRAILS: [[(f32, f32); 3]; 4] = [
    [(-9.0, 1.0), (-20.0, 5.0), (-30.0, 6.0)],
    [(9.0, -1.0), (22.0, -3.0), (36.0, -4.0)],
    [(1.0, 9.0), (-2.0, 24.0), (2.0, 44.0)],
    [(-1.0, -9.0), (3.0, -26.0), (-4.0, -60.0)],
];

fn dress_chunk(commands: &mut Commands, p: &mut Painter, chunk: Entity, c: ChunkCoord, chunk_z: f32, seed: u64) {
    let biome = biome_of(c);
    let (x0, y0) = c.min_m();
    let min = Vec2::new(x0, y0);
    let block = blockers(c, seed);
    let mut n = Noise::new(c, 0.0);
    let free = |at: Vec2, r: f32| {
        at.x.abs() < WORLD_HALF_M - 3.0
            && at.y.abs() < WORLD_HALF_M - 3.0
            && block.iter().all(|(b, br)| at.distance(*b) > br + r)
    };

    commands.entity(chunk).with_children(|c| {
        // -- Flat ground: tint patches (clusters of overlapping ellipses).
        let patches: &[(Color, f32)] = match biome {
            Biome::OuterRing => &[
                (pal::SLATE.with_alpha(0.75), 0.42),
                (pal::ASH.with_alpha(0.6), 0.28),
                (pal::DIRT.with_alpha(0.5), 0.15),
                (mix(pal::SLATE, pal::STONE, 0.4).with_alpha(0.5), 0.15),
            ],
            _ => &[
                (pal::MOSS.with_alpha(0.55), 0.35),
                (pal::GRASS.with_alpha(0.4), 0.35),
                (pal::DIRT.with_alpha(0.45), 0.18),
                (mix(pal::GRASS, pal::CROWN, 0.3).with_alpha(0.25), 0.12),
            ],
        };
        let count = if biome == Biome::OuterRing { 26 } else { 18 };
        for i in 0..count {
            let pick = n.f();
            let mut acc = 0.0;
            let mut col = patches[0].0;
            for (cl, w) in patches {
                acc += w;
                if pick <= acc {
                    col = *cl;
                    break;
                }
            }
            let centre = Vec2::new(n.f(), n.f()) * CHUNK_M;
            let r = n.range(3.0, if biome == Biome::OuterRing { 13.0 } else { 9.0 });
            for k in 0..3 {
                let off = Vec2::from_angle(n.f() * std::f32::consts::TAU) * r * 0.5 * k as f32;
                let size = Vec2::new(r * n.range(1.0, 1.6), r * n.range(0.6, 1.1));
                c.spawn((
                    Mesh2d(p.art.mesh(Shape::Circle)),
                    MeshMaterial2d(p.mat(col)),
                    Transform {
                        translation: mv(((centre + off).x, (centre + off).y)).extend(0.01 + i as f32 * 0.002 + k as f32 * 0.0005),
                        rotation: Quat::from_rotation_z(n.f() * 3.0),
                        scale: mv((size.x, size.y)).extend(1.0),
                    },
                ));
            }
        }
        // -- Trails (origin only): chains of dirt blobs with pebble edges.
        if biome == Biome::Origin {
            for trail in TRAILS {
                for seg in trail.windows(2) {
                    let (a, b) = (Vec2::new(seg[0].0, seg[0].1), Vec2::new(seg[1].0, seg[1].1));
                    let steps = (a.distance(b) / 1.4).ceil() as i32;
                    for s in 0..steps {
                        let w = a.lerp(b, s as f32 / steps as f32);
                        let local = w - min;
                        if local.x < 0.0 || local.y < 0.0 || local.x >= CHUNK_M || local.y >= CHUNK_M {
                            continue;
                        }
                        let jitter = Vec2::new(n.range(-0.6, 0.6), n.range(-0.6, 0.6));
                        let size = n.range(2.4, 3.4);
                        c.spawn((
                            Mesh2d(p.art.mesh(Shape::Circle)),
                            MeshMaterial2d(p.mat(pal::DIRT.with_alpha(0.7))),
                            Transform::from_translation(mv(((local + jitter).x, (local + jitter).y)).extend(0.2))
                                .with_scale(mv((size, size * 0.85)).extend(1.0)),
                        ));
                    }
                }
            }
        }
        // -- Pebbles.
        for _ in 0..14 {
            let at = Vec2::new(n.f(), n.f()) * CHUNK_M;
            let col = if biome == Biome::OuterRing { pal::STONE } else { mix(pal::DIRT, pal::STONE, 0.5) };
            c.spawn((
                Mesh2d(p.art.mesh(Shape::Hept)),
                MeshMaterial2d(p.mat(col.with_alpha(0.8))),
                Transform::from_translation(mv((at.x, at.y)).extend(0.25))
                    .with_rotation(Quat::from_rotation_z(n.f() * 3.0))
                    .with_scale(Vec3::splat(m(n.range(0.25, 0.55)))),
            ));
        }

        // -- Upright props.
        let mut spawn_prop = |c: &mut ChildSpawnerCommands, n: &mut Noise, kind: Prop, at: Vec2| {
            let local = at - min;
            if let Some(r) = kind.shadow_m() {
                c.spawn((
                    Mesh2d(p.art.mesh(Shape::Circle)),
                    MeshMaterial2d(p.mat(pal::INK.with_alpha(0.32))),
                    Transform::from_translation(mv((local.x, local.y)).extend(0.2 - chunk_z))
                        .with_scale(Vec3::splat(m(r * 2.1))),
                ));
            }
            p.reset();
            let h = n.f();
            c.spawn((
                VisualRoot,
                Anchor {
                    ground: at * PX_PER_M,
                    parent_z: chunk_z,
                },
                Transform::from_translation(mv((local.x, local.y)).extend(0.0)),
                Visibility::default(),
            ))
            .with_children(|v| paint_prop(v, p, kind, h, biome));
        };
        let place = |n: &mut Noise, r: f32| -> Option<Vec2> {
            for _ in 0..4 {
                let at = min + Vec2::new(n.range(1.0, CHUNK_M - 1.0), n.range(1.0, CHUNK_M - 1.0));
                if free(at, r) {
                    return Some(at);
                }
            }
            None
        };
        let table: &[(Prop, u32, f32)] = match biome {
            Biome::Origin => &[
                (Prop::Bush, 4, 1.2),
                (Prop::Rock, 6, 0.6),
                (Prop::Stump, 1, 0.6),
            ],
            Biome::MidRing => &[
                (Prop::Bush, 10, 1.2),
                (Prop::Rock, 7, 0.6),
                (Prop::Mushrooms, 4, 0.5),
                (Prop::Log, 2, 1.4),
                (Prop::Stump, 2, 0.6),
                (Prop::Ruin, if n.f() < 0.35 { 1 } else { 0 }, 2.0),
            ],
            Biome::OuterRing => &[
                (Prop::SlateSpire, 7, 1.0),
                (Prop::Rock, 10, 0.6),
                (Prop::CrystalShard, 4, 0.5),
                (Prop::SlagHeap, 3, 1.2),
                (Prop::Ruin, if n.f() < 0.5 { 1 } else { 0 }, 2.0),
            ],
        };
        for &(kind, count, r) in table {
            for _ in 0..count {
                if let Some(at) = place(&mut n, r) {
                    spawn_prop(c, &mut n, kind, at);
                }
            }
        }
        // Grass and flowers grow in clumps.
        let (clumps, flowers) = match biome {
            Biome::Origin => (16, 9),
            Biome::MidRing => (18, 5),
            Biome::OuterRing => (8, 0),
        };
        for _ in 0..clumps {
            let Some(centre) = place(&mut n, 0.3) else { continue };
            let k = 2 + (n.f() * 4.0) as i32;
            for _ in 0..k {
                let at = centre + Vec2::new(n.range(-1.6, 1.6), n.range(-1.6, 1.6));
                if free(at, 0.2) {
                    spawn_prop(c, &mut n, Prop::Tuft, at);
                }
            }
        }
        for _ in 0..flowers {
            let Some(centre) = place(&mut n, 0.3) else { continue };
            for _ in 0..3 {
                let at = centre + Vec2::new(n.range(-1.2, 1.2), n.range(-1.2, 1.2));
                if free(at, 0.2) {
                    spawn_prop(c, &mut n, Prop::Flower, at);
                }
            }
        }
    });
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Prop {
    Tuft,
    Flower,
    Bush,
    Rock,
    Mushrooms,
    Log,
    Stump,
    Ruin,
    SlateSpire,
    CrystalShard,
    SlagHeap,
}

impl Prop {
    fn shadow_m(self) -> Option<f32> {
        match self {
            Prop::Tuft | Prop::Flower | Prop::Mushrooms => None,
            Prop::Rock | Prop::CrystalShard | Prop::Stump => Some(0.45),
            Prop::Bush => Some(0.9),
            Prop::Log | Prop::SlagHeap => Some(1.1),
            Prop::Ruin => Some(1.0),
            Prop::SlateSpire => Some(0.7),
        }
    }
}

pub fn paint_prop(c: &mut ChildSpawnerCommands, p: &mut Painter, kind: Prop, h: f32, biome: Biome) {
    let outer = biome == Biome::OuterRing;
    match kind {
        Prop::Tuft => {
            let (base, tip) = if outer || h > 0.85 {
                (pal::DRY_GRASS, light(pal::DRY_GRASS))
            } else {
                (pal::GRASS, pal::GRASS_TIP)
            };
            let mut g = p.group(c, Vec2::ZERO);
            g.insert(Sway { amp: 0.09, freq: 1.6 + h, phase: h * 9.0 });
            g.with_children(|g| {
                let blades = [(-0.22, 0.55, 0.35), (0.0, 0.85, -0.05), (0.2, 0.65, -0.3), (-0.08, 0.45, 0.15)];
                for (i, (x, ht, rot)) in blades.into_iter().enumerate() {
                    let ht = ht * (0.75 + 0.5 * h);
                    let col = match i {
                        1 => tip,
                        3 => dark(base),
                        _ => base,
                    };
                    p.pm(g, Shape::Spike, col, (x - rot * ht * 0.45, ht * 0.5), (0.2, ht), rot, FLAT);
                }
            });
        }
        Prop::Flower => {
            let petals = [
                Color::srgb_u8(0xd9, 0xc2, 0x5a),
                Color::srgb_u8(0xd6, 0xdc, 0xcf),
                Color::srgb_u8(0x8f, 0x78, 0xc9),
                Color::srgb_u8(0xc7, 0x5a, 0x4a),
            ];
            let col = petals[(h * 4.0) as usize % 4];
            let mut g = p.group(c, Vec2::ZERO);
            g.insert(Sway { amp: 0.12, freq: 1.9 + h, phase: h * 7.0 });
            g.with_children(|g| {
                let ht = 0.45 + 0.3 * h;
                p.pm(g, Shape::Square, pal::GRASS, (0.0, ht * 0.5), (0.05, ht), 0.0, FLAT);
                p.pm(g, Shape::Spike, pal::GRASS_TIP, (0.08, ht * 0.35), (0.12, 0.2), -0.6, FLAT);
                p.pm(g, Shape::Circle, col, (0.0, ht), (0.2, 0.18), 0.0, INKED);
                p.pm(g, Shape::Circle, pal::SPARK, (0.0, ht), (0.07, 0.07), 0.0, FLAT);
            });
        }
        Prop::Bush => {
            let k = 0.8 + 0.5 * h;
            let mut g = p.group(c, Vec2::ZERO);
            g.insert(Sway { amp: 0.02, freq: 1.0 + h, phase: h * 5.0 });
            g.with_children(|g| {
                for (x, y, w, ht) in [(-0.55, 0.5, 1.1, 0.9), (0.55, 0.45, 1.1, 0.85), (0.0, 0.85, 1.3, 1.1)] {
                    p.pm(g, Shape::Circle, pal::CANOPY, (x * k, y * k), (w * k, ht * k), 0.0, INKED);
                }
                p.pm(g, Shape::Circle, dark(pal::CANOPY), (0.45 * k, 0.35 * k), (0.8 * k, 0.5 * k), 0.0, FLAT);
                p.pm(g, Shape::Circle, pal::CROWN, (-0.35 * k, 1.05 * k), (0.7 * k, 0.5 * k), 0.0, FLAT);
                p.pm(g, Shape::Circle, light(pal::CROWN), (-0.45 * k, 1.15 * k), (0.3 * k, 0.2 * k), 0.0, FLAT);
                if h > 0.6 {
                    for (x, y) in [(0.3, 0.8), (-0.1, 0.55), (0.6, 0.6)] {
                        p.pm(g, Shape::Circle, Color::srgb_u8(0xb0, 0x3a, 0x3a), (x * k, y * k), (0.13, 0.13), 0.0, FLAT);
                    }
                }
            });
        }
        Prop::Rock => {
            let k = 0.5 + 0.6 * h;
            let col = if h > 0.5 { pal::STONE } else { pal::SLATE };
            p.pm(c, Shape::Hept, col, (0.0, 0.32 * k), (1.1 * k, 0.75 * k), h, SOLID);
            if !outer && h < 0.4 {
                p.pm(c, Shape::Dome, pal::MOSS, (-0.1 * k, 0.6 * k), (0.6 * k, 0.2 * k), 0.0, FLAT);
            }
        }
        Prop::Mushrooms => {
            let cap = mix(pal::AETHER, pal::SLATE, 0.45);
            for (x, ht, w) in [(-0.25, 0.35, 0.4), (0.15, 0.5, 0.5), (0.4, 0.25, 0.3)] {
                p.pm(c, Shape::Square, Color::srgb_u8(0xc9, 0xcf, 0xc0), (x, ht * 0.5), (0.08, ht), 0.0, FLAT);
                p.pm(c, Shape::Dome, cap, (x, ht + 0.05), (w, w * 0.55), 0.0, SOLID);
                p.pm(c, Shape::Circle, light(cap), (x - w * 0.15, ht + 0.12), (0.06, 0.06), 0.0, FLAT);
            }
        }
        Prop::Log => {
            let rot = h * 0.3 - 0.15;
            p.pm(c, Shape::Square, pal::BARK, (0.0, 0.32), (2.6, 0.55), rot, SOLID);
            p.pm(c, Shape::Circle, light(pal::BARK), (1.28, 0.32 + rot * 1.3), (0.5, 0.55), 0.0, INKED);
            p.pm(c, Shape::Circle, dark(pal::BARK), (1.28, 0.32 + rot * 1.3), (0.25, 0.28), 0.0, FLAT);
            p.pm(c, Shape::Dome, pal::MOSS, (-0.4, 0.62 - rot * 0.4), (1.2, 0.22), rot, FLAT);
        }
        Prop::Stump => {
            p.pm(c, Shape::Trap, pal::BARK, (0.0, 0.3), (0.85, 0.6), 0.0, SOLID);
            p.pm(c, Shape::Circle, light(pal::BARK), (0.0, 0.6), (0.55, 0.18), 0.0, INKED);
            p.pm(c, Shape::Tri, dark(pal::BARK), (-0.45, 0.1), (0.4, 0.3), 0.5, INKED);
        }
        Prop::Ruin => {
            // A toppled magitech pylon: snapped column, banding, a dead socket.
            let lean = h * 0.4 - 0.2;
            p.pm(c, Shape::Trap, pal::HULL, (0.0, 1.2), (1.0, 2.4), lean, SOLID);
            p.pm(c, Shape::Square, pal::BRASS, (-lean * 0.8, 1.6), (0.95, 0.14), lean, INKED);
            p.pm(c, Shape::Circle, pal::SLAG, (-lean * 0.6, 1.0), (0.4, 0.4), 0.0, SOLID);
            p.pm(c, Shape::Circle, mix(pal::AETHER, pal::SLAG, 0.75), (-lean * 0.6, 1.0), (0.2, 0.2), 0.0, FLAT);
            p.pm(c, Shape::Spike, dark(pal::HULL), (-lean * 2.4, 2.55), (0.7, 0.5), lean + 0.3, INKED);
            for (x, rot) in [(1.1, 0.4), (-1.0, -0.2), (1.5, -0.6)] {
                p.pm(c, Shape::Square, pal::IRON, (x, 0.12), (0.6, 0.2), rot, SOLID);
            }
        }
        Prop::SlateSpire => {
            let k = 0.7 + 0.7 * h;
            p.pm(c, Shape::Spike, pal::SLATE, (0.0, 1.1 * k), (1.1 * k, 2.2 * k), h * 0.2 - 0.1, SOLID);
            p.pm(c, Shape::Spike, pal::STONE, (0.6 * k, 0.6 * k), (0.6 * k, 1.2 * k), -0.2, SOLID);
            p.pm(c, Shape::Spike, mix(pal::SLATE, pal::ASH, 0.5), (-0.5 * k, 0.5 * k), (0.55 * k, 1.0 * k), 0.25, SOLID);
        }
        Prop::CrystalShard => {
            p.pm(c, Shape::Hept, pal::SLATE, (0.0, 0.18), (0.9, 0.4), 0.0, SOLID);
            p.pm(c, Shape::Shard, glow(pal::AETHER, 1.2), (0.05, 0.6), (0.3, 0.8), -0.15, INKED);
            p.pm(c, Shape::Shard, glow(pal::AETHER, 1.1), (-0.22, 0.45), (0.2, 0.5), 0.35, INKED);
        }
        Prop::SlagHeap => {
            p.pm(c, Shape::Dome, pal::SLAG, (0.0, 0.45), (2.2, 0.9), 0.0, SOLID);
            p.pm(c, Shape::Dome, mix(pal::SLAG, pal::RUST, 0.4), (0.35, 0.75), (0.9, 0.45), 0.0, SOLID);
            p.pm(c, Shape::Square, pal::IRON, (-0.6, 0.55), (0.5, 0.12), 0.6, INKED);
        }
    }
}

// ---- Ambience ------------------------------------------------------------------

pub fn camp_tint(
    style: Res<TechStyle>,
    q: Query<&MeshMaterial2d<ColorMaterial>, With<CampRing>>,
    mut mats: ResMut<Assets<ColorMaterial>>,
) {
    if !style.is_changed() {
        return;
    }
    for h in &q {
        if let Some(mut mat) = mats.get_mut(&h.0) {
            mat.color = style.palette().glow.with_alpha(RING_ALPHA);
        }
    }
}

pub fn spawn_ambience(mut commands: Commands, art: Res<Art>, mut mats: ResMut<Assets<ColorMaterial>>) {
    let mut n = Noise(Vec2::new(0.37, 7.1));
    for _ in 0..CLOUDS {
        let at = Vec2::new(n.range(-60.0, 60.0), n.range(-60.0, 60.0));
        let size = Vec2::new(n.range(22.0, 40.0), n.range(14.0, 24.0));
        commands.spawn((
            CloudShadow { vel: WIND_M * n.range(0.8, 1.2) },
            Mesh2d(art.mesh(Shape::Circle)),
            MeshMaterial2d(mats.add(pal::INK.with_alpha(0.085))),
            Transform::from_translation(mv((at.x, at.y)).extend(0.5)).with_scale(mv((size.x, size.y)).extend(1.0)),
        ));
    }
}

pub fn ambience(
    mut commands: Commands,
    time: Res<Time>,
    basis: Res<ViewBasis>,
    style: Res<TechStyle>,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    mut amb: ResMut<Ambience>,
    cam: Single<&Transform, (With<MainCamera>, Without<CloudShadow>, Without<Mote>)>,
    player: Single<&Transform, (With<Player>, Without<CloudShadow>, Without<Mote>, Without<MainCamera>)>,
    mut clouds: Query<(&CloudShadow, &mut Transform), (Without<Mote>, Without<MainCamera>, Without<Player>)>,
    mut motes: Query<(Entity, &mut Mote, &mut Transform, &mut Sprite), (Without<CloudShadow>, Without<MainCamera>, Without<Player>)>,
    mut ripples: Query<(Entity, &mut Ripple, &mut Transform), (Without<CloudShadow>, Without<Mote>, Without<MainCamera>, Without<Player>)>,
) {
    let dt = time.delta_secs();
    let t = time.elapsed_secs();
    let centre = cam.translation.truncate();
    let mut n = Noise(Vec2::new(t * 3.1, t * 1.7));

    // Cloud shadows drift with the wind and wrap around the camera.
    let span = m(70.0);
    for (cl, mut tf) in &mut clouds {
        tf.translation += (cl.vel * PX_PER_M * dt).extend(0.0);
        let d = tf.translation.truncate() - centre;
        if d.x > span {
            tf.translation.x -= span * 2.0;
        } else if d.x < -span {
            tf.translation.x += span * 2.0;
        }
        if d.y > span {
            tf.translation.y -= span * 2.0;
        } else if d.y < -span {
            tf.translation.y += span * 2.0;
        }
    }

    // Aether motes: drift up the screen and sideways, fading in and out.
    let mut alive = 0;
    let up = basis.up();
    for (e, mut mo, mut tf, mut sprite) in &mut motes {
        mo.life -= dt;
        if mo.life <= 0.0 {
            commands.entity(e).despawn();
            continue;
        }
        alive += 1;
        let wobble = basis.screen_to_world(Vec2::X) * (t * 1.3 + mo.phase).sin() * m(0.4);
        tf.translation += ((mo.vel + up * m(0.5) + wobble) * dt).extend(0.0);
        let age = 1.0 - mo.life / mo.max;
        let fade = (age * 5.0).min(1.0) * ((1.0 - age) * 3.0).min(1.0);
        sprite.color.set_alpha(mo.alpha * fade);
    }
    let biome = biome_of(ChunkCoord::of((player.translation.x / PX_PER_M, player.translation.y / PX_PER_M)));
    let target = if biome == Biome::OuterRing { MOTES + 20 } else { MOTES };
    for _ in alive..target.min(alive + 3) {
        let at = centre + Vec2::new(n.range(-50.0, 50.0), n.range(-50.0, 50.0)) * PX_PER_M;
        let warm = n.f() < 0.3;
        let col = if warm { glow(pal::SPARK, 1.2) } else { glow(pal::AETHER, 1.3) };
        let life = n.range(4.0, 8.0);
        let alpha = n.range(0.35, 0.8);
        let size = m(n.range(0.1, 0.2));
        commands.spawn((
            Mote {
                life,
                max: life,
                vel: WIND_M * PX_PER_M * 0.6,
                alpha,
                phase: n.f() * 6.0,
            },
            Sprite::from_color(col.with_alpha(0.0), Vec2::splat(size)),
            Transform::from_translation(at.extend(29.0)),
        ));
    }

    // The beacon's heal ripple.
    amb.ripple_timer -= dt;
    if amb.ripple_timer <= 0.0 {
        amb.ripple_timer = 2.8;
        let mat = mats.add(style.palette().glow.with_alpha(RIPPLE_ALPHA));
        commands.spawn((
            Ripple { life: 1.8, max: 1.8, mat: mat.clone() },
            Mesh2d(art.mesh(Shape::Ring)),
            MeshMaterial2d(mat),
            Transform::from_xyz(0.0, 0.0, -8.95).with_scale(Vec3::splat(m(2.0))),
        ));
    }
    for (e, mut r, mut tf) in &mut ripples {
        r.life -= dt;
        if r.life <= 0.0 {
            mats.remove(&r.mat);
            commands.entity(e).despawn();
            continue;
        }
        let k = 1.0 - r.life / r.max;
        let ease = 1.0 - (1.0 - k).powi(2);
        let d = m(2.0 + (BEACON_HEAL_RADIUS_M * 2.0 - 2.0) * ease);
        tf.scale = Vec3::new(d, d, 1.0);
        if let Some(mut mat) = mats.get_mut(&r.mat) {
            mat.color.set_alpha(RIPPLE_ALPHA * (1.0 - k));
        }
    }
}
