//! The painting kit shared by every decorator (see `docs/art-spec.md`):
//!
//! * [`pal`]: the art-spec palette, plus a few supporting tones.
//! * [`Art`]: unit-box meshes. Every shape fits `[-0.5, 0.5]^2`, so a part's
//!   `size` is its full width/height in px and `at` is its centre.
//! * [`Painter`]: spawns parts in billboard space with the spec's 3-tone cel
//!   shading (shadow plane bottom-right, highlight top-left) and a `#12161c`
//!   silhouette stroke drawn beneath every fill.
//! * [`TechStyle`]: the multi-punk look of everything the *player* builds.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::view::{Occluder, VisualRoot};

/// Art-spec palette (sRGB).
pub mod pal {
    use bevy::prelude::Color;

    // Ground & terrain.
    pub const MEADOW: Color = Color::srgb_u8(0x2b, 0x36, 0x2e);
    pub const DIRT: Color = Color::srgb_u8(0x47, 0x3e, 0x33);
    pub const SLATE: Color = Color::srgb_u8(0x34, 0x3b, 0x42);
    pub const INK: Color = Color::srgb_u8(0x12, 0x16, 0x1c);
    // Wood & timber.
    pub const BARK: Color = Color::srgb_u8(0x5c, 0x43, 0x31);
    pub const CANOPY: Color = Color::srgb_u8(0x35, 0x59, 0x3f);
    pub const CROWN: Color = Color::srgb_u8(0x4d, 0x7a, 0x55);
    pub const SLAG: Color = Color::srgb_u8(0x24, 0x24, 0x26);
    // Iron & hulls.
    pub const IRON: Color = Color::srgb_u8(0x63, 0x6d, 0x78);
    pub const HULL: Color = Color::srgb_u8(0x2c, 0x35, 0x3d);
    pub const BRASS: Color = Color::srgb_u8(0xc4, 0x9a, 0x45);
    pub const REGULATED: Color = Color::srgb_u8(0x4e, 0x6b, 0x78);
    // Volatile & hazards.
    pub const VOLATILE: Color = Color::srgb_u8(0x5e, 0x29, 0x29);
    pub const WARN: Color = Color::srgb_u8(0xe6, 0x8a, 0x2e);
    pub const CRIT: Color = Color::srgb_u8(0xff, 0x40, 0x2b);
    // Aether & beams.
    pub const AETHER: Color = Color::srgb_u8(0x42, 0xf5, 0xe6);
    pub const THERMAL: Color = Color::srgb_u8(0xff, 0x92, 0x33);
    pub const KINETIC: Color = Color::srgb_u8(0xd6, 0xef, 0xff);
    pub const SPARK: Color = Color::srgb_u8(0xff, 0xe1, 0x69);

    // Supporting tones (derived from the above, used for variety).
    pub const MOSS: Color = Color::srgb_u8(0x24, 0x30, 0x27);
    pub const GRASS: Color = Color::srgb_u8(0x3e, 0x52, 0x3c);
    pub const GRASS_TIP: Color = Color::srgb_u8(0x5f, 0x7f, 0x52);
    pub const DRY_GRASS: Color = Color::srgb_u8(0x6b, 0x66, 0x45);
    pub const STONE: Color = Color::srgb_u8(0x55, 0x5d, 0x64);
    pub const ASH: Color = Color::srgb_u8(0x2a, 0x2e, 0x33);
    pub const SKIN: Color = Color::srgb_u8(0xd9, 0xb0, 0x8c);
    pub const RUST: Color = Color::srgb_u8(0x7a, 0x44, 0x2c);
    pub const CHITIN: Color = Color::srgb_u8(0x6a, 0x2f, 0x24);
    pub const VOID: Color = Color::srgb_u8(0x3f, 0x2a, 0x55);
    pub const VOID_DARK: Color = Color::srgb_u8(0x24, 0x18, 0x31);
    pub const RESONANCE: Color = Color::srgb_u8(0xc2, 0x5c, 0xff);
}

/// Emissive tiers (art spec "HDR Bloom Rules"): multiply linear RGB.
pub mod tier {
    /// Subtle idle indicators.
    pub const IDLE: f32 = 1.4;
    /// Active beams, projectile cores, cracks, arcs.
    pub const ACTIVE: f32 = 2.2;
    /// Impact flashes, deflect sparks, detonation peak.
    pub const FLASH: f32 = 3.5;
}

