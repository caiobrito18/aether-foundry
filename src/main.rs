//! Aether-Foundry desktop entry point. The game lives in the library
//! (`src/lib.rs`), shared with the mobile build in `mobile/`.

// Release/dist builds are GUI apps: no console window behind the game.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> bevy::app::AppExit {
    aether_foundry::run()
}
