//! Hostiles, ambient spawns, and Aether Resonance raids (GDD §5).

use aether_core::force::materials;
use aether_core::grid::{CoreKind, EmitterKind, Modifier, TileKind};
use avian2d::prelude::*;
use bevy::prelude::*;

use crate::combat::Health;
use crate::items::{Item, Raw};
use crate::machines::Machine;
use crate::player::{PLAYER_RADIUS, Player};
use crate::world::{BASE_RADIUS, WORLD_HALF, WorldRng, spawn_floater};
use crate::{GameSet, Layer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnemyKind {
    /// Fast, fragile scrap drone.
    Drone,
    /// Slow armored exoskeleton — weak hits deflect, thermal strips it.
    Crawler,
}

#[derive(Component)]
pub struct Enemy {
    pub kind: EnemyKind,
    pub speed: f32,
    pub contact_damage: f32,
    pub radius: f32,
    pub cooldown: f32,
    /// Raiders head for a resonating machine instead of the player.
    pub target: Option<Entity>,
}

impl Enemy {
    /// Stripping dead drones is a bare-handed scrap source (GDD §5, stage 1).
    pub fn loot(&self, rng: &mut WorldRng) -> Vec<Item> {
        let mut out = vec![Item::Raw(Raw::Scrap, if self.kind == EnemyKind::Crawler { 4 } else { 2 })];
        let roll = rng.0.next_f32();
        let part_chance = if self.kind == EnemyKind::Crawler { 0.6 } else { 0.18 };
        if roll < part_chance {
            const TABLE: [TileKind; 8] = [
                TileKind::Core(CoreKind::Scrap),
                TileKind::Modifier(Modifier::KineticAmp),
                TileKind::Modifier(Modifier::ThermalValve),
                TileKind::Modifier(Modifier::Conduit),
                TileKind::Modifier(Modifier::SeveringEdge),
                TileKind::Splitter,
                TileKind::Emitter(EmitterKind::Bolt),
                TileKind::Emitter(EmitterKind::Ram),
            ];
            let i = (rng.0.next_u64() % TABLE.len() as u64) as usize;
            out.push(Item::Part(TABLE[i]));
        }
        out
    }
}

/// Measurable Aether Resonance. High-pressure firing raises it; at the
/// threshold a raid converges on the player.
#[derive(Resource, Default)]
pub struct Resonance(pub f32);

pub const RAID_THRESHOLD: f32 = 100.0;

#[derive(Resource)]
struct AmbientTimer(Timer);

pub struct EnemyPlugin;

impl Plugin for EnemyPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Resonance>()
            .insert_resource(AmbientTimer(Timer::from_seconds(10.0, TimerMode::Repeating)))
            .add_systems(
                Update,
                (enemy_ai, contact_damage, ambient_spawns, resonance_raids).in_set(GameSet::Simulate),
            );
    }
}

pub fn spawn_enemy(commands: &mut Commands, kind: EnemyKind, pos: Vec2) {
    spawn_raider(commands, kind, pos, None);
}

pub fn spawn_raider(commands: &mut Commands, kind: EnemyKind, pos: Vec2, target: Option<Entity>) {
    let (hp, material, speed, dmg, radius, _color) = match kind {
        EnemyKind::Drone => (30.0, materials::DRONE_SHELL, 150.0, 8.0, 12.0, Color::srgb(0.85, 0.25, 0.25)),
        EnemyKind::Crawler => (90.0, materials::EXOSKELETON, 85.0, 18.0, 18.0, Color::srgb(0.45, 0.25, 0.55)),
    };
    commands.spawn((
        Enemy { kind, speed, contact_damage: dmg, radius, cooldown: 0.0, target },
        Health::new(hp, material),
        Transform::from_translation(pos.extend(4.0)),
        RigidBody::Dynamic,
        Collider::circle(radius),
        LockedAxes::ROTATION_LOCKED,
        LinearDamping(2.0),
        CollisionLayers::new(Layer::Enemy, [Layer::World, Layer::Player, Layer::Enemy, Layer::Projectile]),
    ));
}

fn enemy_ai(
    player: Single<&Transform, With<Player>>,
    machines: Query<&Transform, (With<Machine>, Without<Player>, Without<Enemy>)>,
    mut q: Query<(&Enemy, &Transform, &mut LinearVelocity), Without<Player>>,
) {
    let ppos = player.translation.truncate();
    for (e, tf, mut v) in &mut q {
        let pos = tf.translation.truncate();
        // Raiders go for their machine unless the player gets in the way.
        let goal = match e.target.and_then(|t| machines.get(t).ok()) {
            Some(mtf) if pos.distance(ppos) > 220.0 => mtf.translation.truncate(),
            _ => ppos,
        };
        let to = goal - pos;
        let chasing = e.target.is_some() || to.length() < 650.0;
        let desired = if chasing { to.normalize_or_zero() * e.speed } else { Vec2::ZERO };
        // Gentle steering so knockback impulses still carry.
        v.0 = v.0.lerp(desired, 0.06);
    }
}