/// `c` with its linear RGB multiplied by `k` (k > 1 pushes it into bloom).
pub fn glow(c: Color, k: f32) -> Color {
    let l = c.to_linear();
    Color::linear_rgba(l.red * k, l.green * k, l.blue * k, l.alpha)
}

/// Shadow plane: ~22% darker and slightly cooler.
pub fn dark(c: Color) -> Color {
    let s = c.to_srgba();
    Color::srgba(s.red * 0.74, s.green * 0.77, s.blue * 0.84, s.alpha)
}

/// Edge highlight: ~18% lighter and slightly warmer, kept below 1.0.
pub fn light(c: Color) -> Color {
    let s = c.to_srgba();
    Color::srgba(
        (s.red * 1.18 + 0.035).min(0.97),
        (s.green * 1.16 + 0.025).min(0.97),
        (s.blue * 1.08 + 0.01).min(0.97),
        s.alpha,
    )
}

/// Linear blend in sRGB space.
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let (a, b) = (a.to_srgba(), b.to_srgba());
    Color::srgba(
        a.red + (b.red - a.red) * t,
        a.green + (b.green - a.green) * t,
        a.blue + (b.blue - a.blue) * t,
        a.alpha + (b.alpha - a.alpha) * t,
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Circle,
    /// Centred regular triangle (point up).
    Tri,
    Diamond,
    Hex,
    Hept,
    Square,
    Ring,
    /// Wide bottom, narrow top (coats, trunks, pylons).
    Trap,
    /// Wide top, narrow bottom (hunched torsos, shields).
    TrapTop,
    /// Base-anchored spike: flat bottom, point at top centre.
    Spike,
    /// Half-ellipse: flat bottom, round top (helmets, pauldrons, mounds).
    Dome,
    /// Crystal/gem: pointed top, short pointed bottom.
    Shard,
}

const SHAPES: usize = 12;

#[derive(Resource)]
pub struct Art {
    pub meshes: [Handle<Mesh>; SHAPES],
}

impl Art {
    pub fn mesh(&self, s: Shape) -> Handle<Mesh> {
        self.meshes[s as usize].clone()
    }
}

/// A convex polygon as a triangle fan (positions, normals, UVs).
fn poly(points: &[Vec2]) -> Mesh {
    let pos: Vec<[f32; 3]> = points.iter().map(|p| [p.x, p.y, 0.0]).collect();
    let uv: Vec<[f32; 2]> = points.iter().map(|p| [p.x + 0.5, 0.5 - p.y]).collect();
    let normals = vec![[0.0, 0.0, 1.0]; points.len()];
    let mut idx = Vec::with_capacity((points.len() - 2) * 3);
    for i in 1..points.len() as u32 - 1 {
        idx.extend([0, i, i + 1]);
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx))
}

fn dome_points() -> Vec<Vec2> {
    let mut pts = vec![Vec2::new(-0.5, -0.5)];
    let n = 14;
    for i in 0..=n {
        let a = std::f32::consts::PI * (1.0 - i as f32 / n as f32);
        pts.push(Vec2::new(0.5 * a.cos(), -0.5 + a.sin()));
    }
    pts.push(Vec2::new(0.5, -0.5));
    pts
}

pub fn init_art(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    let v = Vec2::new;
    commands.insert_resource(Art {
        meshes: [
            meshes.add(Circle::new(0.5)),
            meshes.add(RegularPolygon::new(0.5, 3)),
            meshes.add(RegularPolygon::new(0.5, 4)),
            meshes.add(RegularPolygon::new(0.5, 6)),
            meshes.add(RegularPolygon::new(0.5, 7)),
            meshes.add(Rectangle::new(1.0, 1.0)),
            meshes.add(Annulus::new(0.41, 0.5)),
            meshes.add(poly(&[v(-0.5, -0.5), v(0.5, -0.5), v(0.3, 0.5), v(-0.3, 0.5)])),
            meshes.add(poly(&[v(-0.3, -0.5), v(0.3, -0.5), v(0.5, 0.5), v(-0.5, 0.5)])),
            meshes.add(poly(&[v(-0.5, -0.5), v(0.5, -0.5), v(0.0, 0.5)])),
            meshes.add(poly(&dome_points())),
            meshes.add(poly(&[
                v(0.0, 0.5),
                v(-0.5, 0.05),
                v(-0.32, -0.38),
                v(0.0, -0.5),
                v(0.32, -0.38),
                v(0.5, 0.05),
            ])),
        ],
    });
}

