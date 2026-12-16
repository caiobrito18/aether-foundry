//! Scripted smoke run: `AETHER_SMOKE=<dir> cargo run`.
//!
//! Drives the real game through a short timeline — fire at enemies, open a
//! machine's grid, enter build mode, over-pressure a crude pipe until it
//! detonates, and let a small factory (drill -> depot, refinery, assembler)
//! run — saving screenshots into `<dir>` and logging factory state, then exits.
//! Catches runtime ECS conflicts and lets a human eyeball the result.

use std::path::PathBuf;

use aether_core::frame::frames;
use aether_core::grid::presets;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};

use crate::GameSet;
use crate::enemy::{EnemyKind, spawn_enemy};
use crate::items::Raw;
use crate::machines::{Machine, MachineKind, spawn_machine};
use crate::player::Loadout;
use crate::world::{NodeKind, spawn_node};

#[derive(Resource)]
struct Smoke {
    dir: PathBuf,
    t: f32,
    step: usize,
    machines: Vec<(MachineKind, Entity)>,
}

pub struct SmokePlugin;

impl Plugin for SmokePlugin {
    fn build(&self, app: &mut App) {
        let Ok(dir) = std::env::var("AETHER_SMOKE") else { return };
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).expect("create smoke dir");
        app.insert_resource(Smoke { dir, t: 0.0, step: 0, machines: vec![] })
            .add_systems(Update, drive.before(GameSet::Input));
    }
}

#[allow(clippy::too_many_arguments)]
fn drive(
    mut commands: Commands,
    time: Res<Time>,
    mut smoke: ResMut<Smoke>,
    mut mouse: ResMut<ButtonInput<MouseButton>>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    loadout: Res<Loadout>,
    mut machines: Query<&mut Machine>,
    mut exit: MessageWriter<AppExit>,
) {
    smoke.t += time.delta_secs();
    let t = smoke.t;
    let shot = |commands: &mut Commands, dir: &PathBuf, name: &str| {
        let path = dir.join(name);
        info!("smoke: screenshot {}", path.display());
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
    };
    if (1.0..2.2).contains(&t) {
        mouse.press(MouseButton::Left);
    } else {
        mouse.release(MouseButton::Left);
    }
    if (5.2..6.4).contains(&t) {
        mouse.press(MouseButton::Right);
    } else {
        mouse.release(MouseButton::Right);
    }

    let timeline: &[f32] = &[0.3, 0.6, 2.0, 2.6, 3.4, 3.8, 4.0, 4.6, 4.8, 5.0, 5.55, 12.0, 12.5];
    while smoke.step < timeline.len() && t >= timeline[smoke.step] {
        match smoke.step {
            0 => {
                spawn_enemy(&mut commands, EnemyKind::Drone, Vec2::new(420.0, -40.0));
                spawn_enemy(&mut commands, EnemyKind::Crawler, Vec2::new(900.0, 400.0));
                spawn_node(&mut commands, NodeKind::Tree, Vec2::new(-50.0, -170.0));
                let list = [
                    (MachineKind::Drill, Vec2::new(-50.0, -100.0)),
                    (MachineKind::Depot, Vec2::new(70.0, -130.0)),
                    (MachineKind::Refinery, Vec2::new(160.0, -40.0)),
                    (MachineKind::Assembler, Vec2::new(-170.0, -40.0)),
                ];
                for (kind, pos) in list {
                    let e = spawn_machine(&mut commands, kind, pos);
                    smoke.machines.push((kind, e));
                }
            }
            1 => {
                let ids = smoke.machines.clone();
                let depot = ids.iter().find(|(k, _)| *k == MachineKind::Depot).unwrap().1;
                for (kind, e) in ids {
                    let Ok(mut m) = machines.get_mut(e) else { continue };
                    m.fuel = 200.0;
                    match kind {
                        MachineKind::Drill => m.links.push(depot),
                        MachineKind::Refinery => {
                            m.input.insert(Raw::Wood, 10);
                        }
                        MachineKind::Assembler => {
                            m.blueprint = Some((frames::CRUDE_PIPE, presets::crude_scrap_pipe()));
                            for (r, n) in crate::items::blueprint_cost(&frames::CRUDE_PIPE, &presets::crude_scrap_pipe()) {
                                m.input.insert(r, n * 2);
                            }
                        }
                        _ => {}
                    }
                }
            }
            2 => shot(&mut commands, &smoke.dir, "01_world.png"),
            3 => keys.press(KeyCode::Tab), // standing at the drill -> edits the drill
            4 => shot(&mut commands, &smoke.dir, "02_machine_editor.png"),
            5 => keys.press(KeyCode::Tab),
            6 => keys.press(KeyCode::KeyB),
            7 => shot(&mut commands, &smoke.dir, "03_build_mode.png"),
            8 => keys.press(KeyCode::KeyB),
            9 => keys.press(KeyCode::KeyE), // -> crude pipe
            10 => shot(&mut commands, &smoke.dir, "04_detonation.png"),
            11 => {
                info!("smoke: frames in loadout: {}", loadout.frames.len());
                for (kind, e) in &smoke.machines {
                    if let Ok(m) = machines.get(*e) {
                        info!(
                            "smoke: {:?} status={:?} fuel={:.0} input={:?} output={:?} racked={}",
                            kind,
                            m.status,
                            m.fuel,
                            m.input,
                            m.output,
                            m.frames_out.len()
                        );
                    } else {
                        info!("smoke: {kind:?} destroyed");
                    }
                }
                shot(&mut commands, &smoke.dir, "05_factory.png");
            }
            12 => {
                exit.write(AppExit::Success);
            }
            _ => {}
        }
        smoke.step += 1;
    }
    for k in [KeyCode::Tab, KeyCode::KeyE, KeyCode::KeyB] {
        if keys.pressed(k) && !keys.just_pressed(k) {
            keys.release(k);
        }
    }
}
