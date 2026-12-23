//! Hostiles (all five archetypes) and Aether Resonance raids.
//!
//! Every enemy is one `Enemy` component plus its kind's `EnemySpec` from the
//! pure bestiary. Damage *to* enemies always goes through the shared hit
//! resolver; damage *from* enemies hits the player directly or machines via
//! `Hit` (so machines obey their material like everything else).

use aether_foundry::core::bestiary::{
    EnemyKind, STALKER_BOLT_DAMAGE, STALKER_BOLT_SPEED_M, STALKER_PREFERRED_M, WARDEN_ARMOR,
    raid_wave,
};
use aether_foundry::core::economy::automation;
use aether_foundry::core::force::ForceVector;
use avian2d::prelude::*;
use bevy::prelude::*;

use super::player::{PLAYER_RADIUS_M, Player};
use crate::combat::{AutomatedExtractor, Hit, HitKind, HitSource};
use crate::fx::{Floater, Fx};
use crate::{GameSet, Layer, m};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnemyState {
    Idle,
    Chase,
    Windup,
    Recover,
}

#[derive(Component, Debug)]
pub struct Enemy {
    pub kind: EnemyKind,
    pub state: EnemyState,
    pub timer: f32,
    /// Raiders march on a machine instead of waiting for the player.
    pub target: Option<Entity>,
    /// Unit facing on the plane (the Warden's shield points this way).
    pub facing: Vec2,
    /// Per-enemy flanking offset (mites circle in from different angles).
    pub strafe: f32,
}

/// A Resonance Stalker's ranged bolt.
#[derive(Component, Debug)]
pub struct EnemyBolt {
    pub life: f32,
    pub damage: f32,
}

/// Accumulated Aether Resonance from automated machines.
#[derive(Resource, Default, Debug)]
pub struct Resonance {
    pub level: f32,
    /// The machine that resonated most recently: the raid's destination.
    pub source: Option<Entity>,
    pub raids: u32,
}

pub struct EnemyPlugin;

impl Plugin for EnemyPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Resonance>()
            .add_systems(Startup, spawn_roamers)
            .add_systems(FixedUpdate, (enemy_ai, resonance_raids, bolt_life))
            .add_systems(Update, bolt_hits.in_set(GameSet::Resolve));
    }
}