/// One material per colour, shared by every static part.
#[derive(Resource, Default)]
pub struct MatCache(HashMap<[u32; 4], Handle<ColorMaterial>>);

/// Part styles (bit flags).
pub const FLAT: u8 = 0;
/// Draw the `#12161c` silhouette stroke beneath this part.
pub const INKED: u8 = 1;
/// 3-tone cel shading.
pub const SHADED: u8 = 2;
pub const SOLID: u8 = INKED | SHADED;

/// Stroke width in world px: ~1.9 screen px at the iso zoom (art spec 1.5-2.0).
const STROKE: f32 = 0.8;

/// Lays out outlined, shaded parts under a visual root.
///
/// Fills climb in z from 0.001 (0.00025 per part); every stroke sits in the
/// band below 0.001, so strokes only ever show around the silhouette.
pub struct Painter<'a> {
    pub art: &'a Art,
    pub mats: &'a mut Assets<ColorMaterial>,
    cache: &'a mut MatCache,
    /// While set, parts get their own materials and fade with this owner.
    pub occlude: Option<Entity>,
    n: u32,
}

impl<'a> Painter<'a> {
    pub fn new(art: &'a Art, mats: &'a mut Assets<ColorMaterial>, cache: &'a mut MatCache) -> Self {
        Self {
            art,
            mats,
            cache,
            occlude: None,
            n: 0,
        }
    }

    /// Restart z layering (call once per visual root).
    pub fn reset(&mut self) {
        self.n = 0;
        self.occlude = None;
    }

    pub fn mat(&mut self, c: Color) -> Handle<ColorMaterial> {
        if self.occlude.is_some() {
            return self.mats.add(c);
        }
        let l = c.to_linear();
        let key = [l.red, l.green, l.blue, l.alpha].map(f32::to_bits);
        if let Some(h) = self.cache.0.get(&key) {
            return h.clone();
        }
        let h = self.mats.add(c);
        self.cache.0.insert(key, h.clone());
        h
    }

    /// A unique (animatable) material.
    pub fn own_mat(&mut self, c: Color) -> Handle<ColorMaterial> {
        self.mats.add(c)
    }

    fn occluder(&self, c: Color) -> Option<Occluder> {
        self.occlude.map(|owner| Occluder {
            owner,
            alpha: c.alpha(),
        })
    }

    /// Next fill z in the current root.
    pub fn z(&mut self) -> f32 {
        self.n += 1;
        0.001 + self.n as f32 * 0.00025
    }

