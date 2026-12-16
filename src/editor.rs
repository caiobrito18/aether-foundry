//! Live-world chassis editor with diegetic packet-trace telemetry (GDD §6).
//!
//! Opening the grid does NOT pause the world. The panel shows the compiled
//! trace color-coded by pressure, per-channel output force, harvest efficiency
//! against every node type, and Shots Until Failure — updated as you wire.

use std::collections::{HashMap, HashSet};

use aether_core::force::{Channel, HitOutcome};
use aether_core::frame::{Chassis, FrameArchetype};
use aether_core::grid::{BleedCause, Dir, FiringProfile, Part, Tile, TileKind, Trigger};
use bevy::prelude::*;

use crate::GameSet;
use crate::items::{Inventory, Item};
use crate::machines::Machine;
use crate::player::{Loadout, Player};
use crate::world::NodeKind;

#[derive(Resource)]
pub struct EditorState {
    pub open: bool,
    pub cursor: (i32, i32),
    pub palette: usize,
    pub facing: Dir,
    pub preview: Trigger,
    /// Which chassis is being edited: the frame in hand, or a nearby machine.
    pub target: EditTarget,
    refresh: Timer,
    dirty: bool,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            open: false,
            cursor: (0, 0),
            palette: 0,
            facing: Dir::E,
            preview: Trigger::Primary,
            target: EditTarget::Hand,
            refresh: Timer::from_seconds(0.1, TimerMode::Repeating),
            dirty: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditTarget {
    Hand,
    Machine(Entity),
}

#[derive(Component)]
struct EditorRoot;

pub struct EditorPlugin;

impl Plugin for EditorPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<EditorState>()
            .add_systems(Update, editor_input.in_set(GameSet::Input))
            .add_systems(Update, render_editor.in_set(GameSet::Present));
    }
}

/// Every placeable part (genuine, then synthetic clones), in palette order.
fn palette(inv: &Inventory) -> Vec<(Part, bool, u32)> {
    inv.parts
        .iter()
        .map(|(&p, &n)| (p, false, n))
        .chain(inv.synthetic.iter().map(|(&p, &n)| (p, true, n)))
        .filter(|(_, _, n)| *n > 0)
        .collect()
}

