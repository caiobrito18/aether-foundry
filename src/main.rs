//! Aether-Foundry MVP vertical slice.
//!
//! Rules live in the pure `aether_foundry::core` library. This binary wires them
//! into Bevy + avian2d:
//! * `world`  - the clearing, nodes, player, golems, pickups, resonance raids
//! * `combat` - tools, compile-on-edit, the shared `FireTool` pipeline, hits, detonation
//! * `ui`     - the live (non-pausing) grid workbench and telemetry HUD
//! * `fx`     - procedural visuals and feedback
//! * `view`   - isometric 2.5D projection (F1 toggles top-down)
//!
//! Schedules: physics, AI, extractors and timers run in `FixedUpdate`; input,
//! compile, firing, UI and visual feedback run in `Update`.

// Bevy systems routinely take many params and complex query types.
#![allow(clippy::type_complexity, clippy::too_many_arguments)]
// Release/dist builds are GUI apps: no console window behind the game.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod combat;
mod fx;
mod platform;
mod smoke;
mod ui;
mod view;
mod world;

use avian2d::prelude::*;
use bevy::prelude::*;

/// World units are pixels; gameplay is specified in metres.
pub const PX_PER_M: f32 = 8.0;

/// Metres to world units.
pub const fn m(metres: f32) -> f32 {
    metres * PX_PER_M
}

/// Collision layers.
#[derive(PhysicsLayer, Clone, Copy, Debug, Default)]
pub enum Layer {
    #[default]
    Default,
    Player,
    Enemy,
    /// Harvestable nodes and terrain.
    Node,
    /// Player-built structures (extractors, beacon).
    Structure,
    Projectile,
}

/// Ordering inside `Update`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum GameSet {
    /// Read devices, decide intents (aim, fire requests, UI clicks).
    Input,
    /// Compile changed grids.
    Compile,
    /// Execute FireTool requests (handheld and machines alike).
    Fire,
    /// Resolve hits, deaths, pickups.
    Resolve,
    /// HUD, workbench, visuals.
    Present,
}

/// Returns the app's exit status, so a failed scripted run exits non-zero.
fn main() -> AppExit {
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
            PhysicsPlugins::default().with_length_unit(PX_PER_M),
        ))
        .insert_resource(Gravity::ZERO)
        .insert_resource(ClearColor(Color::srgb(0.03, 0.035, 0.03)))
        .configure_sets(
            Update,
            (
                GameSet::Input,
                GameSet::Compile,
                GameSet::Fire,
                GameSet::Resolve,
                GameSet::Present,
            )
                .chain(),
        )
        .add_plugins((
            world::WorldPlugin,
            combat::CombatPlugin,
            ui::UiPlugin,
            fx::FxPlugin,
            smoke::SmokePlugin,
            platform::PlatformPlugin,
            view::ViewPlugin,
        ))
        .run()
}
