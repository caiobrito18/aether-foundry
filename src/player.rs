//! Player body, movement, aim, carried frames, trauma, med-bay.

use aether_core::frame::{Chassis, Trauma, frames};
use aether_core::grid::presets;
use avian2d::prelude::*;
use bevy::prelude::*;

use crate::world::{MainCamera, MedBay, spawn_floater};
use crate::{GameSet, Layer};

pub const PLAYER_RADIUS: f32 = 14.0;
const MOVE_SPEED: f32 = 230.0;

#[derive(Component)]
pub struct Player {
    pub hp: f32,
    pub max_hp: f32,
    pub trauma: Trauma,
    /// Unit vector toward the cursor (world space).
    pub aim: Vec2,
    pub cursor_world: Vec2,
    pub fire_cooldown: f32,
}

/// Frames the player is carrying. Every one is a full chassis with its own wiring.
#[derive(Resource)]
pub struct Loadout {
    pub frames: Vec<Chassis>,
    pub active: usize,
}

impl Loadout {
    pub fn active(&self) -> Option<&Chassis> {
        self.frames.get(self.active)
    }
    pub fn active_mut(&mut self) -> Option<&mut Chassis> {
        self.frames.get_mut(self.active)
    }
    pub fn add(&mut self, c: Chassis) {
        self.frames.push(c);
        if self.frames.len() == 1 {
            self.active = 0;
        }
    }
    pub fn remove_active(&mut self) -> Option<Chassis> {
        if self.active >= self.frames.len() {
            return None;
        }
        let c = self.frames.remove(self.active);
        self.active = self.active.min(self.frames.len().saturating_sub(1));
        Some(c)
    }
    pub fn cycle(&mut self, step: isize) {
        let n = self.frames.len() as isize;
        if n > 0 {
            self.active = (self.active as isize + step).rem_euclid(n) as usize;
        }
    }
}

pub struct PlayerPlugin;

impl Plugin for PlayerPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Loadout {
            frames: vec![
                Chassis::new(frames::REGULATED_3X3, presets::starter_dual()),
                Chassis::crude_pipe(),
                Chassis::empty(frames::VOLATILE_3X3),
            ],
            active: 0,
        })
        .add_systems(Startup, spawn_player)
        .add_systems(
            Update,
            (aim, movement, switch_frames).in_set(GameSet::Input),
        )
        .add_systems(Update, (tick_frames, med_bay, player_death).in_set(GameSet::Simulate));
    }
}

fn spawn_player(mut commands: Commands) {
    commands.spawn((
        Player {
            hp: 100.0,
            max_hp: 100.0,
            trauma: Trauma::default(),
            aim: Vec2::X,
            cursor_world: Vec2::X * 100.0,
            fire_cooldown: 0.0,
        },
        Transform::from_xyz(0.0, -40.0, 5.0),
        RigidBody::Dynamic,
        Collider::circle(PLAYER_RADIUS),
        LockedAxes::ROTATION_LOCKED,
        // Heavy relative to enemies so chasers can't bulldoze the player around.
        Mass(4000.0),
        LinearDamping(0.0),
        CollisionLayers::new(Layer::Player, [Layer::World, Layer::Enemy]),
    ));
}

fn aim(
    window: Single<&Window>,
    camera: Single<(&Camera, &GlobalTransform), With<MainCamera>>,
    mut player: Single<(&mut Player, &Transform)>,
) {
    let (camera, cam_tf) = *camera;
    let (ref mut p, tf) = *player;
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

fn movement(
    keys: Res<ButtonInput<KeyCode>>,
    mut player: Single<(&Player, &mut LinearVelocity)>,
) {
    let (p, ref mut vel) = *player;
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
    let target = dir.normalize_or_zero() * MOVE_SPEED * p.trauma.move_speed_mult();
    // Snappy but not instant, so knockback impulses still read.
    vel.0 = vel.0.lerp(target, 0.25);
}

fn switch_frames(keys: Res<ButtonInput<KeyCode>>, mut loadout: ResMut<Loadout>) {
    if keys.just_pressed(KeyCode::KeyQ) {
        loadout.cycle(-1);
    }
    if keys.just_pressed(KeyCode::KeyE) {
        loadout.cycle(1);
    }
}

fn tick_frames(time: Res<Time>, mut loadout: ResMut<Loadout>, mut player: Single<&mut Player>) {
    let dt = time.delta_secs();
    // All carried frames vent, not just the one in hand.
    for c in &mut loadout.frames {
        c.tick(dt);
    }
    player.fire_cooldown = (player.fire_cooldown - dt).max(0.0);
}

fn med_bay(
    mut commands: Commands,
    time: Res<Time>,
    mut player: Single<(&mut Player, &Transform)>,
    bays: Query<&Transform, (With<MedBay>, Without<Player>)>,
) {
    let (ref mut p, tf) = *player;
    let pos = tf.translation.truncate();
    if bays.iter().any(|b| b.translation.truncate().distance(pos) < 40.0) {
        p.hp = (p.hp + 25.0 * time.delta_secs()).min(p.max_hp);
        if p.trauma.stacks > 0 {
            p.trauma.treat();
            spawn_floater(&mut commands, pos, "Trauma treated".into(), Color::srgb(0.4, 1.0, 0.6));
        }
    }
}

fn player_death(
    mut commands: Commands,
    mut player: Single<(&mut Player, &mut Transform, &mut LinearVelocity)>,
) {
    let (ref mut p, ref mut tf, ref mut vel) = *player;
    if p.hp <= 0.0 {
        p.hp = p.max_hp * 0.5;
        tf.translation = Vec3::new(0.0, -40.0, tf.translation.z);
        vel.0 = Vec2::ZERO;
        spawn_floater(&mut commands, Vec2::new(0.0, -40.0), "You collapsed - dragged back to base".into(), Color::srgb(1.0, 0.4, 0.4));
    }
}