fn editor_input(
    keys: Res<ButtonInput<KeyCode>>,
    mut state: ResMut<EditorState>,
    mut loadout: ResMut<Loadout>,
    mut inv: ResMut<Inventory>,
    player: Single<&Transform, With<Player>>,
    mut machines: Query<(Entity, &mut Machine, &Transform)>,
) {
    if keys.just_pressed(KeyCode::Tab) {
        state.open = !state.open;
        state.dirty = true;
        if state.open {
            // Standing at a machine? Edit its grid instead of the hand frame.
            let pos = player.translation.truncate();
            state.target = machines
                .iter()
                .filter(|(_, m, _)| m.chassis.is_some())
                .map(|(e, _, tf)| (e, tf.translation.truncate().distance(pos)))
                .filter(|(_, d)| *d < 90.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(EditTarget::Hand, |(e, _)| EditTarget::Machine(e));
            state.cursor = (0, 0);
        }
    }
    if !state.open {
        return;
    }
    let mut machine_ref;
    let chassis: &mut Chassis = match state.target {
        EditTarget::Hand => match loadout.active_mut() {
            Some(c) => c,
            None => return,
        },
        EditTarget::Machine(e) => {
            machine_ref = match machines.get_mut(e) {
                Ok(m) => m,
                Err(_) => {
                    state.target = EditTarget::Hand;
                    return;
                }
            };
            match machine_ref.1.chassis.as_mut() {
                Some(c) => c,
                None => return,
            }
        }
    };
    let (w, h) = (chassis.spec.width, chassis.spec.height);
    let before = (state.cursor, state.palette, state.facing, state.preview);

    let (mut cx, mut cy) = state.cursor;
    if keys.just_pressed(KeyCode::ArrowLeft) {
        cx -= 1;
    }
    if keys.just_pressed(KeyCode::ArrowRight) {
        cx += 1;
    }
    if keys.just_pressed(KeyCode::ArrowUp) {
        cy -= 1;
    }
    if keys.just_pressed(KeyCode::ArrowDown) {
        cy += 1;
    }
    state.cursor = (cx.rem_euclid(w), cy.rem_euclid(h));
    let (cx, cy) = state.cursor;

    let pal = palette(&inv);
    if !pal.is_empty() {
        if keys.just_pressed(KeyCode::BracketRight) {
            state.palette = (state.palette + 1) % pal.len();
        }
        if keys.just_pressed(KeyCode::BracketLeft) {
            state.palette = (state.palette + pal.len() - 1) % pal.len();
        }
        state.palette = state.palette.min(pal.len() - 1);
    }
    if keys.just_pressed(KeyCode::KeyT) {
        state.preview = match state.preview {
            Trigger::Primary => Trigger::Secondary,
            Trigger::Secondary => Trigger::Primary,
        };
    }

    let mut changed = before != (state.cursor, state.palette, state.facing, state.preview);

    if keys.just_pressed(KeyCode::KeyR) {
        if chassis.grid().get(cx, cy).is_some() {
            chassis.edit(|g| g.rotate_cw(cx, cy));
            state.facing = chassis.grid().get(cx, cy).unwrap().facing;
        } else {
            state.facing = state.facing.cw();
        }
        changed = true;
    }
    if keys.just_pressed(KeyCode::Space)
        && let Some(&(part, synthetic, _)) = pal.get(state.palette)
        && inv.take_part(part, synthetic)
    {
        let tile = if synthetic { Tile::synthetic(part, state.facing) } else { Tile::new(part, state.facing) };
        if let Some(old) = chassis.place(cx, cy, Some(tile)) {
            inv.add(Item::from_tile(old));
        }
        changed = true;
    }
    if (keys.just_pressed(KeyCode::KeyX)
        || keys.just_pressed(KeyCode::Delete)
        || keys.just_pressed(KeyCode::Backspace))
        && let Some(old) = chassis.place(cx, cy, None)
    {
        inv.add(Item::from_tile(old));
        changed = true;
    }
    state.dirty |= changed;
}

const CELL: f32 = 50.0;

fn tile_base_color(kind: Option<TileKind>) -> Color {
    match kind {
        None => Color::srgb(0.10, 0.10, 0.12),
        Some(TileKind::Core(_)) => Color::srgb(0.45, 0.36, 0.10),
        Some(TileKind::Modifier(_)) => Color::srgb(0.16, 0.24, 0.40),
        Some(TileKind::Splitter | TileKind::DualTrigger) => Color::srgb(0.12, 0.36, 0.36),
        Some(TileKind::Emitter(_)) => Color::srgb(0.16, 0.40, 0.18),
    }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    let (a, b) = (a.to_srgba(), b.to_srgba());
    Color::srgb(
        a.red + (b.red - a.red) * t,
        a.green + (b.green - a.green) * t,
        a.blue + (b.blue - a.blue) * t,
    )
}

fn txt(s: impl Into<String>, size: f32, color: Color) -> impl Bundle {
    (Text::new(s), TextFont { font_size: FontSize::Px(size), ..default() }, TextColor(color))
}

fn render_editor(
    mut commands: Commands,
    time: Res<Time>,
    mut state: ResMut<EditorState>,
    loadout: Res<Loadout>,
    inv: Res<Inventory>,
    roots: Query<Entity, With<EditorRoot>>,
    machines: Query<&Machine>,
) {
    let tick = state.refresh.tick(time.delta()).just_finished();
    if !(state.dirty || (state.open && tick)) {
        return;
    }
    state.dirty = false;
    for e in &roots {
        commands.entity(e).despawn();
    }
    if !state.open {
        return;
    }

    let root = commands
        .spawn((
            EditorRoot,
            Node {
                position_type: PositionType::Absolute,
                right: px(10),
                top: px(10),
                width: px(520),
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(px(10)),
                row_gap: px(6),
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(8)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.02, 0.03, 0.05, 0.9)),
            BorderColor::all(Color::srgba(0.45, 0.55, 0.65, 0.4)),
        ))
        .id();

    let machine = match state.target {
        EditTarget::Machine(e) => machines.get(e).ok(),
        EditTarget::Hand => None,
    };
    let chassis = match machine {
        Some(m) => m.chassis.as_ref(),
        None => loadout.active(),
    };
    let Some(chassis) = chassis else {
        commands.entity(root).with_children(|p| {
            p.spawn(txt("No frame in hand.\nPress C to craft a Crude Scrap Pipe (2 Wood + 2 Stone).", 15.0, Color::WHITE));
        });
        return;
    };

    let profile = chassis.profile(state.preview);
    let pal = palette(&inv);
    let selected = pal.get(state.palette).copied();

    commands.entity(root).with_children(|p| {
        // Header.
        let arch = match chassis.spec.archetype {
            FrameArchetype::Regulated => "REGULATED",
            FrameArchetype::Unthrottled => "UNTHROTTLED",
        };
        let cap = if chassis.spec.pressure_cap.is_finite() {
            format!("{:.0}", chassis.spec.pressure_cap)
        } else {
            format!("{:.0} (=HP)", chassis.hp)
        };
        if let Some(m) = machine {
            p.spawn(txt(
                format!("MACHINE: {}  (fires Primary every cycle; status: {})", m.kind.name(), m.status.label()),
                15.0,
                Color::srgb(0.6, 0.85, 1.0),
            ));
        }
        p.spawn(txt(
            format!(
                "{}  [{arch}]  {}x{}\nHull {:.0}/{:.0}   Pressure {:.0}/{cap}{}",
                chassis.spec.name,
                chassis.spec.width,
                chassis.spec.height,
                chassis.hp,
                chassis.spec.max_hp,
                chassis.pressure,
                if chassis.lockout > 0.0 { format!("   LOCKED {:.1}s", chassis.lockout) } else { String::new() },
            ),
            16.0,
            Color::srgb(1.0, 0.9, 0.6),
        ));

        // Grid.
        spawn_grid(p, chassis, profile, state.cursor);

        p.spawn(txt(
            format!(
                "Trace: {:?} trigger (T to toggle)   orange = pressure, red = bleed, magenta = convergence",
                state.preview
            ),
            12.0,
            Color::srgb(0.7, 0.7, 0.75),
        ));

        // Palette.
        let placing = match selected {
            Some((part, syn, n)) => format!(
                "Placing: [ {}{} x{n} ] facing {}",
                part.name(),
                if syn { " (synthetic)" } else { "" },
                state.facing.arrow()
            ),
            None => "No loose parts. Salvage, harvest, or craft at the workbench.".into(),
        };
        p.spawn(txt(placing, 15.0, Color::srgb(0.6, 1.0, 0.7)));
        let strip: Vec<String> = pal
            .iter()
            .enumerate()
            .map(|(i, (part, syn, n))| {
                let g = format!("{}{}x{n}", part.glyph(), if *syn { "*" } else { "" });
                if i == state.palette { format!("[{g}]") } else { g }
            })
            .collect();
        p.spawn(txt(strip.join("  "), 13.0, Color::srgb(0.75, 0.75, 0.8)));

        // Telemetry for both triggers.
        for trig in [Trigger::Primary, Trigger::Secondary] {
            p.spawn(txt(telemetry(chassis, trig), 13.0, if trig == state.preview { Color::WHITE } else { Color::srgb(0.6, 0.6, 0.65) }));
        }

        p.spawn(txt(
            "Arrows move | [ ] pick part | Space place | R rotate | X remove | T trace | Tab close\nWorld is LIVE while editing - WASD still moves.",
            12.0,
            Color::srgb(0.55, 0.6, 0.65),
        ));
    });
}

