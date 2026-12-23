//! Pure simulation core: no rendering, UI, or physics imports.
//!
//! * [`force`]     ForceVector, MaterialResistance, deflect / pure / overkill resolution
//! * [`grid`]      ChassisGrid, the eight modules, `evaluate_grid` -> CompiledTool
//! * [`frame`]     Regulated vs Volatile frames: lockout, self-damage, detonation
//! * [`telemetry`] workbench status badges
//! * [`bestiary`]  enemy archetypes, directional armor, raid composition
//! * [`delivery`]  AoE / chain / ricochet / split payloads compiled onto shots
//! * [`economy`]   resources, recipes, nodes, golems, automation constants
//! * [`worldgen`]  chunks, biome rings, deterministic plans, streaming window
//! * [`rigs`]      reference wirings for each beat of the 15-minute loop

pub mod bestiary;
pub mod delivery;
pub mod economy;
pub mod force;
pub mod frame;
pub mod grid;
pub mod rigs;
pub mod telemetry;
pub mod worldgen;

#[cfg(test)]
mod loop_tests;

#[cfg(test)]
mod purity {
    //! Enforces the domain-isolation mandate at test time.

    const SOURCES: &[(&str, &str)] = &[
        ("bestiary.rs", include_str!("bestiary.rs")),
        ("delivery.rs", include_str!("delivery.rs")),
        ("economy.rs", include_str!("economy.rs")),
        ("force.rs", include_str!("force.rs")),
        ("frame.rs", include_str!("frame.rs")),
        ("grid.rs", include_str!("grid.rs")),
        ("rigs.rs", include_str!("rigs.rs")),
        ("telemetry.rs", include_str!("telemetry.rs")),
        ("worldgen.rs", include_str!("worldgen.rs")),
        ("loop_tests.rs", include_str!("loop_tests.rs")),
    ];

    #[test]
    fn core_has_no_render_ui_or_physics_imports() {
        // Built from pieces so this file doesn't match itself.
        let banned = [
            ["avian", "2d"].concat(),
            ["bevy", "_render"].concat(),
            ["bevy", "::render"].concat(),
            ["bevy", "_ui"].concat(),
            ["bevy", "::ui"].concat(),
            ["bevy", "::prelude"].concat(),
            ["bevy", "::sprite"].concat(),
        ];
        for (file, src) in SOURCES {
            for b in &banned {
                assert!(
                    !src.contains(b.as_str()),
                    "src/core/{file} references `{b}`"
                );
            }
            for line in src
                .lines()
                .filter(|l| l.trim_start().starts_with("use bevy"))
            {
                assert!(
                    line.contains("bevy::ecs::component::Component"),
                    "src/core/{file}: only the ECS Component derive is allowed: {line}"
                );
            }
        }
    }
}
