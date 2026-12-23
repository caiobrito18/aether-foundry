//! Lifecycle animation: things pop in when they appear, topple when they die,
//! trees fall when felled and grow back, machines spin up and kick.
//!
//! Gameplay despawns a dead enemy at once; an observer on `Remove<Enemy>`
//! leaves behind a logic-free *ghost* painted like it, which falls over,
//! thuds, and sinks away. Felled trees get the same treatment. All motion
//! goes on the painted pose group (see `paint::root`).

use aether_foundry::core::bestiary::EnemyKind;
use aether_foundry::core::economy::NodeKind;
use bevy::prelude::*;

use super::Fx;
use super::paint::{Art, MatCache, Painted, Painter, pal};
use super::units::{paint_enemy, paint_node};
use crate::combat::AutomatedExtractor;
use crate::view::{Pulse, ViewBasis};
use crate::world::player::Player;
use crate::world::{MainCamera, ResourceNode};
use crate::m;

/// Scale-in with overshoot (seconds elapsed).
#[derive(Component, Default)]
pub struct Appear(pub f32);

const APPEAR_SECS: f32 = 0.38;

/// A dying ghost: topples (`dir` = +1 falls right on screen), lands, sinks.
#[derive(Component)]
pub struct Corpse {
    t: f32,
    dir: f32,
    fall: f32,
    landed: bool,
    heavy: bool,
    /// Leaf burst on landing (trees).
    leaves: bool,
}

/// Remembers whether a node was depleted, to catch the transitions.
#[derive(Component)]
pub struct NodeLook(bool);

/// An extractor rotor: spins up as the cycle charges, kicks when it fires.
#[derive(Component)]
pub struct Rotor {
    pub owner: Entity,
    pub last: f32,
}

/// Ghosts only spawn near the camera (culled roamers die off-screen).
const GHOST_RANGE: f32 = 80.0;

fn ease_out_back(x: f32) -> f32 {
    let c1 = 1.9;
    let c3 = c1 + 1.0;
    1.0 + c3 * (x - 1.0).powi(3) + c1 * (x - 1.0).powi(2)
}

pub fn appears(
    mut commands: Commands,
    time: Res<Time>,
    mut q: Query<(Entity, &mut Appear, Option<&Painted>)>,
    mut poses: Query<&mut Transform>,
) {
    for (e, mut a, painted) in &mut q {
        let Some(pt) = painted else { continue };
        a.0 += time.delta_secs();
        let k = (a.0 / APPEAR_SECS).min(1.0);
        let s = ease_out_back(k).max(0.0);
        if let Ok(mut tf) = poses.get_mut(pt.pose) {
            // Grow taller slightly later than wider: a springy "boing".
            tf.scale = Vec3::new(s, ease_out_back((k * 1.15 - 0.15).max(0.0)).max(0.02), 1.0);
        }
        if k >= 1.0 {
            commands.entity(e).remove::<Appear>();
        }
    }
}

/// Leave a toppling ghost where a nearby enemy died.
pub fn on_enemy_removed(
    ev: On<Remove<crate::world::enemy::Enemy>>,
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    mut cache: ResMut<MatCache>,
    basis: Res<ViewBasis>,
    enemies: Query<(&crate::world::enemy::Enemy, &Transform)>,
    cam: Query<&Transform, With<MainCamera>>,
    player: Query<&Transform, With<Player>>,
) {
    let Ok((enemy, tf)) = enemies.get(ev.entity) else {
        return;
    };
    // Sappers vanish in their own explosion.
    if enemy.kind == EnemyKind::VolatileSapper {
        return;
    }
    let pos = tf.translation.truncate();
    let Ok(cam) = cam.single() else { return };
    if pos.distance(cam.translation.truncate()) > m(GHOST_RANGE) {
        return;
    }
    let from = player.single().map_or(cam.translation.truncate(), |p| p.translation.truncate());
    let dir = basis.world_to_screen(pos - from).x.signum();
    let ghost = commands
        .spawn((
            Transform::from_translation(tf.translation),
            Visibility::default(),
            Corpse {
                t: 0.0,
                dir: if dir == 0.0 { 1.0 } else { dir },
                fall: if enemy.kind == EnemyKind::SwarmMite { 0.2 } else { 0.42 },
                landed: false,
                heavy: matches!(enemy.kind, EnemyKind::ScrapGolem | EnemyKind::ShieldWarden),
                leaves: false,
            },
        ))
        .id();
    let mut p = Painter::new(&art, &mut mats, &mut cache);
    paint_enemy(&mut commands, &mut p, ghost, tf.translation.z, enemy.kind, false);
}

