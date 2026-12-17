//! Scrap-Golems (chase + melee slam) and Aether Resonance raids.

use aether_foundry::core::economy::{automation, golem as spec};
use aether_foundry::core::force::ForceVector;
use avian2d::prelude::*;
use bevy::prelude::*;

use super::player::{PLAYER_RADIUS_M, Player};
use crate::combat::{AutomatedExtractor, Hit, HitSource};
use crate::fx::{Floater, Fx};
use crate::{Layer, m};

pub const GOLEM_RADIUS_M: f32 = 1.8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GolemState {
    Idle,
    Chase,
    Windup,
    Recover,
}

#[derive(Component, Debug)]
pub struct Golem {
    pub state: GolemState,
    pub timer: f32,
    /// Raiders march on a machine instead of waiting for the player.
    pub target: Option<Entity>,
}

/// Accumulated Aether Resonance from automated machines.
#[derive(Resource, Default, Debug)]
pub struct Resonance {
    pub level: f32,
    /// The machine that resonated most recently: the raid's destination.
    pub source: Option<Entity>,
    pub raids: u32,
}

pub struct GolemPlugin;

impl Plugin for GolemPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Resonance>()
            .add_systems(Startup, spawn_roamers)
            .add_systems(FixedUpdate, (golem_ai, resonance_raids));
    }
}

pub fn spawn_golem(commands: &mut Commands, pos: Vec2, target: Option<Entity>) -> Entity {
    commands
        .spawn((
            Golem {
                state: GolemState::Idle,
                timer: 0.0,
                target,
            },
            spec::MATERIAL,
            Transform::from_translation(pos.extend(4.0)),
            RigidBody::Dynamic,
            Collider::circle(m(GOLEM_RADIUS_M)),
            LockedAxes::ROTATION_LOCKED,
            Mass(400.0),
            LinearDamping(3.0),
            CollisionLayers::new(
                Layer::Enemy,
                [
                    Layer::Player,
                    Layer::Enemy,
                    Layer::Node,
                    Layer::Structure,
                    Layer::Projectile,
                ],
            ),
        ))
        .id()
}

/// Hand-placed roaming golems out in the field, away from camp.
fn spawn_roamers(mut commands: Commands) {
    for (x, y) in [(95.0, 30.0), (70.0, -60.0), (-90.0, -70.0)] {
        spawn_golem(&mut commands, Vec2::new(m(x), m(y)), None);
    }
}

fn golem_ai(
    time: Res<Time>,
    mut player: Single<(&mut Player, &Transform, &mut LinearVelocity), Without<Golem>>,
    targets: Query<&Transform, (With<AutomatedExtractor>, Without<Golem>, Without<Player>)>,
    mut golems: Query<(Entity, &mut Golem, &Transform, &mut LinearVelocity), Without<Player>>,
    mut hits: MessageWriter<Hit>,
    mut fx: MessageWriter<Fx>,
) {
    let dt = time.delta_secs();
    let (ref mut p, ptf, ref mut pvel) = *player;
    let ppos = ptf.translation.truncate();

    for (ge, mut g, tf, mut v) in &mut golems {
        let pos = tf.translation.truncate();
        // A raider goes for its machine unless the player steps in close.
        let machine = g
            .target
            .and_then(|t| targets.get(t).ok().map(|tf| (t, tf.translation.truncate())));
        if g.target.is_some() && machine.is_none() {
            g.target = None; // machine destroyed: raiders turn on the player
        }
        let player_close = pos.distance(ppos) < m(12.0);
        let (goal, goal_entity, goal_radius) = match machine {
            Some((e, mpos)) if !player_close => (Some(mpos), Some(e), m(1.6)),
            _ if g.target.is_some() || pos.distance(ppos) < m(spec::AGGRO_M) => {
                (Some(ppos), None, m(PLAYER_RADIUS_M))
            }
            _ => (None, None, 0.0),
        };

        match g.state {
            GolemState::Idle | GolemState::Chase => {
                let Some(goal) = goal else {
                    g.state = GolemState::Idle;
                    v.0 = v.0.lerp(Vec2::ZERO, 0.2);
                    continue;
                };
                g.state = GolemState::Chase;
                let to = goal - pos;
                if to.length() <= m(GOLEM_RADIUS_M + spec::SLAM_RANGE_M * 0.6) + goal_radius {
                    g.state = GolemState::Windup;
                    g.timer = spec::SLAM_WINDUP;
                    v.0 = Vec2::ZERO;
                } else {
                    v.0 = v.0.lerp(to.normalize() * m(spec::SPEED_M), 0.15);
                }
            }
            GolemState::Windup => {
                v.0 = Vec2::ZERO;
                g.timer -= dt;
                if g.timer <= 0.0 {
                    // Slam: hits the player directly and machines through the shared hit path.
                    let reach = m(GOLEM_RADIUS_M + spec::SLAM_RANGE_M);
                    fx.write(Fx::Slam { pos });
                    if pos.distance(ppos) <= reach + m(PLAYER_RADIUS_M) {
                        p.hp -= spec::SLAM_DAMAGE;
                        pvel.0 += (ppos - pos).normalize_or_zero() * m(spec::SLAM_KNOCKBACK);
                        fx.write(Fx::PlayerHurt {
                            amount: spec::SLAM_DAMAGE,
                        });
                    }
                    if let (Some(e), Some(goal)) = (goal_entity, goal)
                        && pos.distance(goal) <= reach + m(1.6)
                    {
                        hits.write(Hit {
                            target: e,
                            force: ForceVector::new(0.0, 0.0, 0.0, spec::SLAM_DAMAGE),
                            pos: goal,
                            dir: (goal - pos).normalize_or_zero(),
                            knockback: 0.0,
                            source: HitSource::Golem(ge),
                        });
                    }
                    g.state = GolemState::Recover;
                    g.timer = spec::SLAM_COOLDOWN;
                }
            }
            GolemState::Recover => {
                v.0 = v.0.lerp(Vec2::ZERO, 0.2);
                g.timer -= dt;
                if g.timer <= 0.0 {
                    g.state = GolemState::Chase;
                }
            }
        }
    }
}

/// Resonance decays slowly; at the threshold, two golems march on the machine.
fn resonance_raids(
    mut commands: Commands,
    time: Res<Time>,
    mut res: ResMut<Resonance>,
    machines: Query<&Transform, With<AutomatedExtractor>>,
    raiders: Query<&Golem>,
) {
    res.level = (res.level - automation::RESONANCE_DECAY_PER_SEC * time.delta_secs()).max(0.0);
    if res.level < automation::RAID_THRESHOLD {
        return;
    }
    // One raid at a time.
    if raiders.iter().any(|g| g.target.is_some()) {
        return;
    }
    let Some((source, at)) = res.source.and_then(|s| {
        machines
            .get(s)
            .ok()
            .map(|tf| (s, tf.translation.truncate()))
    }) else {
        res.level = 0.0;
        return;
    };
    res.level = 0.0;
    res.raids += 1;
    // Approach from the side away from camp.
    let away = at.normalize_or(Vec2::X);
    for i in 0..automation::RAID_SIZE {
        let spread = Vec2::from_angle(0.5 * (i as f32 - 0.5)).rotate(away);
        spawn_golem(&mut commands, at + spread * m(30.0), Some(source));
    }
    commands.spawn(Floater::bundle(
        at,
        "RESONANCE RAID: golems inbound!".into(),
        Color::srgb(1.0, 0.3, 0.7),
    ));
}
