//! Aether-Foundry simulation library.
//!
//! [`core`] holds the pure rules (forces, materials, chassis grids, frames).
//! It imports nothing from `bevy_render`, `bevy_ui` or `avian2d`; the only
//! engine dependency is the ECS `Component` derive so the same types can be
//! attached to entities directly.

pub mod core;
