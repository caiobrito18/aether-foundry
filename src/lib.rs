//! Aether-Foundry: library + game.
//!
//! [`core`] holds the pure rules (forces, materials, chassis grids, frames).
//! It imports nothing from `bevy_render`, `bevy_ui` or `avian2d`; the only
//! engine dependency is the ECS `Component` derive so the same types can be
//! attached to entities directly.
//!
//! The game itself lives here too, so every platform shares one entry point,
//! [`run`]: the desktop binary (`src/main.rs`) and the mobile library
//! (`mobile/`, a `#[bevy_main]` cdylib/staticlib for Android and iOS).
//! * `world`  - the clearing, chunk streaming, nodes, player, enemies, pickups, raids
//! * `combat` - tools, compile-on-edit, the shared `FireTool` pipeline, hits, detonation
//! * `ui`     - workbench, HUD, touch controls, pause menu and settings
//! * `fx`     - procedural visuals and feedback
//! * `view`   - isometric 2.5D projection (F1 toggles top-down)
//!
//! Schedules: physics, AI, extractors and timers run in `FixedUpdate`; input,
//! compile, firing, UI and visual feedback run in `Update`. Pausing stops
//! virtual time (so `FixedUpdate` and physics freeze) and gates every
//! gameplay set; only `GameSet::Present` keeps running.

// Bevy systems routinely take many params and complex query types.
#![allow(clippy::type_complexity, clippy::too_many_arguments)]

// The game modules refer to the rules as `aether_foundry::core::..`, as they
// did when they lived in the binary; this alias keeps those paths valid.
extern crate self as aether_foundry;

pub mod core;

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
    /// Hostile shots (Resonance Stalker bolts).
    EnemyProjectile,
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
    /// HUD, workbench, visuals. Runs while paused.
    Present,
}

/// True on phones and tablets.
pub const MOBILE: bool = cfg!(any(target_os = "android", target_os = "ios"));

/// Desktop window size; `AETHER_WINDOW=872x392` previews a phone in landscape.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn desktop_size() -> (u32, u32) {
    std::env::var("AETHER_WINDOW")
        .ok()
        .and_then(|v| {
            let (w, h) = v.split_once('x')?;
            Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
        })
        .unwrap_or((1600, 900))
}

fn primary_window() -> Window {
    Window {
        title: "Aether-Foundry".into(),
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        resolution: desktop_size().into(),
        // Phones: fill the screen; the OS owns the size.
        #[cfg(any(target_os = "android", target_os = "ios"))]
        mode: bevy::window::WindowMode::BorderlessFullscreen(bevy::window::MonitorSelection::Primary),
        ..default()
    }
}

/// Build the full game app (all platforms).
pub fn app() -> App {
    let mut app = App::new();
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(primary_window()),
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
    .configure_sets(
        Update,
        (GameSet::Input, GameSet::Compile, GameSet::Fire, GameSet::Resolve)
            .distributive_run_if(ui::not_paused),
    )
    .add_plugins((
        world::WorldPlugin,
        combat::CombatPlugin,
        ui::UiPlugin,
        fx::FxPlugin,
        smoke::SmokePlugin,
        platform::PlatformPlugin,
        view::ViewPlugin,
    ));
    app
}

/// Run the game. Returns the exit status, so a failed scripted run exits non-zero.
pub fn run() -> AppExit {
    app().run()
}
