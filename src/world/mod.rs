//! The 512 x 512 m clearing: camp beacon, nodes, regrowth, camera.

pub mod golem;
pub mod pickups;
pub mod player;

use aether_foundry::core::economy::NodeKind;
use aether_foundry::core::force::MaterialResistance;
use avian2d::prelude::*;
use bevy::prelude::*;

use crate::{Layer, m};

pub const CLEARING_HALF_M: f32 = 256.0;
pub const BEACON_HEAL_RADIUS_M: f32 = 7.0;
pub const BEACON_HEAL_PER_SEC: f32 = 12.0;

/// A harvestable node. Its `MaterialResistance` lives alongside it.
#[derive(Component, Debug)]
pub struct ResourceNode {
    pub kind: NodeKind,
    /// Any overkill hit taints the node: it yields 10% slag on destruction.
    pub overkilled: bool,
    /// Seconds until regrowth while depleted.
    pub depleted: Option<f32>,
}

impl ResourceNode {
    pub fn is_available(&self) -> bool {
        self.depleted.is_none()
    }
}

#[derive(Component)]
pub struct CampBeacon;

/// Indestructible rock: cover, and a reason for projectiles to stop.
#[derive(Component)]
pub struct Boulder {
    pub radius_m: f32,
}

#[derive(Component)]
pub struct BoundaryWall {
    pub size: Vec2,
}

#[derive(Component)]
pub struct MainCamera;

pub struct WorldPlugin;

impl Plugin for WorldPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            player::PlayerPlugin,
            golem::GolemPlugin,
            pickups::PickupsPlugin,
        ))
        .add_systems(Startup, (spawn_camera, spawn_clearing))
        .add_systems(FixedUpdate, regrow_nodes);
    }
}

fn spawn_camera(mut commands: Commands) {
    // Zoomed in: ~13 px per metre on screen, so a 1.8 m player reads clearly.
    commands.spawn((
        Camera2d,
        MainCamera,
        Projection::Orthographic(OrthographicProjection {
            scale: 0.62,
            ..OrthographicProjection::default_2d()
        }),
    ));
}

pub fn node_radius_m(kind: NodeKind) -> f32 {
    match kind {
        NodeKind::LooseBranch => 0.7,
        NodeKind::TimberTree => 1.5,
        NodeKind::IronVein => 1.9,
    }
}

pub fn spawn_node(commands: &mut Commands, kind: NodeKind, pos_m: Vec2) -> Entity {
    let r = node_radius_m(kind);
    let mut e = commands.spawn((
        ResourceNode {
            kind,
            overkilled: false,
            depleted: None,
        },
        kind.material(),
        Transform::from_translation((pos_m * crate::PX_PER_M).extend(1.0)),
        RigidBody::Static,
        Collider::circle(m(r)),
        CollisionLayers::new(
            Layer::Node,
            [Layer::Player, Layer::Enemy, Layer::Projectile],
        ),
    ));
    if kind == NodeKind::LooseBranch {
        // Branches lie on the ground: hittable, but you walk over them.
        e.insert(Sensor);
    }
    e.id()
}

fn spawn_boulder(commands: &mut Commands, pos_m: Vec2, radius_m: f32) {
    commands.spawn((
        Boulder { radius_m },
        Transform::from_translation((pos_m * crate::PX_PER_M).extend(0.9)),
        RigidBody::Static,
        Collider::circle(m(radius_m)),
        CollisionLayers::new(
            Layer::Node,
            [Layer::Player, Layer::Enemy, Layer::Projectile],
        ),
    ));
}