pub fn corpses(
    mut commands: Commands,
    time: Res<Time>,
    basis: Res<ViewBasis>,
    mut q: Query<(Entity, &mut Corpse, &Transform, Option<&Painted>)>,
    mut poses: Query<&mut Transform, Without<Corpse>>,
    mut fx: MessageWriter<Fx>,
) {
    let dt = time.delta_secs();
    for (e, mut c, tf, painted) in &mut q {
        let Some(pt) = painted else { continue };
        c.t += dt;
        let pos = tf.translation.truncate();
        let fallen = 1.45;
        // Fall (accelerating), a small bounce, then sink into the ground.
        let (tilt, sink) = if c.t < c.fall {
            let k = c.t / c.fall;
            (fallen * k * k, 1.0)
        } else {
            if !c.landed {
                c.landed = true;
                fx.write(Fx::Footstep { pos, heavy: c.heavy });
                if c.leaves {
                    let side = basis.screen_to_world(Vec2::new(c.dir * m(4.5), m(0.5)));
                    fx.write(Fx::Burst {
                        pos: pos + side,
                        color: pal::CROWN,
                    });
                    fx.write(Fx::Burst {
                        pos: pos + side * 0.6,
                        color: pal::CANOPY,
                    });
                }
            }
            let after = c.t - c.fall;
            let bounce = (after * 18.0).sin() * 0.08 * (-after * 7.0).exp();
            let sink = 1.0 - ((after - 0.45) / 0.5).clamp(0.0, 1.0);
            (fallen - bounce.abs(), sink)
        };
        if let Ok(mut ptf) = poses.get_mut(pt.pose) {
            ptf.rotation = Quat::from_rotation_z(-c.dir * tilt);
            ptf.scale = Vec3::new(sink.max(0.01), sink.max(0.01), 1.0);
        }
        if c.t > c.fall + 1.0 {
            commands.entity(e).despawn();
        }
    }
}

/// Felled trees fall; anything that regrows pops back in.
pub fn node_transitions(
    mut commands: Commands,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    mut cache: ResMut<MatCache>,
    basis: Res<ViewBasis>,
    q: Query<(Entity, &ResourceNode, &Transform, Option<&NodeLook>), Changed<ResourceNode>>,
    cam: Single<&Transform, (With<MainCamera>, Without<ResourceNode>)>,
    player: Single<&Transform, (With<Player>, Without<ResourceNode>, Without<MainCamera>)>,
    mut fx: MessageWriter<Fx>,
) {
    let mut p = Painter::new(&art, &mut mats, &mut cache);
    for (e, node, tf, look) in &q {
        let depleted = node.depleted.is_some();
        let was = look.is_some_and(|l| l.0);
        if look.is_none() || was != depleted {
            commands.entity(e).insert(NodeLook(depleted));
        }
        if look.is_none() || was == depleted {
            continue;
        }
        let pos = tf.translation.truncate();
        if !depleted {
            commands.entity(e).insert(Appear::default());
            continue;
        }
        if pos.distance(cam.translation.truncate()) > m(GHOST_RANGE) {
            continue;
        }
        match node.kind {
            NodeKind::TimberTree => {
                let dir = basis.world_to_screen(pos - player.translation.truncate()).x.signum();
                let ghost = commands
                    .spawn((
                        Transform::from_translation(tf.translation),
                        Visibility::default(),
                        Corpse {
                            t: 0.0,
                            dir: if dir == 0.0 { 1.0 } else { dir },
                            fall: 0.9,
                            landed: false,
                            heavy: true,
                            leaves: true,
                        },
                    ))
                    .id();
                paint_node(&mut commands, &mut p, ghost, tf.translation.z, node.kind, pos);
            }
            // Rock and crystal crumble into dust.
            _ => {
                fx.write(Fx::Footstep { pos, heavy: true });
            }
        }
    }
}

pub fn rotors(
    mut commands: Commands,
    time: Res<Time>,
    machines: Query<(&AutomatedExtractor, &Transform)>,
    mut q: Query<(&mut Rotor, &mut Transform), Without<AutomatedExtractor>>,
    mut fx: MessageWriter<Fx>,
) {
    let dt = time.delta_secs();
    for (mut r, mut tf) in &mut q {
        let Ok((x, mtf)) = machines.get(r.owner) else {
            // Contact-sheet / ghost rotors idle slowly.
            tf.rotate_z(1.5 * dt);
            continue;
        };
        let f = x.timer.fraction();
        // Spin up as the charge builds.
        tf.rotate_z((1.5 + 14.0 * f * f) * dt);
        if f + 0.5 < r.last {
            // Cycle fired: kick the machine and vent.
            commands.entity(r.owner).try_insert(Pulse(0.1));
            fx.write(Fx::Steam {
                pos: mtf.translation.truncate(),
            });
        }
        r.last = f;
    }
}