fn spawn_grid(p: &mut ChildSpawnerCommands, chassis: &Chassis, profile: &FiringProfile, cursor: (i32, i32)) {
    let mut heat: HashMap<(i32, i32), f32> = HashMap::new();
    for hop in &profile.trace {
        let e = heat.entry(hop.to).or_default();
        *e = e.max(hop.pressure);
        let e = heat.entry(hop.from).or_default();
        *e = e.max(hop.pressure);
    }
    let bleeds: HashMap<(i32, i32), BleedCause> = profile.bleeds.iter().map(|b| (b.cell, b.cause)).collect();
    let conv: HashSet<(i32, i32)> = profile.convergences.iter().copied().collect();
    let grid = chassis.grid();

    p.spawn(Node { flex_direction: FlexDirection::Column, row_gap: px(2), margin: UiRect::vertical(px(4)), ..default() })
        .with_children(|col| {
            for y in 0..grid.height {
                col.spawn(Node { flex_direction: FlexDirection::Row, column_gap: px(2), ..default() })
                    .with_children(|row| {
                        for x in 0..grid.width {
                            let tile = grid.get(x, y);
                            let mut bg = tile_base_color(tile.map(|t| t.kind));
                            if let Some(&pr) = heat.get(&(x, y)) {
                                bg = mix(bg, Color::srgb(1.0, 0.55, 0.1), (pr / 40.0).clamp(0.15, 0.85));
                            }
                            if bleeds.contains_key(&(x, y)) {
                                bg = Color::srgb(0.75, 0.12, 0.12);
                            }
                            let border = if (x, y) == cursor {
                                Color::WHITE
                            } else if conv.contains(&(x, y)) {
                                Color::srgb(1.0, 0.2, 0.9)
                            } else {
                                Color::srgb(0.2, 0.2, 0.25)
                            };
                            let label = match tile {
                                Some(t) => format!(
                                    "{}{}\n{}",
                                    t.kind.glyph(),
                                    if t.synthetic { "*" } else { "" },
                                    t.facing.arrow()
                                ),
                                None => String::new(),
                            };
                            row.spawn((
                                Node {
                                    width: px(CELL),
                                    height: px(CELL),
                                    border: UiRect::all(px(if (x, y) == cursor { 3 } else { 1 })),
                                    border_radius: BorderRadius::all(px(4)),
                                    justify_content: JustifyContent::Center,
                                    align_items: AlignItems::Center,
                                    ..default()
                                },
                                BackgroundColor(bg),
                                BorderColor::all(border),
                            ))
                            .with_children(|cell| {
                                cell.spawn((
                                    txt(label, 14.0, Color::WHITE),
                                    TextLayout::justify(Justify::Center),
                                ));
                            });
                        }
                    });
            }
        });

    // Edge bleeds (packets that left the chassis) are listed, since there's no cell to paint.
    let walls = profile.bleeds.iter().filter(|b| b.cause == BleedCause::ChassisWall).count();
    if walls > 0 {
        p.spawn(txt(format!("{walls} packet(s) hit the chassis wall"), 12.0, Color::srgb(1.0, 0.4, 0.4)));
    }
}