    /// Spawn one part; returns the fill so callers can add markers.
    pub fn part<'c>(
        &mut self,
        c: &'c mut ChildSpawnerCommands,
        s: Shape,
        color: Color,
        at: Vec2,
        size: Vec2,
        rot: f32,
        style: u8,
    ) -> EntityCommands<'c> {
        let z = self.z();
        let stroke_z = 0.0002 + self.n as f32 * 0.000004;
        let shaded = style & SHADED != 0;
        let fill_color = if shaded { dark(color) } else { color };
        let fill = self.mat(fill_color);
        let base = shaded.then(|| self.mat(color));
        let hi = shaded.then(|| self.mat(light(color)));
        let ink = (style & INKED != 0 && s != Shape::Ring).then(|| self.mat(pal::INK.with_alpha(color.alpha())));
        let occ_fill = self.occluder(fill_color);
        let occ = self.occluder(color);
        let mesh = self.art.mesh(s);

        let mut e = c.spawn((
            Mesh2d(mesh.clone()),
            MeshMaterial2d(fill),
            Transform {
                translation: at.extend(z),
                rotation: Quat::from_rotation_z(rot),
                scale: size.extend(1.0),
            },
        ));
        if let Some(o) = occ_fill {
            e.insert(o);
        }
        if base.is_none() && ink.is_none() {
            return e;
        }
        // Inner offsets per shape keep the base/highlight inside the fill.
        let (k_base, k_hi) = match s {
            Shape::Square => (Vec2::new(-0.09, 0.09), Vec2::new(-0.2, 0.2)),
            Shape::Circle | Shape::Hept | Shape::Hex => (Vec2::new(-0.05, 0.05), Vec2::new(-0.15, 0.15)),
            Shape::Dome => (Vec2::new(-0.05, 0.02), Vec2::new(-0.14, 0.05)),
            Shape::Spike | Shape::Tri => (Vec2::new(-0.05, -0.03), Vec2::new(-0.1, -0.15)),
            _ => (Vec2::new(-0.04, 0.04), Vec2::new(-0.12, 0.12)),
        };
        e.with_children(|f| {
            if let Some(ink) = ink {
                let sx = 1.0 + 2.0 * STROKE / size.x.abs().max(0.01);
                let sy = 1.0 + 2.0 * STROKE / size.y.abs().max(0.01);
                let mut s = f.spawn((
                    Mesh2d(mesh.clone()),
                    MeshMaterial2d(ink),
                    Transform::from_xyz(0.0, 0.0, stroke_z - z).with_scale(Vec3::new(sx, sy, 1.0)),
                ));
                if let Some(o) = occ {
                    s.insert(o);
                }
            }
            if let (Some(base), Some(hi)) = (base, hi) {
                let mut b = f.spawn((
                    Mesh2d(mesh.clone()),
                    MeshMaterial2d(base),
                    Transform::from_translation(k_base.extend(0.00004)).with_scale(Vec3::new(0.82, 0.82, 1.0)),
                ));
                if let Some(o) = occ {
                    b.insert(o);
                }
                let mut h = f.spawn((
                    Mesh2d(mesh.clone()),
                    MeshMaterial2d(hi),
                    Transform::from_translation(k_hi.extend(0.00008)).with_scale(Vec3::new(0.34, 0.34, 1.0)),
                ));
                if let Some(o) = occ {
                    h.insert(o);
                }
            }
        });
        e
    }

    /// A part with a unique material (for glow pulses); never shaded/inked.
    pub fn glow_part<'c>(
        &mut self,
        c: &'c mut ChildSpawnerCommands,
        s: Shape,
        color: Color,
        at: Vec2,
        size: Vec2,
        rot: f32,
    ) -> (EntityCommands<'c>, Handle<ColorMaterial>) {
        let z = self.z();
        let m = self.own_mat(color);
        let e = c.spawn((
            Mesh2d(self.art.mesh(s)),
            MeshMaterial2d(m.clone()),
            Transform {
                translation: at.extend(z),
                rotation: Quat::from_rotation_z(rot),
                scale: size.extend(1.0),
            },
        ));
        (e, m)
    }

    /// [`Self::part`] with position and size in metres.
    pub fn pm<'c>(
        &mut self,
        c: &'c mut ChildSpawnerCommands,
        s: Shape,
        color: Color,
        at: (f32, f32),
        size: (f32, f32),
        rot: f32,
        style: u8,
    ) -> EntityCommands<'c> {
        self.part(c, s, color, mv(at), mv(size), rot, style)
    }

    /// [`Self::glow_part`] in metres.
    pub fn gm<'c>(
        &mut self,
        c: &'c mut ChildSpawnerCommands,
        s: Shape,
        color: Color,
        at: (f32, f32),
        size: (f32, f32),
        rot: f32,
    ) -> (EntityCommands<'c>, Handle<ColorMaterial>) {
        self.glow_part(c, s, color, mv(at), mv(size), rot)
    }

    /// A plain emissive sprite (eyes, lamps: recoloured by systems).
    pub fn sprite<'c>(
        &mut self,
        c: &'c mut ChildSpawnerCommands,
        color: Color,
        at: (f32, f32),
        size: (f32, f32),
        rot: f32,
    ) -> EntityCommands<'c> {
        let z = self.z();
        c.spawn((
            Sprite::from_color(color, mv(size)),
            Transform::from_translation(mv(at).extend(z)).with_rotation(Quat::from_rotation_z(rot)),
        ))
    }

    /// An empty group node (for animation pivots); children use its space.
    pub fn group<'c>(&mut self, c: &'c mut ChildSpawnerCommands, at: Vec2) -> EntityCommands<'c> {
        c.spawn((Transform::from_translation(at.extend(0.0)), Visibility::default()))
    }
}

/// Metres to px for a pair.
pub fn mv(p: (f32, f32)) -> Vec2 {
    Vec2::new(crate::m(p.0), crate::m(p.1))
}

/// Deterministic 0..1 noise from a position.
pub fn hash(p: Vec2) -> f32 {
    ((p.x * 12.9898 + p.y * 78.233).sin() * 43_758.547).fract().abs()
}

/// Visuals spawned for an entity (so they can be repainted).
#[derive(Component)]
pub struct Painted {
    /// The billboard root (camera-cancelling; owned by `view::billboards`).
    pub root: Entity,
    /// The pose group under the root: free to tilt/scale (topples, pop-ins).
    pub pose: Entity,
    pub shadow: Entity,
}

