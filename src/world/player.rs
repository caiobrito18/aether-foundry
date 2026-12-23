//! Player body: WASD movement, mouse aim, equipped frame, beacon healing, respawn.

use aether_foundry::core::economy::PLAYER_MAX_HP;
use avian2d::prelude::*;
use bevy::prelude::*;

use super::{BEACON_HEAL_PER_SEC, BEACON_HEAL_RADIUS_M, CampBeacon, MainCamera};
use crate::combat::Carried;
use crate::fx::Floater;
use crate::{GameSet, Layer, m};

pub const PLAYER_RADIUS_M: f32 = 0.9;
const MOVE_SPEED_M: f32 = 9.0;

#[derive(Component, Debug)]
pub struct Player {
    pub hp: f32,
    /// Unit vector toward the cursor.
    pub aim: Vec2,
    pub cursor_world: Vec2,
    /// Seconds until the trigger / fist is ready again.
    pub cooldown: f32,
    /// The carried frame in hand (`None` = bare hands).
    pub equipped: Option<Entity>,
}

pub struct PlayerPlugin;

impl Plugin for PlayerPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_player)
            .add_systems(Update, (aim, cycle_equipped).in_set(GameSet::Input))
            .add_systems(
                FixedUpdate,
                (movement, beacon_heal, respawn_on_death, tick_cooldown),
            );
    }
}

fn spawn_player(mut commands: Commands) {
    commands.spawn((
        Player {
            hp: PLAYER_MAX_HP,
            aim: Vec2::X,
            cursor_world: Vec2::X * m(5.0),
            cooldown: 0.0,
            equipped: None,
        },
        Transform::from_xyz(m(0.0), m(-4.0), 5.0),
        RigidBody::Dynamic,
        Collider::circle(m(PLAYER_RADIUS_M)),
        LockedAxes::ROTATION_LOCKED,
        // Heavy relative to golems' shove, light enough for blast knockback to read.
        Mass(80.0),
        CollisionLayers::new(
            Layer::Player,
            [
                Layer::Node,
                Layer::Enemy,
                Layer::Structure,
                Layer::EnemyProjectile,
            ],
        ),
    ));
}

fn aim(
    touch: Res<crate::ui::touch::TouchIntent>,
    scripted: Option<Res<crate::smoke::Scripted>>,
    window: Single<&Window>,
    camera: Single<(&Camera, &GlobalTransform), With<MainCamera>>,
    mut player: Single<(&mut Player, &Transform)>,
) {
    if scripted.is_some() {
        return; // the smoke script steers aim directly
    }
    let (camera, cam_tf) = *camera;
    let (ref mut p, tf) = *player;
    if touch.active {
        // The aim stick steers; released, the last aim holds.
        if let Some(dir) = touch.aim_world {
            p.aim = dir;
            p.cursor_world = tf.translation.truncate() + dir * m(6.0);
        }
        return;
    }
    if let Some(cursor) = window.cursor_position()
        && let Ok(world) = camera.viewport_to_world_2d(cam_tf, cursor)
    {
        p.cursor_world = world;
        let d = world - tf.translation.truncate();
        if d.length_squared() > 1.0 {
            p.aim = d.normalize();
        }
    }
}

/// Q cycles through carried frames (and bare hands).
fn cycle_equipped(
    keys: Res<ButtonInput<KeyCode>>,
    mut player: Single<&mut Player>,
    carried: Query<Entity, With<Carried>>,
) {
    if keys.just_pressed(KeyCode::KeyQ) {
        equip_next(&mut player, carried.iter());
    }
}

/// Equip the next carried frame; after the last one, go bare-handed.
pub fn equip_next(player: &mut Player, carried: impl Iterator<Item = Entity>) {
    let mut frames: Vec<Entity> = carried.collect();
    frames.sort();
    player.equipped = match player
        .equipped
        .and_then(|e| frames.iter().position(|&f| f == e))
    {
        Some(i) if i + 1 < frames.len() => Some(frames[i + 1]),
        Some(_) => None,
        None => frames.first().copied(),
    };
}

fn movement(
    keys: Res<ButtonInput<KeyCode>>,
    touch: Res<crate::ui::touch::TouchIntent>,
    basis: Res<crate::view::ViewBasis>,
    mut q: Single<&mut LinearVelocity, With<Player>>,
) {
    let mut dir = Vec2::ZERO;
    if keys.pressed(KeyCode::KeyW) {
        dir.y += 1.0;
    }
    if keys.pressed(KeyCode::KeyS) {
        dir.y -= 1.0;
    }
    if keys.pressed(KeyCode::KeyA) {
        dir.x -= 1.0;
    }
    if keys.pressed(KeyCode::KeyD) {
        dir.x += 1.0;
    }
    // WASD is screen-relative: W walks up the screen in either view. The
    // touch stick is analog (partial push = slower walk).
    let stick = touch.moving;
    let target = if stick.length_squared() > 0.0025 {
        basis.screen_to_world(stick).normalize_or_zero() * stick.length().min(1.0) * m(MOVE_SPEED_M)
    } else {
        basis.screen_to_world(dir).normalize_or_zero() * m(MOVE_SPEED_M)
    };
    // Ease toward the target so knockback impulses still carry.
    q.0 = q.0.lerp(target, 0.2);
}

fn tick_cooldown(time: Res<Time>, mut player: Single<&mut Player>) {
    player.cooldown = (player.cooldown - time.delta_secs()).max(0.0);
}

fn beacon_heal(
    time: Res<Time>,
    mut player: Single<(&mut Player, &Transform)>,
    beacon: Single<&Transform, (With<CampBeacon>, Without<Player>)>,
) {
    let (ref mut p, tf) = *player;
    if tf
        .translation
        .truncate()
        .distance(beacon.translation.truncate())
        < m(BEACON_HEAL_RADIUS_M)
    {
        p.hp = (p.hp + BEACON_HEAL_PER_SEC * time.delta_secs()).min(PLAYER_MAX_HP);
    }
}

/// Death costs time, never progress: back to camp at full health, gear intact.
fn respawn_on_death(
    mut commands: Commands,
    mut player: Single<(&mut Player, &mut Transform, &mut LinearVelocity)>,
) {
    let (ref mut p, ref mut tf, ref mut v) = *player;
    if p.hp > 0.0 {
        return;
    }
    p.hp = PLAYER_MAX_HP;
    tf.translation = Vec3::new(m(0.0), m(-4.0), tf.translation.z);
    v.0 = Vec2::ZERO;
    commands.spawn(Floater::bundle(
        tf.translation.truncate(),
        "Knocked out - back at camp".into(),
        Color::srgb(1.0, 0.4, 0.4),
    ));
}