fn contact_damage(
    mut commands: Commands,
    time: Res<Time>,
    mut player: Single<(&mut Player, &Transform)>,
    mut q: Query<(&mut Enemy, &Transform), Without<Player>>,
    mut machines: Query<(&Transform, &mut Health), (With<Machine>, Without<Enemy>, Without<Player>)>,
) {
    let (ref mut p, ptf) = *player;
    let ppos = ptf.translation.truncate();
    for (mut e, tf) in &mut q {
        e.cooldown = (e.cooldown - time.delta_secs()).max(0.0);
        if e.cooldown > 0.0 {
            continue;
        }
        let pos = tf.translation.truncate();
        if pos.distance(ppos) < e.radius + PLAYER_RADIUS + 4.0 {
            p.hp -= e.contact_damage;
            e.cooldown = 0.8;
            spawn_floater(&mut commands, ppos, format!("-{:.0}", e.contact_damage), Color::srgb(1.0, 0.3, 0.3));
        } else if let Some((mtf, mut h)) = e.target.and_then(|t| machines.get_mut(t).ok())
            && pos.distance(mtf.translation.truncate()) < e.radius + 32.0
        {
            h.hp -= e.contact_damage;
            e.cooldown = 0.8;
            spawn_floater(&mut commands, mtf.translation.truncate(), format!("-{:.0}", e.contact_damage), Color::srgb(1.0, 0.5, 0.3));
        }
    }
}

fn spawn_point_near(rng: &mut WorldRng, center: Vec2, min: f32, max: f32) -> Vec2 {
    for _ in 0..32 {
        let p = center + Vec2::from_angle(rng.range(0.0, std::f32::consts::TAU)) * rng.range(min, max);
        if p.length() > BASE_RADIUS + 80.0 && p.abs().max_element() < WORLD_HALF - 60.0 {
            return p;
        }
    }
    Vec2::new(WORLD_HALF - 200.0, WORLD_HALF - 200.0)
}

fn ambient_spawns(
    mut commands: Commands,
    time: Res<Time>,
    mut timer: ResMut<AmbientTimer>,
    mut rng: ResMut<WorldRng>,
    player: Single<&Transform, With<Player>>,
    enemies: Query<(), With<Enemy>>,
) {
    if !timer.0.tick(time.delta()).just_finished() || enemies.iter().count() >= 14 {
        return;
    }
    let p = player.translation.truncate();
    let pos = spawn_point_near(&mut rng, p, 700.0, 1000.0);
    // Deeper into the wilds (far from base) → armored crawlers.
    let kind = if pos.length() > 1200.0 && rng.0.next_f32() < 0.4 { EnemyKind::Crawler } else { EnemyKind::Drone };
    spawn_enemy(&mut commands, kind, pos);
}

fn resonance_raids(
    mut commands: Commands,
    time: Res<Time>,
    mut resonance: ResMut<Resonance>,
    mut rng: ResMut<WorldRng>,
    player: Single<&Transform, With<Player>>,
    machines: Query<(Entity, &Machine, &Transform)>,
) {
    resonance.0 = (resonance.0 - 1.5 * time.delta_secs()).max(0.0);
    if resonance.0 < RAID_THRESHOLD {
        return;
    }
    resonance.0 = 0.0;
    // Raids converge on the loudest machine; with no factory, on the player.
    let hottest = machines
        .iter()
        .filter(|(_, m, _)| m.heat > 15.0)
        .max_by(|a, b| a.1.heat.total_cmp(&b.1.heat));
    let (center, target, label) = match hottest {
        Some((e, m, tf)) => (tf.translation.truncate(), Some(e), format!("RESONANCE RAID ON {}", m.kind.name().to_uppercase())),
        None => (player.translation.truncate(), None, "RESONANCE RAID INCOMING".to_string()),
    };
    spawn_floater(&mut commands, player.translation.truncate(), label, Color::srgb(1.0, 0.2, 0.6));
    for i in 0..6 {
        let pos = spawn_point_near(&mut rng, center, 550.0, 750.0);
        let kind = if i % 3 == 0 { EnemyKind::Crawler } else { EnemyKind::Drone };
        spawn_raider(&mut commands, kind, pos, target);
    }
}