/// Ground shadow (`#12161c` at 0.45, 1.05x collider diameter: a circle on
/// the plane, which the iso camera draws as a 2:1 ellipse) plus an upright
/// visual root under `e`. Returns the root's pose group (paint into it).
///
/// The root itself must keep the exact camera-cancelling transform, so any
/// whole-body motion (toppling, pop-in) goes on the pose group: tilting the
/// root would shear under the iso counter-squash.
pub fn root(commands: &mut Commands, p: &mut Painter, e: Entity, parent_z: f32, collider_r: f32) -> Entity {
    p.reset();
    let pose = commands.spawn((Transform::default(), Visibility::default())).id();
    let v = commands
        .spawn((VisualRoot, Transform::default(), Visibility::default()))
        .add_child(pose)
        .id();
    let d = collider_r * 2.1;
    let shadow = commands
        .spawn((
            Mesh2d(p.art.mesh(Shape::Circle)),
            MeshMaterial2d(p.mat(pal::INK.with_alpha(0.45))),
            Transform::from_xyz(0.0, 0.0, 0.2 - parent_z).with_scale(Vec3::new(d, d, 1.0)),
        ))
        .id();
    commands
        .entity(e)
        .insert((Visibility::default(), Painted { root: v, pose, shadow }))
        .add_children(&[shadow, v]);
    pose
}

/// The look of everything the player builds and wears. Presentation only:
/// a future tech-path progression sets this resource; F2 cycles it for now.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TechStyle {
    /// Brass, copper, leather and steam; thermal-orange glow.
    Steampunk,
    /// Slate casings, brass trim, cyan aether cores (the art-spec baseline).
    #[default]
    Magipunk,
    /// Black chrome and neon.
    Cyberpunk,
    /// Hazmat rubber, glass vials, toxic green reagents.
    Chempunk,
}

#[derive(Clone, Copy, Debug)]
pub struct TechPalette {
    pub name: &'static str,
    /// Main casing / armour.
    pub casing: Color,
    /// Dark under-structure.
    pub dark: Color,
    /// Accent metal (rims, bands, rivets).
    pub trim: Color,
    /// Clothing / soft goods.
    pub cloth: Color,
    /// Main emissive (sRGB; multiply by a tier).
    pub glow: Color,
    /// Secondary emissive.
    pub glow2: Color,
}

impl TechStyle {
    pub const ALL: [TechStyle; 4] = [
        TechStyle::Steampunk,
        TechStyle::Magipunk,
        TechStyle::Cyberpunk,
        TechStyle::Chempunk,
    ];

    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    pub fn palette(self) -> TechPalette {
        match self {
            TechStyle::Steampunk => TechPalette {
                name: "STEAMPUNK",
                casing: Color::srgb_u8(0x8a, 0x5a, 0x32),
                dark: Color::srgb_u8(0x3a, 0x2a, 0x1e),
                trim: pal::BRASS,
                cloth: Color::srgb_u8(0x6b, 0x4a, 0x33),
                glow: pal::THERMAL,
                glow2: pal::SPARK,
            },
            TechStyle::Magipunk => TechPalette {
                name: "MAGIPUNK",
                casing: pal::REGULATED,
                dark: pal::HULL,
                trim: pal::BRASS,
                cloth: Color::srgb_u8(0x3a, 0x46, 0x5a),
                glow: pal::AETHER,
                glow2: pal::KINETIC,
            },
            TechStyle::Cyberpunk => TechPalette {
                name: "CYBERPUNK",
                casing: Color::srgb_u8(0x2e, 0x31, 0x40),
                dark: Color::srgb_u8(0x16, 0x17, 0x1f),
                trim: Color::srgb_u8(0xa9, 0xb4, 0xc2),
                cloth: Color::srgb_u8(0x26, 0x22, 0x33),
                glow: Color::srgb_u8(0xff, 0x3f, 0xb4),
                glow2: Color::srgb_u8(0x3f, 0xd9, 0xff),
            },
            TechStyle::Chempunk => TechPalette {
                name: "CHEMPUNK",
                casing: Color::srgb_u8(0x5d, 0x6b, 0x3a),
                dark: Color::srgb_u8(0x2f, 0x34, 0x24),
                trim: Color::srgb_u8(0xd9, 0xb5, 0x2b),
                cloth: Color::srgb_u8(0x6e, 0x6a, 0x3e),
                glow: Color::srgb_u8(0x9d, 0xff, 0x3a),
                glow2: Color::srgb_u8(0xe8, 0xff, 0x8a),
            },
        }
    }
}