/// Hand-placed layout (metres). Camp at the origin; timber to the west, an iron
/// ridge to the east, golems roaming the far field.
fn spawn_clearing(mut commands: Commands) {
    commands.spawn((
        CampBeacon,
        MaterialResistance::node(f32::INFINITY, f32::INFINITY, None), // inert, never breaks
        Transform::from_xyz(0.0, 0.0, 1.0),
        RigidBody::Static,
        Collider::circle(m(1.2)),
        CollisionLayers::new(Layer::Structure, [Layer::Player, Layer::Enemy]),
    ));

    const BRANCHES: [(f32, f32); 12] = [
        (9.0, 3.0),
        (7.0, -8.0),
        (-6.0, 9.0),
        (-10.0, -4.0),
        (12.0, 10.0),
        (3.0, 13.0),
        (-13.0, 7.0),
        (-4.0, -12.0),
        (14.0, -3.0),
        (10.0, -12.0),
        (-12.0, -11.0),
        (0.0, -15.0),
    ];
    for (x, y) in BRANCHES {
        spawn_node(&mut commands, NodeKind::LooseBranch, Vec2::new(x, y));
    }

    const TREES: [(f32, f32); 14] = [
        (-34.0, 8.0),
        (-38.0, 16.0),
        (-42.0, 2.0),
        (-46.0, 12.0),
        (-30.0, 20.0),
        (-50.0, 22.0),
        (-36.0, -6.0),
        (-54.0, 4.0),
        (-44.0, -10.0),
        (-58.0, 14.0),
        (-28.0, -2.0),
        (-40.0, 28.0),
        (-62.0, -2.0),
        (-52.0, -16.0),
    ];
    for (x, y) in TREES {
        spawn_node(&mut commands, NodeKind::TimberTree, Vec2::new(x, y));
    }

    const VEINS: [(f32, f32); 8] = [
        (40.0, -4.0),
        (46.0, 6.0),
        (52.0, -10.0),
        (44.0, -18.0),
        (58.0, 2.0),
        (62.0, -16.0),
        (50.0, 16.0),
        (66.0, 8.0),
    ];
    for (x, y) in VEINS {
        spawn_node(&mut commands, NodeKind::IronVein, Vec2::new(x, y));
    }

    const BOULDERS: [(f32, f32, f32); 9] = [
        (20.0, 22.0, 3.0),
        (24.0, -26.0, 2.5),
        (-22.0, -30.0, 3.5),
        (-20.0, 34.0, 2.0),
        (34.0, 30.0, 4.0),
        (78.0, -32.0, 3.0),
        (-70.0, 40.0, 4.5),
        (0.0, 48.0, 3.0),
        (88.0, 22.0, 2.5),
    ];
    for (x, y, r) in BOULDERS {
        spawn_boulder(&mut commands, Vec2::new(x, y), r);
    }

    // Boundary of the clearing.
    let half = m(CLEARING_HALF_M);
    let t = m(4.0);
    for (c, s) in [
        (
            Vec2::new(0.0, half + t / 2.0),
            Vec2::new(half * 2.0 + t * 2.0, t),
        ),
        (
            Vec2::new(0.0, -half - t / 2.0),
            Vec2::new(half * 2.0 + t * 2.0, t),
        ),
        (Vec2::new(half + t / 2.0, 0.0), Vec2::new(t, half * 2.0)),
        (Vec2::new(-half - t / 2.0, 0.0), Vec2::new(t, half * 2.0)),
    ] {
        commands.spawn((
            BoundaryWall { size: s },
            Transform::from_translation(c.extend(0.5)),
            RigidBody::Static,
            Collider::rectangle(s.x, s.y),
            CollisionLayers::new(
                Layer::Node,
                [Layer::Player, Layer::Enemy, Layer::Projectile],
            ),
        ));
    }
}

/// Depleted nodes regrow on a timer (branches and trees), so the bare-handed
/// bootstrap can always be repeated.
fn regrow_nodes(
    mut commands: Commands,
    time: Res<Time>,
    mut q: Query<(Entity, &mut ResourceNode, &mut MaterialResistance)>,
) {
    let dt = time.delta_secs();
    for (e, mut node, mut mat) in &mut q {
        let Some(t) = node.depleted.as_mut() else {
            continue;
        };
        *t -= dt;
        if *t <= 0.0 {
            node.depleted = None;
            node.overkilled = false;
            mat.restore();
            commands
                .entity(e)
                .remove::<ColliderDisabled>()
                .insert(Visibility::Inherited);
        }
    }
}

/// Mark a destroyed node as depleted (or refill it at once for deep deposits).
pub fn deplete_node(
    commands: &mut Commands,
    e: Entity,
    node: &mut ResourceNode,
    mat: &mut MaterialResistance,
) {
    node.overkilled = false;
    let secs = node.kind.respawn_secs();
    if secs <= 0.0 {
        mat.restore();
    } else {
        node.depleted = Some(secs);
        commands
            .entity(e)
            .insert((ColliderDisabled, Visibility::Hidden));
    }
}