pub fn spawn_enemy(
    commands: &mut Commands,
    kind: EnemyKind,
    pos: Vec2,
    target: Option<Entity>,
) -> Entity {
    let spec = kind.spec();
    let strafe = ((pos.x * 0.37 + pos.y * 0.91).sin() * 0.9).clamp(-0.9, 0.9);
    commands
        .spawn((
            Enemy {
                kind,
                state: EnemyState::Idle,
                timer: 0.0,
                target,
                facing: Vec2::NEG_Y,
                strafe,
            },
            spec.material,
            Transform::from_translation(pos.extend(4.0)),
            RigidBody::Dynamic,
            Collider::circle(m(spec.radius_m)),
            LockedAxes::ROTATION_LOCKED,
            Mass(spec.mass),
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

/// Hand-placed roaming golems in the clearing's far field.
fn spawn_roamers(mut commands: Commands) {
    for (x, y) in aether_foundry::core::worldgen::origin::ROAMING_GOLEMS {
        spawn_enemy(
            &mut commands,
            EnemyKind::ScrapGolem,
            Vec2::new(m(x), m(y)),
            None,
        );
    }
}

fn spawn_bolt(commands: &mut Commands, from: Vec2, dir: Vec2) {
    commands.spawn((
        EnemyBolt {
            life: 2.0,
            damage: STALKER_BOLT_DAMAGE,
        },
        Transform::from_translation(from.extend(6.0)),
        RigidBody::Dynamic,
        Collider::circle(m(0.3)),
        Sensor,
        SweptCcd::default(),
        Mass(0.1),
        AngularInertia(0.01),
        LockedAxes::ROTATION_LOCKED,
        LinearVelocity(dir * m(STALKER_BOLT_SPEED_M)),
        CollisionEventsEnabled,
        CollisionLayers::new(Layer::EnemyProjectile, [Layer::Player, Layer::Node]),
        crate::fx::ProjectileLook(Color::srgb(0.85, 0.35, 1.0)),
    ));
}

fn enemy_ai(
    mut commands: Commands,
    time: Res<Time>,
    mut player: Single<(&mut Player, &Transform, &mut LinearVelocity), Without<Enemy>>,
    machines: Query<
        (Entity, &Transform),
        (With<AutomatedExtractor>, Without<Enemy>, Without<Player>),
    >,
    mut enemies: Query<(Entity, &mut Enemy, &Transform, &mut LinearVelocity), Without<Player>>,
    mut hits: MessageWriter<Hit>,
    mut fx: MessageWriter<Fx>,
) {
    let dt = time.delta_secs();
    let (ref mut p, ptf, ref mut pvel) = *player;
    let ppos = ptf.translation.truncate();

    for (ee, mut e, tf, mut v) in &mut enemies {
        let spec = e.kind.spec();
        let pos = tf.translation.truncate();
        let r = m(spec.radius_m);

        // Sappers hunt the nearest machine in range even without a raid.
        if e.kind == EnemyKind::VolatileSapper && e.target.is_none() {
            e.target = machines
                .iter()
                .filter(|(_, t)| t.translation.truncate().distance(pos) < m(60.0))
                .min_by(|a, b| {
                    a.1.translation
                        .truncate()
                        .distance(pos)
                        .total_cmp(&b.1.translation.truncate().distance(pos))
                })
                .map(|(me, _)| me);
        }
        let machine = e.target.and_then(|t| {
            machines
                .get(t)
                .ok()
                .map(|(me, tf)| (me, tf.translation.truncate()))
        });
        if e.target.is_some() && machine.is_none() {
            e.target = None; // machine destroyed: turn on the player
        }
        let player_close = pos.distance(ppos) < m(12.0) && e.kind != EnemyKind::VolatileSapper;
        let (goal, goal_entity, goal_radius) = match machine {
            Some((me, mpos)) if !player_close => (Some(mpos), Some(me), m(1.6)),
            _ if e.target.is_some() || pos.distance(ppos) < m(spec.aggro_m) => {
                (Some(ppos), None, m(PLAYER_RADIUS_M))
            }
            _ => (None, None, 0.0),
        };
        if let Some(g) = goal {
            // Wardens turn slowly toward what they guard against; others face their goal.
            let want = (g - pos).normalize_or(e.facing);
            let turn = if e.kind == EnemyKind::ShieldWarden {
                1.2 * dt
            } else {
                1.0
            };
            e.facing = e.facing.lerp(want, turn.min(1.0)).normalize_or(want);
        }

        // ---- Resonance Stalker: kite at range and shoot the player ----
        if e.kind == EnemyKind::ResonanceStalker {
            let d = pos.distance(ppos);
            let (near, far) = (m(STALKER_PREFERRED_M.0), m(STALKER_PREFERRED_M.1));
            let to = (ppos - pos).normalize_or_zero();
            let desired = if d > m(spec.aggro_m) && e.target.is_none() {
                Vec2::ZERO
            } else if d > far {
                to * m(spec.speed_m)
            } else if d < near {
                -to * m(spec.speed_m)
            } else {
                to.perp() * m(spec.speed_m) * 0.5 * e.strafe.signum()
            };
            v.0 = v.0.lerp(desired, 0.12);
            e.state = if d <= m(spec.aggro_m) {
                EnemyState::Chase
            } else {
                EnemyState::Idle
            };
            e.timer -= dt;
            if e.state == EnemyState::Chase && e.timer <= 0.0 && d < far * 1.2 {
                spawn_bolt(&mut commands, pos + to * (r + m(0.6)), to);
                e.timer = spec.cooldown;
            }
            continue;
        }

        match e.state {
            EnemyState::Idle | EnemyState::Chase => {
                let Some(goal) = goal else {
                    e.state = EnemyState::Idle;
                    v.0 = v.0.lerp(Vec2::ZERO, 0.2);
                    continue;
                };
                e.state = EnemyState::Chase;
                let to = goal - pos;
                if to.length() <= r + m(spec.reach_m * 0.6) + goal_radius {
                    e.state = EnemyState::Windup;
                    e.timer = spec.windup;
                    v.0 = Vec2::ZERO;
                } else {
                    let mut dir = to.normalize();
                    // Mites flank: approach at an angle until close.
                    if e.kind == EnemyKind::SwarmMite && to.length() > m(5.0) {
                        dir = Vec2::from_angle(e.strafe).rotate(dir);
                    }
                    v.0 = v.0.lerp(dir * m(spec.speed_m), 0.15);
                }
            }
            EnemyState::Windup => {
                v.0 = Vec2::ZERO;
                e.timer -= dt;
                if e.timer > 0.0 {
                    continue;
                }
                if e.kind == EnemyKind::VolatileSapper {
                    // The fuse runs out: it destroys itself through the shared
                    // resolver, which turns its death into a blast.
                    hits.write(Hit {
                        kind: HitKind::Splash,
                        ..Hit::new(
                            ee,
                            ForceVector::new(0.0, 0.0, 0.0, 1.0e6),
                            pos,
                            Vec2::ZERO,
                            HitSource::Blast,
                        )
                    });
                    e.state = EnemyState::Recover;
                    e.timer = 10.0;
                    continue;
                }
                let reach = r + m(spec.reach_m);
                fx.write(Fx::Slam { pos });
                if pos.distance(ppos) <= reach + m(PLAYER_RADIUS_M) {
                    p.hp -= spec.damage;
                    pvel.0 += (ppos - pos).normalize_or_zero() * m(spec.knockback);
                    fx.write(Fx::PlayerHurt {
                        amount: spec.damage,
                    });
                }
                if let (Some(me), Some(goal)) = (goal_entity, goal)
                    && pos.distance(goal) <= reach + m(1.6)
                {
                    hits.write(Hit::new(
                        me,
                        ForceVector::new(0.0, 0.0, 0.0, spec.damage),
                        goal,
                        (goal - pos).normalize_or_zero(),
                        HitSource::Enemy(ee),
                    ));
                }
                e.state = EnemyState::Recover;
                e.timer = spec.cooldown;
            }
            EnemyState::Recover => {
                v.0 = v.0.lerp(Vec2::ZERO, 0.2);
                e.timer -= dt;
                if e.timer <= 0.0 {
                    e.state = EnemyState::Chase;
                }
            }
        }
    }
}

fn bolt_life(mut commands: Commands, time: Res<Time>, mut q: Query<(Entity, &mut EnemyBolt)>) {
    for (e, mut b) in &mut q {
        b.life -= time.delta_secs();
        if b.life <= 0.0 {
            commands.entity(e).despawn();
        }
    }
}

/// Stalker bolts hurt the player and stop on terrain.
fn bolt_hits(
    mut commands: Commands,
    mut events: MessageReader<CollisionStart>,
    bolts: Query<&EnemyBolt>,
    mut player: Single<(Entity, &mut Player)>,
    mut fx: MessageWriter<Fx>,
) {
    let (pe, ref mut p) = *player;
    for ev in events.read() {
        let (be, other) = if bolts.contains(ev.collider1) {
            (ev.collider1, ev.collider2)
        } else if bolts.contains(ev.collider2) {
            (ev.collider2, ev.collider1)
        } else {
            continue;
        };
        if other == pe
            && let Ok(b) = bolts.get(be)
        {
            p.hp -= b.damage;
            fx.write(Fx::PlayerHurt { amount: b.damage });
        }
        commands.entity(be).try_despawn();
    }
}

/// Resonance decays slowly; at the threshold a raid marches on the machine.
/// Waves escalate with every raid (see `bestiary::raid_wave`).
fn resonance_raids(
    mut commands: Commands,
    time: Res<Time>,
    mut res: ResMut<Resonance>,
    machines: Query<&Transform, With<AutomatedExtractor>>,
    raiders: Query<&Enemy>,
) {
    res.level = (res.level - automation::RESONANCE_DECAY_PER_SEC * time.delta_secs()).max(0.0);
    if res.level < automation::RAID_THRESHOLD {
        return;
    }
    if raiders
        .iter()
        .any(|g| g.target.is_some() && g.kind != EnemyKind::VolatileSapper)
    {
        return; // one raid at a time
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
    let wave = raid_wave(res.raids);
    res.level = 0.0;
    res.raids += 1;
    let away = at.normalize_or(Vec2::X);
    for (i, kind) in wave.iter().enumerate() {
        let spread = Vec2::from_angle(0.35 * (i as f32 - wave.len() as f32 / 2.0)).rotate(away);
        spawn_enemy(
            &mut commands,
            *kind,
            at + spread * m(30.0 + (i % 3) as f32 * 2.5),
            Some(source),
        );
    }
    commands.spawn(Floater::bundle(
        at,
        format!(
            "RESONANCE RAID #{}: {} hostiles inbound!",
            res.raids,
            wave.len()
        ),
        Color::srgb(1.0, 0.3, 0.7),
    ));
}

/// Warden front plate (used by the hit resolver).
pub fn warden_armor(facing: Vec2, incoming: Vec2) -> f32 {
    WARDEN_ARMOR.armor_against((facing.x, facing.y), (incoming.x, incoming.y))
}