/// Text block summarizing one trigger's output.
pub fn telemetry(chassis: &Chassis, trig: Trigger) -> String {
    let prof = chassis.profile(trig);
    let total = prof.total_force();
    let chans: Vec<String> =
        Channel::ALL.iter().map(|&c| format!("{} {:.0}", c.label(), total.get(c))).collect();
    let suf = match chassis.shots_until_failure(trig) {
        Some(n) => n.to_string(),
        None => "inf".into(),
    };
    let peak = prof.peak_hit() * chassis.damage_mult();
    let eff: Vec<String> = NodeKind::ALL
        .iter()
        .map(|k| {
            let label = match k.material().evaluate(&peak) {
                HitOutcome::Deflected => "defl".to_string(),
                HitOutcome::Pure { .. } => "100%".to_string(),
                HitOutcome::Overkill { slag_fraction, .. } => format!("slag {:.0}%", slag_fraction * 100.0),
            };
            format!("{} {label}", k.name())
        })
        .collect();
    let tag = if !chassis.compiled().has_dual_trigger {
        ""
    } else if trig == Trigger::Primary {
        " (path A)"
    } else {
        " (path B)"
    };
    format!(
        "{:?}{tag}: {} emission(s) | {}\n  pressure/shot {:.1}  bleed/shot {:.1}  converge {}  | shots until failure: {suf}\n  harvest: {}",
        trig,
        prof.emissions.len(),
        chans.join(" "),
        prof.emitted_pressure(),
        prof.bleed(),
        prof.convergences.len(),
        eff.join(", "),
    )
}
