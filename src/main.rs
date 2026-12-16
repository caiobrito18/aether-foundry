//! Aether-Foundry — vertical slice.
//!
//! The rules live in the engine-agnostic `aether_core` crate; this binary is
//! the Bevy + avian2d presentation/interaction layer on top of it.

// Bevy systems routinely take many params and complex query types.
#![allow(clippy::type_complexity, clippy::too_many_arguments)]
// Release/dist builds are GUI apps: no console window behind the game.
// Debug builds keep the console for logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod combat;
mod editor;
mod enemy;
mod gfx;
mod hud;
mod items;
mod machines;
mod platform;
mod player;
mod smoke;
mod world;

use avian2d::prelude::*;
use bevy::prelude::*;

/// Collision layers shared by every module.
#[derive(PhysicsLayer, Clone, Copy, Debug, Default)]
pub enum Layer {
    #[default]
    Default,
    Player,
    Enemy,
    /// Terrain walls, resource nodes, base walls.
    World,
    /// Player-fired projectiles.
    Projectile,
    /// Loose items on the ground.
    Pickup,
}

/// Ordering of gameplay systems inside `Update`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum GameSet {
    Input,
    Simulate,
    Resolve,
    Present,
}

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Aether-Foundry".into(),
                    resolution: (1600, 900).into(),
                    ..default()
                }),
                ..default()
            }),
            PhysicsPlugins::default().with_length_unit(32.0),
        ))
        .insert_resource(Gravity::ZERO)
        .insert_resource(ClearColor(Color::srgb(0.03, 0.035, 0.03)))
        .configure_sets(
            Update,
            (GameSet::Input, GameSet::Simulate, GameSet::Resolve, GameSet::Present).chain(),
        )
        .add_plugins((
            world::WorldPlugin,
            items::ItemsPlugin,
            machines::MachinesPlugin,
            player::PlayerPlugin,
            combat::CombatPlugin,
            enemy::EnemyPlugin,
            editor::EditorPlugin,
            hud::HudPlugin,
            gfx::GfxPlugin,
            smoke::SmokePlugin,
            platform::PlatformPlugin,
        ))
        .run();
}
