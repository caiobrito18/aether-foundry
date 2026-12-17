//! The player's pack, and physical pickups scattered in the world.

use std::collections::BTreeMap;

use aether_foundry::core::economy::{Resource, Stockpile};
use aether_foundry::core::grid::ModuleKind;
use avian2d::prelude::*;
use bevy::prelude::*;

use super::player::Player;
use crate::fx::Floater;
use crate::m;

/// Raw resources and loose modules the player carries.
#[derive(Resource, Default, Debug)]
pub struct Pack {
    pub stock: Stockpile,
    pub modules: BTreeMap<ModuleKind, u32>,
    /// Fabricated extractors not yet deployed.
    pub extractors: u32,
}

impl Pack {
    pub fn module_count(&self, k: ModuleKind) -> u32 {
        self.modules.get(&k).copied().unwrap_or(0)
    }
    pub fn add_module(&mut self, k: ModuleKind) {
        *self.modules.entry(k).or_default() += 1;
    }
    pub fn take_module(&mut self, k: ModuleKind) -> bool {
        match self.modules.get_mut(&k) {
            Some(n) if *n > 0 => {
                *n -= 1;
                true
            }
            _ => false,
        }
    }
    pub fn add_resource(&mut self, r: Resource, n: u32) {
        self.stock.add(r, n);
    }
}

/// A loose module lying on the ground (scattered by a detonation or a wrecked machine).
#[derive(Component, Debug)]
pub struct ModulePickup {
    pub kind: ModuleKind,
    /// Brief delay so freshly scattered modules visibly fly out first.
    pub arm: f32,
}

pub fn spawn_module_pickup(commands: &mut Commands, kind: ModuleKind, pos: Vec2, fling: Vec2) {
    commands.spawn((
        ModulePickup { kind, arm: 0.8 },
        Transform::from_translation(pos.extend(3.0)),
        RigidBody::Dynamic,
        Collider::circle(m(0.35)),
        Sensor,
        Mass(0.2),
        AngularInertia(0.05),
        LinearVelocity(fling),
        LinearDamping(4.0),
        AngularVelocity(fling.length() * 0.05),
        CollisionLayers::NONE,
    ));
}

pub struct PickupsPlugin;

impl Plugin for PickupsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Pack>()
            .add_systems(FixedUpdate, collect_pickups);
    }
}

fn collect_pickups(
    mut commands: Commands,
    time: Res<Time>,
    mut pack: ResMut<Pack>,
    player: Single<&Transform, With<Player>>,
    mut pickups: Query<
        (Entity, &mut ModulePickup, &Transform, &mut LinearVelocity),
        Without<Player>,
    >,
) {
    let p = player.translation.truncate();
    let dt = time.delta_secs();
    for (e, mut pickup, tf, mut vel) in &mut pickups {
        pickup.arm -= dt;
        if pickup.arm > 0.0 {
            continue;
        }
        let pos = tf.translation.truncate();
        let d = pos.distance(p);
        if d < m(1.4) {
            pack.add_module(pickup.kind);
            commands.spawn(Floater::bundle(
                pos,
                format!("+ {}", pickup.kind.name()),
                Color::srgb(1.0, 0.9, 0.5),
            ));
            commands.entity(e).despawn();
        } else if d < m(6.0) {
            // Magnet toward the player.
            vel.0 = (p - pos).normalize_or_zero() * m(14.0);
        }
    }
}
