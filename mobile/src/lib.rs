//! Mobile entry point (Android NativeActivity / iOS).
//!
//! `#[bevy_main]` exports the platform entry symbol (`android_main` on
//! Android, `main_rs` on iOS, called from `ios/main.m`). Everything else is
//! the shared game in the root crate.

use bevy::prelude::*;

#[bevy_main]
fn main() {
    let _ = aether_foundry::run();
}
